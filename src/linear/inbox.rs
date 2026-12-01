//! Inbox notifications: GraphQL operations, wire types, and client calls.

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    types::{NodeConnection, PageInfo, WireIssueProjectRef, WireIssueUserRef},
    LinearClient,
};
use crate::models::{CodedError, LinearNotification};

pub(super) const NOTIFICATION_FIELDS: &str = r#"
      id
      type
      readAt
      snoozedUntilAt
      createdAt
      updatedAt
      actor { id name displayName }
      botActor { name }
      ... on IssueNotification {
        issue { id identifier title }
        comment { id body }
      }
      ... on ProjectNotification {
        project { id name }
        comment { id body }
      }
"#;

const MUTATION_NOTIFICATION_UPDATE: &str = r#"
mutation UpdateNotification($id: String!, $input: NotificationUpdateInput!) {
  notificationUpdate(id: $id, input: $input) {
    success
  }
}
"#;

const MUTATION_NOTIFICATION_ARCHIVE: &str = r#"
mutation ArchiveNotification($id: String!) {
  notificationArchive(id: $id) {
    success
  }
}
"#;

/// One page of inbox notifications, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotificationPage {
    pub notifications: Vec<LinearNotification>,
    pub page_info: PageInfo,
}

#[derive(Debug, Default, Deserialize)]
struct InboxData {
    notifications: NodeConnection<WireNotification>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireNotification {
    id: String,
    #[serde(rename = "type", default)]
    notification_type: String,
    #[serde(default)]
    read_at: Option<String>,
    #[serde(default)]
    snoozed_until_at: Option<String>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    actor: Option<WireIssueUserRef>,
    #[serde(default)]
    bot_actor: Option<WireBotActor>,
    #[serde(default)]
    issue: Option<WireNotificationIssue>,
    #[serde(default)]
    comment: Option<WireNotificationComment>,
    #[serde(default)]
    project: Option<WireIssueProjectRef>,
}

#[derive(Debug, Deserialize)]
struct WireBotActor {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireNotificationIssue {
    id: String,
    identifier: String,
    title: String,
}

#[derive(Debug, Deserialize)]
struct WireNotificationComment {
    id: String,
    #[serde(default)]
    body: String,
}

impl From<WireNotification> for LinearNotification {
    fn from(raw: WireNotification) -> Self {
        let actor_name = raw
            .actor
            .map(|a| a.display_name.unwrap_or(a.name))
            .or_else(|| raw.bot_actor.and_then(|b| b.name))
            .filter(|n| !n.trim().is_empty());
        let (issue_id, issue_identifier, issue_title) = match raw.issue {
            Some(i) => (Some(i.id), Some(i.identifier), Some(i.title)),
            None => (None, None, None),
        };
        let (comment_id, comment_body) = match raw.comment {
            Some(c) => (Some(c.id), Some(c.body)),
            None => (None, None),
        };
        let (project_id, project_name) = match raw.project {
            Some(p) => (Some(p.id), Some(p.name)),
            None => (None, None),
        };
        Self {
            id: raw.id,
            notification_type: raw.notification_type,
            read_at: raw.read_at,
            snoozed_until_at: raw.snoozed_until_at,
            created_at: raw.created_at,
            updated_at: raw.updated_at,
            actor_name,
            issue_id,
            issue_identifier,
            issue_title,
            comment_id,
            comment_body,
            project_id,
            project_name,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotificationUpdateData {
    notification_update: SuccessPayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotificationArchiveData {
    notification_archive: SuccessPayload,
}

#[derive(Debug, Deserialize)]
struct SuccessPayload {
    success: bool,
}

impl LinearClient {
    /// Fetches one page of the viewer's unarchived inbox notifications.
    pub async fn list_notifications_page(
        &self,
        after: Option<&str>,
        first: usize,
    ) -> Result<NotificationPage> {
        let variables = json!({ "first": first.clamp(1, 100), "after": after });
        let query = format!(
            "query Inbox($first: Int!, $after: String) {{
              notifications(first: $first, after: $after) {{
                nodes {{ {NOTIFICATION_FIELDS} }}
                pageInfo {{ hasNextPage endCursor }}
              }}
            }}"
        );
        let data: InboxData = self.execute_graphql(&query, Some(variables)).await?;
        Ok(NotificationPage {
            page_info: data.notifications.page_info.unwrap_or_default(),
            notifications: data
                .notifications
                .nodes
                .into_iter()
                .map(LinearNotification::from)
                .collect(),
        })
    }

    /// Marks a notification read at `read_at`, or unread when `None`.
    pub async fn set_notification_read_at(&self, id: &str, read_at: Option<&str>) -> Result<bool> {
        self.update_notification(id, json!({ "readAt": read_at }))
            .await
    }

    /// Hides a notification until `until`, or ends the snooze when `None`.
    pub async fn set_notification_snoozed_until(
        &self,
        id: &str,
        until: Option<&str>,
    ) -> Result<bool> {
        self.update_notification(id, json!({ "snoozedUntilAt": until }))
            .await
    }

    /// Archives a notification, removing it from the inbox.
    pub async fn archive_notification(&self, id: &str) -> Result<bool> {
        let id = required_id(id)?;
        let data: NotificationArchiveData = self
            .execute_graphql(MUTATION_NOTIFICATION_ARCHIVE, Some(json!({ "id": id })))
            .await?;
        Ok(data.notification_archive.success)
    }

    async fn update_notification(&self, id: &str, input: Value) -> Result<bool> {
        let id = required_id(id)?;
        let data: NotificationUpdateData = self
            .execute_graphql(
                MUTATION_NOTIFICATION_UPDATE,
                Some(json!({ "id": id, "input": input })),
            )
            .await?;
        Ok(data.notification_update.success)
    }
}

fn required_id(id: &str) -> Result<&str> {
    let id = id.trim();
    if id.is_empty() {
        return Err(CodedError::invalid_argument("notification id is required").into());
    }
    Ok(id)
}
