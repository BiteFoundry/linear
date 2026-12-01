//! Inbox notification domain model.

use serde::{Deserialize, Serialize};

/// One entry of the viewer's Linear inbox.
///
/// Issue and project notifications carry their subject; every other kind (documents,
/// initiatives, announcements, ...) is identified by `notification_type` alone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearNotification {
    pub id: String,
    /// Linear's event name, e.g. `issueAssignedToYou` or `issueNewComment`.
    pub notification_type: String,
    pub read_at: Option<String>,
    pub snoozed_until_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub actor_name: Option<String>,
    pub issue_id: Option<String>,
    pub issue_identifier: Option<String>,
    pub issue_title: Option<String>,
    pub comment_id: Option<String>,
    pub comment_body: Option<String>,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
}

impl LinearNotification {
    pub const fn is_unread(&self) -> bool {
        self.read_at.is_none()
    }
}
