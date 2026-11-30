//! Wire GraphQL request/response types and conversions into Linear domain models.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{
    IssueDetail, LinearComment, LinearCycle, LinearIssue, LinearLabel, LinearOrganization,
    LinearProject, LinearTeam, LinearUser, LinearViewer, ViewerContext, WorkflowState,
    WorkflowStateType, WorkspaceMetadata,
};

#[derive(Debug, Serialize)]
pub(crate) struct GraphQlRequest<'a> {
    pub query: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variables: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GraphQlResponse<T> {
    pub data: Option<T>,
    #[serde(default)]
    pub errors: Vec<GraphQlError>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GraphQlError {
    pub message: String,
    #[serde(default)]
    pub extensions: Option<Value>,
}

impl GraphQlError {
    pub fn extension_code(&self) -> Option<&str> {
        self.extensions
            .as_ref()
            .and_then(|v| v.get("code"))
            .and_then(Value::as_str)
    }
}

/// Relay cursor pagination metadata returned by Linear connections.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
    #[serde(default)]
    pub has_next_page: bool,
    #[serde(default)]
    pub end_cursor: Option<String>,
}

/// Single page of issues returned by `LinearClient::list_issues_page`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IssuePage {
    pub issues: Vec<LinearIssue>,
    pub page_info: PageInfo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", bound(deserialize = "T: Deserialize<'de>"))]
pub(crate) struct NodeConnection<T> {
    #[serde(default = "Vec::new")]
    pub nodes: Vec<T>,
    #[serde(default)]
    pub page_info: Option<PageInfo>,
}

