//! Issue, comment, detail, filter, and mutation input domain models.

use serde::{Deserialize, Serialize};

use super::workspace::WorkflowStateType;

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
}

impl LinearIssue {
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
}

/// Expanded issue payload including comments and child sub-issues.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IssueDetail {
    pub issue: LinearIssue,
    pub comments: Vec<LinearComment>,
    pub sub_issues: Vec<LinearIssue>,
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
    pub priority: Option<i32>,
    pub cycle_id: Option<String>,
    pub project_id: Option<String>,
    pub label_name: Option<String>,
    pub include_archived: bool,
    pub limit: usize,
}

impl Default for IssueFilter {
    fn default() -> Self {
        Self {
            team_key: None,
            state_type: None,
            state_id: None,
            assignee_id: None,
            priority: None,
            cycle_id: None,
            project_id: None,
            label_name: None,
            include_archived: false,
            limit: 100,
        }
    }
}

/// Input payload for `issueCreate` GraphQL mutation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CreateIssueInput {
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
}
