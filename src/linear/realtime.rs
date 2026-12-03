//! Linear's GraphQL subscriptions over an authenticated WebSocket.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result};
use bitefoundry_runtime::tls::websocket_tls_config_with;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::{
    connect_async_tls_with_config,
    tungstenite::{client::IntoClientRequest, Error, Message},
    Connector,
};

use super::{
    documents::{WireDocument, DOCUMENT_FIELDS},
    inbox::{WireNotification, NOTIFICATION_FIELDS},
    queries::{COMMENT_FIELDS, ISSUE_FIELDS},
    types::{GraphQlResponse, WireComment, WireCycle, WireIssue, WireNodeRef, WireProject},
    LinearClient,
};
use crate::{config::AppConfig, models::CodedError};

const PROTOCOL: &str = "graphql-transport-ws";
// Linear closes the connection with 4003 when subscriptions are sent in a burst.
const SUBSCRIBE_INTERVAL: Duration = Duration::from_millis(200);
const PROJECT_FIELDS: &str =
    "id name description progress health targetDate startDate url status { name type } lead { name displayName }";
const CYCLE_FIELDS: &str = "id number name startsAt endsAt progress isActive scopeHistory completedScopeHistory team { id }";
const SUBSCRIPTIONS: [(&str, &str); 16] = [
    ("issueUpdated", ISSUE_FIELDS),
    ("commentCreated", COMMENT_FIELDS),
    ("notificationCreated", NOTIFICATION_FIELDS),
    ("issueArchived", ISSUE_FIELDS),
    ("issueCreated", ISSUE_FIELDS),
    ("issueUnarchived", ISSUE_FIELDS),
    ("commentArchived", COMMENT_FIELDS),
    ("commentUpdated", COMMENT_FIELDS),
    ("notificationArchived", NOTIFICATION_FIELDS),
    ("notificationUpdated", NOTIFICATION_FIELDS),
    ("cycleCreated", CYCLE_FIELDS),
    ("cycleUpdated", CYCLE_FIELDS),
    ("projectCreated", PROJECT_FIELDS),
    ("projectUpdated", PROJECT_FIELDS),
    ("documentCreated", DOCUMENT_FIELDS),
    ("documentUpdated", DOCUMENT_FIELDS),
];

#[derive(Deserialize)]
pub(crate) enum RealtimeEvent {
    #[serde(skip)]
    Reconnected,
    #[serde(
        rename = "issueUpdated",
        alias = "issueCreated",
        alias = "issueArchived",
        alias = "issueUnarchived"
    )]
    Issue(Box<WireIssue>),
    #[serde(rename = "commentCreated", alias = "commentUpdated")]
    Comment(Box<SubscriptionComment>),
    #[serde(rename = "commentArchived")]
    CommentArchived(ArchivedComment),
    #[serde(rename = "notificationCreated", alias = "notificationUpdated")]
    Notification(Box<WireNotification>),
    #[serde(rename = "notificationArchived")]
    NotificationArchived(WireNodeRef),
    #[serde(rename = "projectCreated", alias = "projectUpdated")]
    Project(WireProject),
    #[serde(rename = "documentCreated", alias = "documentUpdated")]
    Document(Box<WireDocument>),
    #[serde(rename = "cycleCreated", alias = "cycleUpdated")]
    Cycle(WireCycle),
}

#[derive(Deserialize)]
pub(crate) struct SubscriptionComment {
    pub issue: WireNodeRef,
    #[serde(flatten)]
    pub comment: WireComment,
}

#[derive(Deserialize)]
pub(crate) struct ArchivedComment {
    pub id: String,
    pub issue: WireNodeRef,
}

