//! Issue, comment, detail, filter, and mutation input domain models.

use serde::{Deserialize, Serialize};

use super::{
    issue_extras::{IssueAttachment, IssueReaction, IssueRelation},
    workspace::WorkflowStateType,
};

/// Linear issue record stored locally in SQLite and displayed across CLI, TUI, HTTP, and MCP.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearIssue {
    pub id: String,
    pub identifier: String,
    pub title: String,
    pub description: Option<String>,
    /// Linear priority: `0` = No priority, `1` = Urgent, `2` = High, `3` = Medium, `4` = Low.
    pub priority: i32,
    pub estimate: Option<f64>,
    pub state_id: String,
    pub state_name: String,
    pub state_type: WorkflowStateType,
    pub team_id: String,
    pub team_key: String,
    pub assignee_id: Option<String>,
    pub assignee_name: Option<String>,
    pub cycle_id: Option<String>,
    pub cycle_name: Option<String>,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub parent_id: Option<String>,
    pub parent_identifier: Option<String>,
    pub label_ids: Vec<String>,
    pub label_names: Vec<String>,
    pub url: Option<String>,
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
    /// Due date as `YYYY-MM-DD`.
    #[serde(default)]
    pub due_date: Option<String>,
    /// Git branch name Linear suggests for this issue (e.g. `alex/eng-12-fix-auth`).
    #[serde(default)]
    pub branch_name: Option<String>,
    /// Manual ordering position within Linear lists and boards.
    #[serde(default)]
    pub sort_order: f64,
    pub sub_issue_sort_order: Option<f64>,
    pub sla_started_at: Option<String>,
    pub sla_medium_risk_at: Option<String>,
    pub sla_high_risk_at: Option<String>,
    pub sla_breaches_at: Option<String>,
    pub sla_type: Option<String>,
    pub completed_at: Option<String>,
    pub canceled_at: Option<String>,
    pub creator_id: Option<String>,
    pub creator_name: Option<String>,
    pub project_milestone_id: Option<String>,
    pub project_milestone_name: Option<String>,
    pub snoozed_until_at: Option<String>,
    #[serde(default)]
    pub subscriber_ids: Vec<String>,
    #[serde(default)]
    pub subscriber_names: Vec<String>,
}

impl LinearIssue {
    pub(crate) fn set_label(&mut self, label: &super::workspace::LinearLabel, add: bool) -> bool {
        match (add, self.label_ids.iter().position(|id| id == &label.id)) {
            (true, None) => {
                self.label_ids.push(label.id.clone());
                self.label_names.push(label.name.clone());
            }
            (false, Some(index)) => {
                self.label_ids.remove(index);
                self.label_names.remove(index);
            }
            _ => return false,
        }
        true
    }

    /// Human-readable Linear priority label.
    pub const fn priority_label(&self) -> &'static str {
        priority_label(self.priority)
    }
}

/// Maps a Linear numeric priority (`0..=4`) to its standard label.
pub const fn priority_label(priority: i32) -> &'static str {
    match priority {
        1 => "Urgent",
        2 => "High",
        3 => "Medium",
        4 => "Low",
        _ => "No priority",
    }
}

/// Comment attached to a Linear issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearComment {
    pub id: String,
    pub issue_id: String,
    pub body: String,
    pub user_id: Option<String>,
    pub user_name: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Top-level comment this one replies to.
    #[serde(default)]
    pub parent_id: Option<String>,
    /// When the body was last edited, if it ever was.
    #[serde(default)]
    pub edited_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolving_user_name: Option<String>,
}

/// Expanded issue payload: comments, sub-issues, relations, attachments, and reactions.
///
/// Relations, attachments, and reactions are only known once the issue was opened
/// (see `LinearService::refresh_issue`); until then they are empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IssueDetail {
    pub issue: LinearIssue,
    pub comments: Vec<LinearComment>,
    pub sub_issues: Vec<LinearIssue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub truncated_collections: Vec<String>,
    #[serde(default)]
    pub relations: Vec<IssueRelation>,
    #[serde(default)]
    pub attachments: Vec<IssueAttachment>,
    /// Reactions on the issue itself and on its comments.
    #[serde(default)]
    pub reactions: Vec<IssueReaction>,
}

/// Local SQLite FTS5 / CJK fallback search hit with contextual snippet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IssueSearchHit {
    pub issue: LinearIssue,
    pub snippet: String,
    pub score: f64,
}

/// Filter parameters for querying cached issues from SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueFilter {
    pub team_key: Option<String>,
    pub state_type: Option<WorkflowStateType>,
    pub state_id: Option<String>,
    pub assignee_id: Option<String>,
    pub creator_id: Option<String>,
    pub subscriber_id: Option<String>,
    pub priority: Option<i32>,
    pub cycle_id: Option<String>,
    pub project_id: Option<String>,
    pub label_name: Option<String>,
    pub include_archived: bool,
    pub triage_visible_at: Option<String>,
    pub limit: usize,
}

impl Default for IssueFilter {
    fn default() -> Self {
        Self {
            team_key: None,
            state_type: None,
            state_id: None,
            assignee_id: None,
            creator_id: None,
            subscriber_id: None,
            priority: None,
            cycle_id: None,
            project_id: None,
            label_name: None,
            include_archived: false,
            triage_visible_at: None,
            limit: 100,
        }
    }
}

/// Input payload for `issueCreate` GraphQL mutation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CreateIssueInput {
    pub template_id: Option<String>,
    pub team_id: String,
    pub title: String,
    pub description: Option<String>,
    pub priority: Option<i32>,
    pub estimate: Option<f64>,
    pub state_id: Option<String>,
    pub assignee_id: Option<String>,
    pub cycle_id: Option<String>,
    pub project_id: Option<String>,
    pub parent_id: Option<String>,
    pub label_ids: Option<Vec<String>>,
    /// Due date as `YYYY-MM-DD`.
    pub due_date: Option<String>,
}

/// Patch payload for `issueUpdate` GraphQL mutation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateIssueInput {
    pub sort_order: Option<f64>,
    pub sub_issue_sort_order: Option<f64>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<i32>,
    pub estimate: Option<f64>,
    pub state_id: Option<String>,
    pub assignee_id: Option<String>,
    pub cycle_id: Option<String>,
    pub project_id: Option<String>,
    pub parent_id: Option<String>,
    pub label_ids: Option<Vec<String>>,
    /// Due date as `YYYY-MM-DD`; an empty string clears it.
    pub due_date: Option<String>,
    pub project_milestone_id: Option<String>,
    pub team_id: Option<String>,
    pub snoozed_until_at: Option<String>,
    #[serde(default)]
    pub clear_estimate: bool,
}
