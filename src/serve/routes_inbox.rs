//! Inbox HTTP handlers (`/api/v1/inbox`).

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use bitefoundry_serve::{require_json_content_type, ApiError};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    types::{map_domain_error, nullable},
    ApiState,
};
use crate::models::{CodedError, LinearNotification};

#[derive(Debug, Default, Deserialize)]
pub struct InboxQuery {
    pub unread: Option<bool>,
    pub snoozed: Option<bool>,
    pub refresh: Option<bool>,
}

/// Body of `PATCH /api/v1/inbox/{id}`. `snoozed_until` is an RFC 3339 time, or `null` to
/// bring the notification back.
#[derive(Debug, Default, Deserialize)]
pub struct PatchNotificationBody {
    #[serde(default)]
    pub read: Option<bool>,
    #[serde(default, deserialize_with = "nullable")]
    pub snoozed_until: Option<Option<String>>,
}

/// `GET /api/v1/inbox`
pub async fn list_inbox_handler(
    State(state): State<Arc<ApiState>>,
    Query(params): Query<InboxQuery>,
) -> Result<Json<Value>, ApiError> {
    if params.refresh.unwrap_or(false) {
        state
            .service
            .refresh_inbox()
            .await
            .map_err(map_domain_error)?;
    }
    let mut notifications = state
        .service
        .list_inbox(params.snoozed.unwrap_or(false))
        .await
        .map_err(map_domain_error)?;
    let unread = notifications.iter().filter(|n| n.is_unread()).count();
    if params.unread.unwrap_or(false) {
        notifications.retain(LinearNotification::is_unread);
    }
    Ok(Json(json!({
        "ok": true,
        "count": notifications.len(),
        "unread": unread,
        "notifications": notifications,
    })))
}

/// `PATCH /api/v1/inbox/{id}` — mark read or unread, snooze or unsnooze.
pub async fn patch_notification_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PatchNotificationBody>,
) -> Result<Json<Value>, ApiError> {
    require_json_content_type(&headers)?;
    if body.read.is_none() && body.snoozed_until.is_none() {
        return Err(map_domain_error(
            CodedError::invalid_argument("set `read` or `snoozed_until`").into(),
        ));
    }
    let mut notification = None;
    if let Some(read) = body.read {
        let updated = state.service.set_notification_read(&id, read).await;
        notification = Some(updated.map_err(map_domain_error)?);
    }
    if let Some(until) = body.snoozed_until {
        let until = until.as_deref().map(parse_time).transpose()?;
        let updated = state.service.snooze_notification(&id, until).await;
        notification = Some(updated.map_err(map_domain_error)?);
    }
    Ok(Json(json!({ "ok": true, "notification": notification })))
}

/// `POST /api/v1/inbox/{id}/archive`
pub async fn archive_notification_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    state
        .service
        .archive_notification(&id)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({ "ok": true, "id": id, "archived": true })))
}

fn parse_time(raw: &str) -> Result<DateTime<Utc>, ApiError> {
    DateTime::parse_from_rfc3339(raw.trim())
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| {
            map_domain_error(
                CodedError::invalid_argument(format!(
                    "snoozed_until must be an RFC 3339 time, got `{raw}`"
                ))
                .into(),
            )
        })
}
