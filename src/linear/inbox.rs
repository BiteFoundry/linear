//! Inbox notifications: GraphQL operations, wire types, and client calls.

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    types::{NodeConnection, PageInfo, WireIssueUserRef},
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
        issue { id identifier title url }
        comment { id body }
      }
      ... on ProjectNotification {
        project { id name url }
        projectDocument: document { id title url }
        projectUpdate { url project { id name url } }
        comment { id body }
      }
      ... on InitiativeNotification {
        initiativeId
        initiative { id name url }
        initiativeDocument: document { id title url }
        initiativeUpdate { url initiative { id name url } }
        comment { id body }
      }
      ... on DocumentNotification { documentId }
      ... on PullRequestNotification { pullRequestId }
      ... on PostNotification { postId }
      ... on OauthClientApprovalNotification { oauthClientApproval { id requestReason } }
      ... on CustomerNeedNotification {
        customerNeed { id body url customer { id name url } }
        relatedIssue { id identifier title url }
        relatedProject { id name url }
      }
      ... on CustomerNotification { customer { id name url } }
      ... on WelcomeMessageNotification { welcomeMessageId }
      ... on WorkspaceAnnouncementNotification { workspaceAnnouncementId }
      ... on UsageAlertNotification { usageAlert { id } }
      ... on ProductAnnouncementNotification { productAnnouncement { id title } }
      ... on WorkflowDefinitionNotification { workflowDefinition { id name } }
      ... on AgentSessionNotification { agentSessionId }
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
    project: Option<WireSubject>,
    initiative: Option<WireSubject>,
    initiative_id: Option<String>,
    project_document: Option<WireSubject>,
    initiative_document: Option<WireSubject>,
    project_update: Option<WireUpdate>,
    initiative_update: Option<WireUpdate>,
    related_issue: Option<WireNotificationIssue>,
    related_project: Option<WireSubject>,
    customer: Option<WireSubject>,
    customer_need: Option<WireCustomerNeed>,
    oauth_client_approval: Option<WireSubject>,
    usage_alert: Option<WireSubject>,
    product_announcement: Option<WireSubject>,
    workflow_definition: Option<WireSubject>,
    document_id: Option<String>,
    pull_request_id: Option<String>,
    post_id: Option<String>,
    welcome_message_id: Option<String>,
    workspace_announcement_id: Option<String>,
    agent_session_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct WireSubject {
    id: String,
    #[serde(alias = "name", alias = "requestReason", alias = "summary")]
    title: Option<String>,
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireUpdate {
    project: Option<WireSubject>,
    initiative: Option<WireSubject>,
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireCustomerNeed {
    id: String,
    body: Option<String>,
    url: Option<String>,
    customer: Option<WireSubject>,
}

impl WireNotification {
    fn subject(&self) -> Option<(&'static str, WireSubject)> {
        let from_id = |id: &Option<String>| {
            id.as_ref().map(|id| WireSubject {
                id: id.clone(),
                ..WireSubject::default()
            })
        };
        let from_issue = |issue: &WireNotificationIssue| WireSubject {
            id: issue.id.clone(),
            title: Some(issue.title.clone()),
            url: issue.url.clone(),
        };
        let from_update = |update: &WireUpdate| {
            let parent = update.project.as_ref().or(update.initiative.as_ref())?;
            Some(WireSubject {
                id: parent.id.clone(),
                title: parent
                    .title
                    .as_ref()
                    .map(|title| format!("{title} · Update")),
                url: update.url.clone(),
            })
        };
        [
            (
                "Doc",
                self.project_document
                    .as_ref()
                    .or(self.initiative_document.as_ref())
                    .cloned(),
            ),
            (
                "Project update",
                self.project_update.as_ref().and_then(from_update),
            ),
            (
                "Init update",
                self.initiative_update.as_ref().and_then(from_update),
            ),
            ("Issue", self.issue.as_ref().map(from_issue)),
            ("Project", self.project.clone()),
            (
                "Init",
                self.initiative
                    .clone()
                    .or_else(|| from_id(&self.initiative_id)),
            ),
            (
                "Request",
                self.customer_need.as_ref().map(|need| WireSubject {
                    id: need.id.clone(),
                    title: need
                        .body
                        .as_deref()
                        .and_then(|body| body.lines().find(|line| !line.trim().is_empty()))
                        .map(str::to_owned)
                        .or_else(|| self.related_issue.as_ref().map(|issue| issue.title.clone()))
                        .or_else(|| self.related_project.as_ref().and_then(|p| p.title.clone()))
                        .or_else(|| need.customer.as_ref().and_then(|c| c.title.clone())),
                    url: need
                        .url
                        .clone()
                        .or_else(|| self.related_issue.as_ref().and_then(|i| i.url.clone()))
                        .or_else(|| self.related_project.as_ref().and_then(|p| p.url.clone())),
                }),
            ),
            ("Doc", from_id(&self.document_id)),
            ("PR", from_id(&self.pull_request_id)),
            ("Post", from_id(&self.post_id)),
            ("Welcome", from_id(&self.welcome_message_id)),
            ("Announcement", from_id(&self.workspace_announcement_id)),
            ("Agent", from_id(&self.agent_session_id)),
            ("App approval", self.oauth_client_approval.clone()),
            ("Customer", self.customer.clone()),
            ("Usage", self.usage_alert.clone()),
            ("Product", self.product_announcement.clone()),
            ("Workflow", self.workflow_definition.clone()),
        ]
        .into_iter()
        .find_map(|(kind, subject)| subject.map(|s| (kind, s)))
    }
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
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WireNotificationComment {
    id: String,
    #[serde(default)]
    body: String,
}

impl From<WireNotification> for LinearNotification {
    fn from(raw: WireNotification) -> Self {
        let subject = raw.subject();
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
        let project = raw
            .project
            .or_else(|| raw.project_update.and_then(|update| update.project));
        let (project_id, project_name) = match project {
            Some(p) => (Some(p.id), p.title),
            None => (None, None),
        };
        let (subject_kind, subject_id, subject_title, subject_url) = match subject {
            Some((kind, subject)) => (
                Some(kind.into()),
                Some(subject.id),
                subject.title,
                subject.url,
            ),
            None => (None, None, None, None),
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
            subject_kind,
            subject_id,
            subject_title,
            subject_url,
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
              notifications(first: $first, after: $after, includeArchived: false) {{
                nodes {{ {NOTIFICATION_FIELDS} }}
                pageInfo {{ hasNextPage endCursor }}
              }}
            }}"
        );
        let data: InboxData = self.execute_graphql(&query, Some(variables)).await?;
        let mut notifications: Vec<LinearNotification> = data
            .notifications
            .nodes
            .into_iter()
            .map(Into::into)
            .collect();
        for notification in &mut notifications {
            self.hydrate_notification(notification).await;
        }
        Ok(NotificationPage {
            page_info: data.notifications.page_info.unwrap_or_default(),
            notifications,
        })
    }

    pub(crate) async fn hydrate_notification(&self, notification: &mut LinearNotification) {
        let (Some(id), None) = (&notification.subject_id, &notification.subject_title) else {
            return;
        };
        let query = match notification.subject_kind() {
            "Doc" => "query InboxDocument($id: String!) { subject: document(id: $id) { id title url } }",
            "Agent" => "query InboxAgent($id: String!) { subject: agentSession(id: $id) { id summary url } }",
            _ => return,
        };
        #[derive(Deserialize)]
        struct SubjectData {
            subject: WireSubject,
        }
        let result: Result<SubjectData> =
            self.execute_graphql(query, Some(json!({ "id": id }))).await;
        if let Ok(data) = result {
            notification.subject_title = data.subject.title;
            notification.subject_url = data.subject.url;
        }
    }

    pub(crate) async fn active_notification_ids(&self, unread: bool) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Targets {
            notifications: NodeConnection<NotificationTarget>,
        }

        let mut ids = Vec::new();
        let mut after = None;
        loop {
            let data: Targets = self
                .execute_graphql(
                    "query InboxBulkTargets($after: String) {
                    notifications(first: 100, after: $after, includeArchived: false) {
                        nodes { id readAt }
                        pageInfo { hasNextPage endCursor }
                    }
                }",
                    Some(json!({ "after": after })),
                )
                .await?;
            ids.extend(
                data.notifications
                    .nodes
                    .into_iter()
                    .filter(|row| !unread || row.read_at.is_none())
                    .map(|row| row.id),
            );
            after = data
                .notifications
                .page_info
                .filter(|page| page.has_next_page)
                .and_then(|page| page.end_cursor);
            if after.is_none() {
                return Ok(ids);
            }
        }
    }

    pub(crate) async fn batch_notification_group(
        &self,
        id: &str,
        read_at: Option<&str>,
    ) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct BatchData {
            batch: BatchPayload,
        }
        #[derive(Deserialize)]
        struct BatchPayload {
            success: bool,
            notifications: Vec<NotificationTarget>,
        }
        let (query, variables) = match read_at {
            Some(at) => (
                "mutation ReadNotificationGroup($input: NotificationEntityInput!, $readAt: DateTime!) {
                    batch: notificationMarkReadAll(input: $input, readAt: $readAt) { success notifications { id } }
                }", json!({ "input": { "id": id }, "readAt": at }),
            ),
            None => (
                "mutation ArchiveNotificationGroup($input: NotificationEntityInput!) {
                    batch: notificationArchiveAll(input: $input) { success notifications { id } }
                }", json!({ "input": { "id": id } }),
            ),
        };
        let data: BatchData = self.execute_graphql(query, Some(variables)).await?;
        anyhow::ensure!(
            data.batch.success,
            CodedError::api_error(
                "Linear notification group update returned success=false",
                None
            )
        );
        Ok(data.batch.notifications.into_iter().map(|n| n.id).collect())
    }

    pub(crate) async fn unarchive_notification(&self, id: &str) -> Result<LinearNotification> {
        #[derive(Deserialize)]
        struct RestoreData {
            restore: RestorePayload,
        }
        #[derive(Deserialize)]
        struct RestorePayload {
            success: bool,
            entity: Option<WireNotification>,
        }
        #[derive(Deserialize)]
        struct NotificationData {
            notification: WireNotification,
        }

        let id = required_id(id)?;
        let query = format!(
            "mutation UnarchiveNotification($id: String!) {{
            restore: notificationUnarchive(id: $id) {{ success entity {{ {NOTIFICATION_FIELDS} }} }}
        }}"
        );
        let data: RestoreData = self
            .execute_graphql(&query, Some(json!({ "id": id })))
            .await?;
        anyhow::ensure!(
            data.restore.success,
            CodedError::api_error("Linear notificationUnarchive returned success=false", None)
        );
        let wire = if let Some(entity) = data.restore.entity {
            entity
        } else {
            let query = format!(
                "query RestoredNotification($id: String!) {{
                notification(id: $id) {{ {NOTIFICATION_FIELDS} }}
            }}"
            );
            let data: NotificationData = self
                .execute_graphql(&query, Some(json!({ "id": id })))
                .await?;
            data.notification
        };
        let mut notification = wire.into();
        self.hydrate_notification(&mut notification).await;
        Ok(notification)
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

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotificationTarget {
    id: String,
    read_at: Option<String>,
}

fn required_id(id: &str) -> Result<&str> {
    let id = id.trim();
    if id.is_empty() {
        return Err(CodedError::invalid_argument("notification id is required").into());
    }
    Ok(id)
}
