//! Wire types for the viewer, organization, and workspace metadata bootstrap.

use serde::Deserialize;

use super::NodeConnection;
use crate::models::{
    EstimationType, LinearCycle, LinearLabel, LinearOrganization, LinearProject, LinearTeam,
    LinearUser, LinearViewer, ProjectHealth, ViewerContext, WorkflowState, WorkflowStateType,
    WorkspaceMetadata,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ViewerOrgData {
    pub viewer: WireViewer,
    pub organization: WireOrganization,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireViewer {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub admin: bool,
    #[serde(default = "default_true")]
    pub active: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireOrganization {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub url_key: String,
}

impl From<ViewerOrgData> for ViewerContext {
    fn from(raw: ViewerOrgData) -> Self {
        let display_name = raw
            .viewer
            .display_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| raw.viewer.name.clone());
        Self {
            viewer: LinearViewer {
                id: raw.viewer.id,
                name: raw.viewer.name,
                display_name,
                email: raw.viewer.email,
                admin: raw.viewer.admin,
                active: raw.viewer.active,
            },
            organization: LinearOrganization {
                id: raw.organization.id,
                name: raw.organization.name,
                url_key: raw.organization.url_key,
            },
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkspaceMetadataData {
    #[serde(default)]
    pub teams: NodeConnection<WireTeam>,
    #[serde(default)]
    pub workflow_states: NodeConnection<WireWorkflowState>,
    #[serde(default)]
    pub cycles: NodeConnection<WireCycle>,
    #[serde(default)]
    pub projects: NodeConnection<WireProject>,
    pub project_labels: Option<NodeConnection<crate::models::ProjectLabel>>,
    #[serde(default)]
    pub issue_labels: NodeConnection<WireLabel>,
    #[serde(default)]
    pub users: NodeConnection<WireUser>,
    pub templates: Option<Vec<crate::linear::issue_stage3::WireTemplate>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireTeam {
    pub id: String,
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default = "default_true")]
    pub cycles_enabled: bool,
    #[serde(default = "default_true")]
    pub triage_enabled: bool,
    #[serde(default)]
    pub issue_estimation_type: String,
    #[serde(default)]
    pub issue_estimation_allow_zero: bool,
    #[serde(default)]
    pub issue_estimation_extended: bool,
    pub default_issue_state: Option<WireRefId>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireRefId {
    pub id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireWorkflowState {
    pub id: String,
    pub name: String,
    #[serde(rename = "type", default)]
    pub state_type: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub position: f64,
    pub team: Option<WireRefId>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireCycle {
    pub id: String,
    pub number: i64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub starts_at: Option<String>,
    #[serde(default)]
    pub ends_at: Option<String>,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub scope_history: Vec<f64>,
    #[serde(default)]
    pub completed_scope_history: Vec<f64>,
    pub team: Option<WireRefId>,
}

impl From<WireCycle> for LinearCycle {
    fn from(c: WireCycle) -> Self {
        Self {
            id: c.id,
            number: c.number,
            name: c.name,
            starts_at: c.starts_at,
            ends_at: c.ends_at,
            progress: c.progress,
            is_active: c.is_active,
            scope_history: c.scope_history,
            completed_scope_history: c.completed_scope_history,
            team_id: c.team.map(|t| t.id).unwrap_or_default(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireProjectLead {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireProject {
    pub archived_at: Option<String>,
    pub trashed: Option<bool>,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub status: Option<WireProjectStatus>,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub health: Option<String>,
    #[serde(default)]
    pub target_date: Option<String>,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub lead: Option<WireProjectLead>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireProjectStatus {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(rename = "type", default)]
    pub status_type: String,
}

impl WireProjectLead {
    pub(crate) fn into_name(self) -> Option<String> {
        self.display_name.or(self.name)
    }
}

impl From<WireProject> for LinearProject {
    fn from(p: WireProject) -> Self {
        let (state, status_name) = match p.status {
            Some(status) => (status.status_type, status.name),
            None => (String::new(), None),
        };
        Self {
            id: p.id,
            name: p.name,
            state,
            archived: p.archived_at.is_some() || p.trashed.unwrap_or(false),
            progress: p.progress,
            target_date: p.target_date,
            lead_name: p.lead.and_then(WireProjectLead::into_name),
            description: p.description.filter(|d| !d.trim().is_empty()),
            status_name,
            health: p.health.as_deref().and_then(ProjectHealth::parse),
            start_date: p.start_date,
            url: p.url,
            updated_at: p.updated_at,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireLabel {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub team: Option<WireRefId>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireUser {
    pub url: Option<String>,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
}

impl From<WorkspaceMetadataData> for WorkspaceMetadata {
    fn from(raw: WorkspaceMetadataData) -> Self {
        Self {
            teams: raw
                .teams
                .nodes
                .into_iter()
                .map(|t| LinearTeam {
                    id: t.id,
                    key: t.key,
                    name: t.name,
                    description: t.description,
                    color: t.color,
                    cycles_enabled: t.cycles_enabled,
                    triage_enabled: t.triage_enabled,
                    estimation_type: EstimationType::from_wire(&t.issue_estimation_type),
                    estimation_allow_zero: t.issue_estimation_allow_zero,
                    estimation_extended: t.issue_estimation_extended,
                    default_issue_state_id: t.default_issue_state.map(|s| s.id),
                })
                .collect(),
            workflow_states: raw
                .workflow_states
                .nodes
                .into_iter()
                .map(|s| WorkflowState {
                    id: s.id,
                    name: s.name,
                    state_type: WorkflowStateType::from_str_lossy(&s.state_type),
                    color: s.color,
                    position: s.position,
                    team_id: s.team.map(|t| t.id).unwrap_or_default(),
                })
                .collect(),
            cycles: raw
                .cycles
                .nodes
                .into_iter()
                .map(LinearCycle::from)
                .collect(),
            project_labels: raw.project_labels.map(|labels| labels.nodes),
            projects: raw
                .projects
                .nodes
                .into_iter()
                .map(LinearProject::from)
                .collect(),
            labels: raw
                .issue_labels
                .nodes
                .into_iter()
                .map(|l| LinearLabel {
                    id: l.id,
                    name: l.name,
                    color: l.color,
                    team_id: l.team.map(|t| t.id),
                })
                .collect(),
            users: raw
                .users
                .nodes
                .into_iter()
                .map(|u| {
                    let display_name = u
                        .display_name
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| u.name.clone());
                    LinearUser {
                        id: u.id,
                        name: u.name,
                        display_name,
                        email: u.email,
                        active: u.active,
                        url: u.url,
                    }
                })
                .collect(),
            templates: raw
                .templates
                .map(|templates| templates.into_iter().map(Into::into).collect()),
        }
    }
}

const fn default_true() -> bool {
    true
}
