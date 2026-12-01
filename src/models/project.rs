//! Project health, milestones, status updates, and write inputs.

use serde::{Deserialize, Serialize};

use super::workspace::LinearProject;

/// Health reported by a project's latest status update.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectHealth {
    OnTrack,
    AtRisk,
    OffTrack,
}

impl ProjectHealth {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OnTrack => "on_track",
            Self::AtRisk => "at_risk",
            Self::OffTrack => "off_track",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::OnTrack => "On track",
            Self::AtRisk => "At risk",
            Self::OffTrack => "Off track",
        }
    }

    /// Parses `on-track`, `at_risk`, `offTrack`, ... (case and separators are ignored).
    pub fn parse(value: &str) -> Option<Self> {
        let compact: String = value
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        match compact.as_str() {
            "ontrack" => Some(Self::OnTrack),
            "atrisk" => Some(Self::AtRisk),
            "offtrack" => Some(Self::OffTrack),
            _ => None,
        }
    }

    /// Linear's GraphQL enum value.
    pub(crate) const fn wire(self) -> &'static str {
        match self {
            Self::OnTrack => "onTrack",
            Self::AtRisk => "atRisk",
            Self::OffTrack => "offTrack",
        }
    }
}

/// A status a project can be moved to; every workspace defines its own set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatus {
    pub id: String,
    pub name: String,
    /// Category: `backlog`, `planned`, `started`, `paused`, `completed`, or `canceled`.
    #[serde(rename = "type")]
    pub kind: String,
}

/// A dated checkpoint inside a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectMilestone {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub description: Option<String>,
    /// Target date as `YYYY-MM-DD`.
    pub target_date: Option<String>,
    pub sort_order: f64,
    /// Share of the milestone's issues that are done, `0.0..=1.0`.
    pub progress: f64,
}

/// A status update posted to a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectUpdate {
    pub id: String,
    pub project_id: String,
    pub body: String,
    pub health: Option<ProjectHealth>,
    pub user_name: Option<String>,
    pub created_at: String,
    pub url: Option<String>,
}

/// A project with its milestones (in order) and status updates (newest first).
///
/// Milestones and updates are only known once the project was opened
/// (see `LinearService::refresh_project`); until then they are empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectDetail {
    pub project: LinearProject,
    pub milestones: Vec<ProjectMilestone>,
    pub updates: Vec<ProjectUpdate>,
    #[serde(default, flatten)]
    pub overview: ProjectOverview,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectOverview {
    pub content: Option<String>,
    pub members: Vec<ProjectMember>,
    pub external_links: Vec<ProjectLink>,
    pub label_ids: Vec<String>,
    pub label_names: Vec<String>,
    pub scope_history: Vec<f64>,
    pub completed_scope_history: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMember {
    pub id: String,
    pub name: String,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectLink {
    pub id: String,
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLabel {
    pub id: String,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub is_group: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MilestoneInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_date: Option<String>,
}

/// Fields of `projectCreate` / `projectUpdate`; unset fields are left alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectInput {
    pub name: Option<String>,
    pub description: Option<String>,
    pub team_ids: Option<Vec<String>>,
    /// An empty string removes the lead.
    pub lead_id: Option<String>,
    pub status_id: Option<String>,
    /// `YYYY-MM-DD`; an empty string clears the date.
    pub target_date: Option<String>,
    /// `YYYY-MM-DD`; an empty string clears the date.
    pub start_date: Option<String>,
}