impl LinearClient {
    pub(crate) async fn subscribe(
        &self,
        cfg: &AppConfig,
        events: &UnboundedSender<RealtimeEvent>,
    ) -> Result<()> {
        let mut url = url::Url::parse(self.endpoint())?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme)
            .map_err(|()| anyhow::anyhow!("Invalid Linear WebSocket endpoint"))?;
        let tls = cfg.tls_extra_ca_config();
        let connector = Connector::Rustls(Arc::new(websocket_tls_config_with(
            &tls.sources(),
            |name| tls.lookup(name),
        )?));
        let mut delay = Duration::from_secs(1);
        let mut acknowledged_before = false;
        loop {
            let mut registered = false;
            let result = self
                .subscription_session(
                    &url,
                    connector.clone(),
                    events,
                    &mut acknowledged_before,
                    &mut registered,
                )
                .await;
            if let Err(err) = result {
                if matches!(
                    err.downcast_ref::<CodedError>(),
                    Some(CodedError::NotAuthenticated { .. })
                ) || matches!(err.downcast_ref::<Error>(), Some(Error::Http(resp)) if resp.status().as_u16() == 401)
                {
                    return Err(subscription_auth_error().into());
                }
                tracing::debug!(error = %err, "Linear subscription disconnected");
            }
            if registered {
                delay = Duration::from_secs(1);
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(30));
        }
    }

    async fn subscription_session(
        &self,
        url: &url::Url,
        connector: Connector,
        events: &UnboundedSender<RealtimeEvent>,
        acknowledged_before: &mut bool,
        registered: &mut bool,
    ) -> Result<()> {
        let mut request = url.as_str().into_client_request()?;
        let credentials = self.auth.resolve_credentials().await?;
        let mut auth = credentials
            .credentials
            .authorization_header()
            .parse::<reqwest::header::HeaderValue>()?;
        auth.set_sensitive(true);
        request.headers_mut().insert("Authorization", auth);
        request
            .headers_mut()
            .insert("Sec-WebSocket-Protocol", PROTOCOL.parse()?);
        let (mut ws, _) =
            connect_async_tls_with_config(request, None, false, Some(connector)).await?;
        ws.send(Message::text(
            json!({"type": "connection_init", "payload": {}}).to_string(),
        ))
        .await?;

        let reconnecting = *acknowledged_before;
        let mut acknowledged = false;
        let mut index = 0;
        let mut pace = tokio::time::interval(SUBSCRIBE_INTERVAL);
        pace.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = pace.tick(), if acknowledged && index < SUBSCRIPTIONS.len() => {
                    let (op, fields) = SUBSCRIPTIONS[index];
                    let issue_ref = if op.starts_with("comment") { "issue { id }" } else { "" };
                    let query = format!("subscription {{ {op} {{ {fields} {issue_ref} }} }}");
                    ws.send(Message::text(json!({
                        "id": op, "type": "subscribe", "payload": { "query": query }
                    }).to_string())).await?;
                    index += 1;
                    if index == SUBSCRIPTIONS.len() {
                        *registered = true;
                        if reconnecting {
                            let _ = events.send(RealtimeEvent::Reconnected);
                        }
                    }
                }
                message = ws.next() => match message.transpose()? {
                    Some(Message::Text(text)) => {
                        match serde_json::from_str::<Value>(&text) {
                            Ok(mut frame) => match frame["type"].as_str() {
                                Some("connection_ack") => {
                                    acknowledged = true;
                                    *acknowledged_before = true;
                                    pace.reset_immediately();
                                }
                                Some("next") => {
                                    if let Err(err) = forward_event(frame["payload"].take(), events) {
                                        tracing::warn!(error = %err, "Invalid Linear subscription event");
                                    }
                                }
                                Some("ping") => {
                                    frame["type"] = json!("pong");
                                    ws.send(Message::text(frame.to_string())).await?;
                                }
                                Some("error") => tracing::warn!(operation = frame["id"].as_str(), "Linear subscription rejected"),
                                Some("complete") => tracing::debug!(operation = frame["id"].as_str(), "Linear subscription completed"),
                                _ => {}
                            },
                            Err(err) => tracing::warn!(error = %err, "Invalid Linear WebSocket message"),
                        }
                    }
                    Some(Message::Ping(_)) => ws.flush().await?,
                    Some(Message::Close(frame)) => {
                        if frame.is_some_and(|frame| matches!(u16::from(frame.code), 4001 | 4002)) {
                            return Err(subscription_auth_error().into());
                        }
                        return Ok(());
                    }
                    None => return Ok(()),
                    _ => {}
                }
            }
        }
    }
}

fn forward_event(payload: Value, events: &UnboundedSender<RealtimeEvent>) -> Result<()> {
    let response = serde_json::from_value::<GraphQlResponse<RealtimeEvent>>(payload)?;
    let event = response
        .data
        .context("Linear subscription returned no data")?;
    let _ = events.send(event);
    Ok(())
}

fn subscription_auth_error() -> CodedError {
    CodedError::not_authenticated(
        "Linear rejected WebSocket credentials. Verify LINEAR_API_KEY or re-run `linear login`.",
    )
}
