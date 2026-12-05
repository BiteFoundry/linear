//! Workspace-level Linear domain models (viewer, org, teams, workflow states, cycles, projects,
//! labels, users, and API rate-limit snapshots).

use std::fmt;

use serde::{Deserialize, Serialize};

use super::project::ProjectHealth;

/// Authenticated Linear viewer profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearViewer {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub email: Option<String>,
    pub admin: bool,
    pub active: bool,
}

/// Linear workspace / organization identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearOrganization {
    pub id: String,
    pub name: String,
    pub url_key: String,
}

/// Combined viewer + organization context returned by `viewer_and_org()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerContext {
    pub viewer: LinearViewer,
    pub organization: LinearOrganization,
}

/// Linear team metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearTeam {
    pub id: String,
    pub key: String,
    pub name: String,
    pub description: Option<String>,
    pub color: Option<String>,
    #[serde(default = "enabled")]
    pub cycles_enabled: bool,
    #[serde(default = "enabled")]
    pub triage_enabled: bool,
    #[serde(default)]
    pub estimation_type: EstimationType,
    #[serde(default)]
    pub estimation_allow_zero: bool,
    #[serde(default)]
    pub estimation_extended: bool,
    pub default_issue_state_id: Option<String>,
}

const fn enabled() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EstimationType {
    Exponential,
    Fibonacci,
    Linear,
    TShirt,
    #[default]
    #[serde(other)]
    NotUsed,
}

impl EstimationType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Exponential => "exponential",
            Self::Fibonacci => "fibonacci",
            Self::Linear => "linear",
            Self::TShirt => "tShirt",
            Self::NotUsed => "notUsed",
        }
    }

    pub fn from_wire(value: &str) -> Self {
        match value {
            "exponential" => Self::Exponential,
            "fibonacci" => Self::Fibonacci,
            "linear" => Self::Linear,
            "tShirt" => Self::TShirt,
            _ => Self::NotUsed,
        }
    }
}

/// Canonical Linear workflow state category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum WorkflowStateType {
    Triage,
    #[default]
    Backlog,
    Unstarted,
    Started,
    Completed,
    Canceled,
    Duplicate,
}

impl WorkflowStateType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Triage => "triage",
            Self::Backlog => "backlog",
            Self::Unstarted => "unstarted",
            Self::Started => "started",
            Self::Completed => "completed",
            Self::Canceled => "canceled",
            Self::Duplicate => "duplicate",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "triage" => Self::Triage,
            "backlog" => Self::Backlog,
            "unstarted" | "todo" => Self::Unstarted,
            "started" | "in_progress" | "in progress" => Self::Started,
            "completed" | "done" => Self::Completed,
            "canceled" | "cancelled" => Self::Canceled,
            "duplicate" => Self::Duplicate,
            _ => Self::Backlog,
        }
    }

    /// Canonical sort rank matching Linear's board progression.
    pub const fn sort_rank(self) -> u8 {
        match self {
            Self::Triage => 0,
            Self::Backlog => 1,
            Self::Unstarted => 2,
            Self::Started => 3,
            Self::Completed => 4,
            Self::Canceled => 5,
            Self::Duplicate => 6,
        }
    }
}

impl fmt::Display for WorkflowStateType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Team-scoped workflow state (e.g. Triage, Backlog, Todo, In Progress, In Review, Done).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowState {
    pub id: String,
    pub name: String,
    pub state_type: WorkflowStateType,
    pub color: String,
    pub position: f64,
    pub team_id: String,
}

/// Team sprint / cycle entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearCycle {
    pub id: String,
    pub number: i64,
    pub name: Option<String>,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    pub progress: f64,
    pub is_active: bool,
    pub team_id: String,
    #[serde(default)]
    pub scope_history: Vec<f64>,
    #[serde(default)]
    pub completed_scope_history: Vec<f64>,
}

impl LinearCycle {
    /// Human-readable label such as `"Cycle 14 — Core Sync"` or `"Cycle 14"`.
    pub fn display_label(&self) -> String {
        match self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(name) => format!("Cycle {} — {name}", self.number),
            None => format!("Cycle {}", self.number),
        }
    }
}

/// Workspace project entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearProject {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    pub id: String,
    pub name: String,
    /// Status category: `backlog`, `planned`, `started`, `paused`, `completed`, or `canceled`.
    pub state: String,
    pub progress: f64,
    pub target_date: Option<String>,
    pub lead_name: Option<String>,
    pub description: Option<String>,
    /// The workspace's own name for the status (e.g. `In Progress`).
    #[serde(default)]
    pub status_name: Option<String>,
    #[serde(default)]
    pub health: Option<ProjectHealth>,
    /// Start date as `YYYY-MM-DD`.
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// When the project last changed in Linear; only reads from Linear fill it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// Workspace or team-scoped issue label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearLabel {
    pub id: String,
    pub name: String,
    pub color: String,
    pub team_id: Option<String>,
}

/// Workspace member / user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearUser {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub email: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemberWorkload {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub active: bool,
    pub cached_open_issues: usize,
}

/// Full workspace metadata snapshot returned by bootstrap sync.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceMetadata {
    pub teams: Vec<LinearTeam>,
    pub workflow_states: Vec<WorkflowState>,
    pub cycles: Vec<LinearCycle>,
    pub projects: Vec<LinearProject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_labels: Option<Vec<super::ProjectLabel>>,
    pub labels: Vec<LinearLabel>,
    pub users: Vec<LinearUser>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub templates: Option<Vec<super::IssueTemplate>>,
}

/// Observed Linear API rate-limit and complexity budget headers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateLimitSnapshot {
    pub requests_limit: Option<u64>,
    pub requests_remaining: Option<u64>,
    pub requests_reset_ms: Option<u64>,
    pub complexity_limit: Option<u64>,
    pub complexity_remaining: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::WorkflowStateType;

    #[test]
    fn duplicate_round_trips_and_sorts_after_canceled() {
        let duplicate = WorkflowStateType::Duplicate;
        assert_eq!(duplicate.as_str(), "duplicate");
        assert_eq!(
            WorkflowStateType::from_str_lossy(duplicate.as_str()),
            duplicate
        );
        assert_eq!(
            WorkflowStateType::from_str_lossy("unknown"),
            WorkflowStateType::Backlog
        );
        assert_eq!(serde_json::to_string(&duplicate).unwrap(), "\"duplicate\"");
        assert_eq!(
            serde_json::from_str::<WorkflowStateType>("\"duplicate\"").unwrap(),
            duplicate
        );
        assert_eq!(duplicate.sort_rank(), 6);
        assert!(duplicate.sort_rank() > WorkflowStateType::Canceled.sort_rank());
    }
}
