//! Inbox notification domain model.

use serde::{Deserialize, Serialize};

/// One entry of the viewer's Linear inbox.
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
    pub subject_kind: Option<String>,
    pub subject_id: Option<String>,
    pub subject_title: Option<String>,
    pub subject_url: Option<String>,
}

impl LinearNotification {
    pub const fn is_unread(&self) -> bool {
        self.read_at.is_none()
    }

    pub fn subject_title(&self) -> Option<&str> {
        self.subject_title
            .as_deref()
            .or(self.issue_title.as_deref())
            .or(self.project_name.as_deref())
    }

    pub fn subject_kind(&self) -> &str {
        self.subject_kind
            .as_deref()
            .unwrap_or(if self.issue_id.is_some() {
                "Issue"
            } else if self.project_id.is_some() {
                "Project"
            } else {
                "Notification"
            })
    }

    /// Human-readable event name: `issueAssignedToYou` becomes `Assigned to you`.
    #[must_use]
    pub fn kind_label(&self) -> String {
        let kind = self.notification_type.as_str();
        let words = ["issue", "project"]
            .iter()
            .find_map(|prefix| kind.strip_prefix(prefix).filter(|rest| !rest.is_empty()))
            .unwrap_or(kind);
        let mut label = String::with_capacity(words.len() + 4);
        for ch in words.chars() {
            if label.is_empty() {
                label.extend(ch.to_uppercase());
                continue;
            }
            if ch.is_uppercase() {
                label.push(' ');
            }
            label.extend(ch.to_lowercase());
        }
        label
    }
}

#[cfg(test)]
mod tests {
    use super::LinearNotification;

    #[test]
    fn kind_label_drops_the_subject_prefix_and_splits_words() {
        let label = |kind: &str| {
            LinearNotification {
                notification_type: kind.into(),
                ..Default::default()
            }
            .kind_label()
        };
        assert_eq!(label("issueAssignedToYou"), "Assigned to you");
        assert_eq!(label("projectUpdateCreated"), "Update created");
        assert_eq!(label("documentMention"), "Document mention");
        assert_eq!(label("issue"), "Issue");
    }
}