impl<T> Default for NodeConnection<T> {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            page_info: None,
        }
    }
}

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
    #[serde(default)]
    pub issue_labels: NodeConnection<WireLabel>,
    #[serde(default)]
    pub users: NodeConnection<WireUser>,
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
    pub team: Option<WireRefId>,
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
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub target_date: Option<String>,
    #[serde(default)]
    pub lead: Option<WireProjectLead>,
    #[serde(default)]
    pub description: Option<String>,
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
                .map(|c| LinearCycle {
                    id: c.id,
                    number: c.number,
                    name: c.name,
                    starts_at: c.starts_at,
                    ends_at: c.ends_at,
                    progress: c.progress,
                    is_active: c.is_active,
                    team_id: c.team.map(|t| t.id).unwrap_or_default(),
                })
                .collect(),
            projects: raw
                .projects
                .nodes
                .into_iter()
                .map(|p| LinearProject {
                    id: p.id,
                    name: p.name,
                    state: p.state,
                    progress: p.progress,
                    target_date: p.target_date,
                    lead_name: p.lead.and_then(|l| l.display_name.or(l.name)),
                    description: p.description,
                })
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
                    }
                })
                .collect(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssuesPageData {
    pub issues: NodeConnection<WireIssue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueDetailData {
    pub issue: Option<WireIssueDetail>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueStateRef {
    pub id: String,
    pub name: String,
    #[serde(rename = "type", default)]
    pub state_type: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueTeamRef {
    pub id: String,
    pub key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueUserRef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueCycleRef {
    pub id: String,
    #[serde(default)]
    pub number: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueProjectRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueParentRef {
    pub id: String,
    pub identifier: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueLabelRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssue {
    pub id: String,
    pub identifier: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub estimate: Option<f64>,
    #[serde(default)]
    pub state: Option<WireIssueStateRef>,
    #[serde(default)]
    pub team: Option<WireIssueTeamRef>,
    #[serde(default)]
    pub assignee: Option<WireIssueUserRef>,
    #[serde(default)]
    pub cycle: Option<WireIssueCycleRef>,
    #[serde(default)]
    pub project: Option<WireIssueProjectRef>,
    #[serde(default)]
    pub parent: Option<WireIssueParentRef>,
    #[serde(default)]
    pub labels: Option<NodeConnection<WireIssueLabelRef>>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub archived_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl From<WireIssue> for LinearIssue {
    fn from(raw: WireIssue) -> Self {
        let (state_id, state_name, state_type) = match raw.state {
            Some(s) => (
                s.id,
                s.name,
                WorkflowStateType::from_str_lossy(&s.state_type),
            ),
            None => (
                String::new(),
                "Unknown".to_string(),
                WorkflowStateType::Backlog,
            ),
        };
        let (team_id, team_key) = match raw.team {
            Some(t) => (t.id, t.key),
            None => (String::new(), String::new()),
        };
        let (assignee_id, assignee_name) = match raw.assignee {
            Some(a) => (Some(a.id), Some(a.display_name.unwrap_or(a.name))),
            None => (None, None),
        };
        let (cycle_id, cycle_name) = match raw.cycle {
            Some(c) => {
                let label = c
                    .name
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| c.number.map(|n| format!("Cycle {n}")));
                (Some(c.id), label)
            }
            None => (None, None),
        };
        let (project_id, project_name) = match raw.project {
            Some(p) => (Some(p.id), Some(p.name)),
            None => (None, None),
        };
        let (parent_id, parent_identifier) = match raw.parent {
            Some(p) => (Some(p.id), Some(p.identifier)),
            None => (None, None),
        };
        let (label_ids, label_names) = match raw.labels {
            Some(conn) => {
                let mut ids = Vec::with_capacity(conn.nodes.len());
                let mut names = Vec::with_capacity(conn.nodes.len());
                for label in conn.nodes {
                    ids.push(label.id);
                    names.push(label.name);
                }
                (ids, names)
            }
            None => (Vec::new(), Vec::new()),
        };

        Self {
            id: raw.id,
            identifier: raw.identifier,
            title: raw.title,
            description: raw.description,
            priority: raw.priority.clamp(0, 4),
            estimate: raw.estimate,
            state_id,
            state_name,
            state_type,
            team_id,
            team_key,
            assignee_id,
            assignee_name,
            cycle_id,
            cycle_name,
            project_id,
            project_name,
            parent_id,
            parent_identifier,
            label_ids,
            label_names,
            url: raw.url,
            archived: raw.archived_at.is_some(),
            created_at: raw.created_at,
            updated_at: raw.updated_at,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireComment {
    pub id: String,
    pub body: String,
    #[serde(default)]
    pub user: Option<WireIssueUserRef>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl WireComment {
    pub fn into_model(self, issue_id: &str) -> LinearComment {
        let (user_id, user_name) = match self.user {
            Some(u) => (Some(u.id), Some(u.display_name.unwrap_or(u.name))),
            None => (None, None),
        };
        LinearComment {
            id: self.id,
            issue_id: issue_id.to_string(),
            body: self.body,
            user_id,
            user_name,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueDetail {
    #[serde(flatten)]
    pub base: WireIssue,
    #[serde(default)]
    pub comments: Option<NodeConnection<WireComment>>,
    #[serde(default)]
    pub children: Option<NodeConnection<WireIssue>>,
}

impl From<WireIssueDetail> for IssueDetail {
    fn from(raw: WireIssueDetail) -> Self {
        let issue: LinearIssue = raw.base.into();
        let issue_id = issue.id.clone();
        let comments = raw
            .comments
            .map(|c| {
                c.nodes
                    .into_iter()
                    .map(|comment| comment.into_model(&issue_id))
                    .collect()
            })
            .unwrap_or_default();
        let sub_issues = raw
            .children
            .map(|c| c.nodes.into_iter().map(LinearIssue::from).collect())
            .unwrap_or_default();
        Self {
            issue,
            comments,
            sub_issues,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueMutationData {
    #[serde(alias = "issueCreate", alias = "issueUpdate")]
    pub payload: IssueMutationPayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueMutationPayload {
    pub success: bool,
    pub issue: Option<WireIssue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommentCreateData {
    pub comment_create: CommentCreatePayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommentCreatePayload {
    pub success: bool,
    pub comment: Option<WireComment>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueArchiveData {
    pub issue_archive: IssueArchivePayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueArchivePayload {
    pub success: bool,
}

const fn default_true() -> bool {
    true
}
