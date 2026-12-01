//! Documents, initiatives, and custom views.

use serde::{Deserialize, Serialize};

use super::{project::ProjectHealth, workspace::LinearProject};

/// A Markdown document attached to an issue, project, or initiative.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearDocument {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    pub id: String,
    pub title: String,
    /// Markdown body. Lists and search hits leave it out; reading one document fills it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    pub icon: Option<String>,
    /// Short ID used in the document's URL.
    pub slug_id: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_id: Option<String>,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub initiative_id: Option<String>,
    pub initiative_name: Option<String>,
    pub creator_name: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A document matching a search, with the text around the match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSearchHit {
    pub document: LinearDocument,
    pub snippet: String,
}

/// A strategic goal that groups projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearInitiative {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// `proposed`, `planned`, `active`, `completed`, or `canceled`.
    pub status: String,
    pub health: Option<ProjectHealth>,
    /// Target date as `YYYY-MM-DD`.
    pub target_date: Option<String>,
    pub owner_name: Option<String>,
    pub url: Option<String>,
    pub project_ids: Vec<String>,
}

/// An initiative with the projects it groups.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InitiativeDetail {
    pub initiative: LinearInitiative,
    pub projects: Vec<LinearProject>,
}

/// A saved, filtered view. Linear applies the filter; see `LinearService::get_view_issues`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomView {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    /// Visible to the whole workspace rather than only its owner.
    pub shared: bool,
    /// What the view lists: `Issue`, `Project`, ...
    pub model_name: String,
    pub team_id: Option<String>,
    pub owner_name: Option<String>,
    #[serde(default)]
    pub filter_data: Option<serde_json::Value>,
}
