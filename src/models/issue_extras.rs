//! Relations, attachments, and reactions shown alongside an issue.

use serde::{Deserialize, Serialize};

/// How an issue relates to another one, read from the side of the issue being viewed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueRelationKind {
    Blocks,
    BlockedBy,
    DuplicateOf,
    DuplicatedBy,
    Related,
}

impl IssueRelationKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blocks => "blocks",
            Self::BlockedBy => "blocked_by",
            Self::DuplicateOf => "duplicate_of",
            Self::DuplicatedBy => "duplicated_by",
            Self::Related => "related",
        }
    }

    /// Parses `blocks`, `blocked-by`, `duplicate-of`, `duplicated-by`, or `related`
    /// (case-insensitive, `-` and `_` interchangeable).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "blocks" => Some(Self::Blocks),
            "blocked_by" => Some(Self::BlockedBy),
            "duplicate_of" | "duplicate" => Some(Self::DuplicateOf),
            "duplicated_by" => Some(Self::DuplicatedBy),
            "related" | "related_to" => Some(Self::Related),
            _ => None,
        }
    }

    /// Label that reads naturally before the other issue's identifier.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Blocks => "Blocks",
            Self::BlockedBy => "Blocked by",
            Self::DuplicateOf => "Duplicate of",
            Self::DuplicatedBy => "Duplicated by",
            Self::Related => "Related to",
        }
    }

    /// The same relation read from the other issue's side.
    pub const fn inverse(self) -> Self {
        match self {
            Self::Blocks => Self::BlockedBy,
            Self::BlockedBy => Self::Blocks,
            Self::DuplicateOf => Self::DuplicatedBy,
            Self::DuplicatedBy => Self::DuplicateOf,
            Self::Related => Self::Related,
        }
    }

    /// Linear's relation type, and whether the viewed issue is the relation's source
    /// (`issue`) rather than its target (`relatedIssue`).
    pub(crate) const fn wire(self) -> (&'static str, bool) {
        match self {
            Self::Blocks => ("blocks", true),
            Self::BlockedBy => ("blocks", false),
            Self::DuplicateOf => ("duplicate", true),
            Self::DuplicatedBy => ("duplicate", false),
            Self::Related => ("related", true),
        }
    }

    /// Inverse of [`Self::wire`]. Linear's deprecated `similar` type is not surfaced.
    pub(crate) fn from_wire(relation_type: &str, viewed_is_source: bool) -> Option<Self> {
        match (relation_type, viewed_is_source) {
            ("blocks", true) => Some(Self::Blocks),
            ("blocks", false) => Some(Self::BlockedBy),
            ("duplicate", true) => Some(Self::DuplicateOf),
            ("duplicate", false) => Some(Self::DuplicatedBy),
            ("related", _) => Some(Self::Related),
            _ => None,
        }
    }
}

/// A link from `issue_id` to another issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueRelation {
    pub id: String,
    pub issue_id: String,
    pub kind: IssueRelationKind,
    pub other_issue_id: String,
    pub other_identifier: String,
    pub other_title: String,
}

/// A URL attached to an issue (pull request, design file, document, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueAttachment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_json: Option<String>,
    pub id: String,
    pub issue_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub url: String,
    /// Integration that produced the attachment (e.g. `github`), when Linear knows it.
    pub source_type: Option<String>,
    pub created_at: String,
}

/// An emoji reaction on an issue, or on one of its comments when `comment_id` is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueReaction {
    pub id: String,
    pub issue_id: String,
    pub comment_id: Option<String>,
    /// Linear's shortcode for the emoji (`+1`, `tada`). Linear accepts the emoji character
    /// itself when reacting and stores the shortcode.
    pub emoji: String,
    pub user_id: Option<String>,
    pub user_name: Option<String>,
}
