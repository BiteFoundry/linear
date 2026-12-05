//! Projects: detail query, create and update, and status updates.

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::{
    types::{NodeConnection, WireProject, WireProjectLead},
    LinearClient,
};
use crate::models::{
    CodedError, LinearProject, ProjectDetail, ProjectHealth, ProjectInput, ProjectLabel,
    ProjectLink, ProjectMember, ProjectMilestone, ProjectOverview, ProjectStatus, ProjectUpdate,
};

pub(super) const PROJECT_FIELDS: &str =
    "id name description progress health targetDate startDate url updatedAt \
     archivedAt trashed status { name type } lead { name displayName }";
pub(super) const PROJECT_UPDATE_FIELDS: &str =
    "id body health createdAt url user { name displayName }";

const QUERY_PROJECT_STATUSES: &str = r#"
query ProjectStatuses {
  projectStatuses(first: 50) {
    nodes { id name type }
  }
}
"#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireMilestone {
    project: Option<super::types::WireRefId>,
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    target_date: Option<String>,
    #[serde(default)]
    sort_order: f64,
    #[serde(default)]
    progress: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireProjectUpdate {
    project: Option<super::types::WireRefId>,
    id: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    health: Option<String>,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    user: Option<WireProjectLead>,
}

impl WireProjectUpdate {
    pub(super) fn into_model(self, project_id: &str) -> ProjectUpdate {
        ProjectUpdate {
            id: self.id,
            project_id: self
                .project
                .map_or_else(|| project_id.to_string(), |p| p.id),
            body: self.body,
            health: self.health.as_deref().and_then(ProjectHealth::parse),
            user_name: self.user.and_then(WireProjectLead::into_name),
            created_at: self.created_at,
            url: self.url,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireProjectDetail {
    #[serde(flatten)]
    base: WireProject,
    #[serde(default)]
    project_milestones: Option<NodeConnection<WireMilestone>>,
    #[serde(default)]
    project_updates: Option<NodeConnection<WireProjectUpdate>>,
    content: Option<String>,
    members: Option<NodeConnection<ProjectMember>>,
    external_links: Option<NodeConnection<ProjectLink>>,
    labels: Option<NodeConnection<ProjectLabel>>,
    #[serde(default)]
    scope_history: Vec<f64>,
    #[serde(default)]
    completed_scope_history: Vec<f64>,
}

#[derive(Debug, Deserialize)]
struct ProjectDetailData {
    project: Option<WireProjectDetail>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectStatusesData {
    project_statuses: NodeConnection<ProjectStatus>,
}

impl LinearClient {
    /// Fetches a project with its milestones and its 20 most recent status updates.
    pub async fn get_project_detail(&self, id: &str) -> Result<ProjectDetail> {
        let id = id.trim();
        let query = format!(
            r#"
query ProjectDetail($id: String!) {{
  project(id: $id) {{
    {PROJECT_FIELDS}
    content
    members(first: 50) {{ nodes {{ id name displayName }} }}
    externalLinks(first: 30) {{ nodes {{ id label url }} }}
    labels(first: 30) {{ nodes {{ id name color }} }}
    scopeHistory
    completedScopeHistory
    projectMilestones(first: 50) {{
      nodes {{ id name description targetDate sortOrder progress }}
    }}
    projectUpdates(first: 20) {{
      nodes {{ {PROJECT_UPDATE_FIELDS} }}
    }}
  }}
}}
"#
        );
        let data: ProjectDetailData = self
            .execute_graphql(&query, Some(json!({ "id": id })))
            .await?;
        let raw = data
            .project
            .ok_or_else(|| CodedError::not_found(format!("Project not found: {id}")))?;
        let project = LinearProject::from(raw.base);
        let milestones = raw
            .project_milestones
            .map(|c| c.nodes)
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.into_model(&project.id))
            .collect();
        let updates = raw
            .project_updates
            .map(|c| c.nodes)
            .unwrap_or_default()
            .into_iter()
            .map(|u| u.into_model(&project.id))
            .collect();
        let labels = raw.labels.map(|c| c.nodes).unwrap_or_default();
        let overview = ProjectOverview {
            content: raw.content,
            members: raw.members.map(|c| c.nodes).unwrap_or_default(),
            external_links: raw.external_links.map(|c| c.nodes).unwrap_or_default(),
            label_ids: labels.iter().map(|label| label.id.clone()).collect(),
            label_names: labels.into_iter().map(|label| label.name).collect(),
            scope_history: raw.scope_history,
            completed_scope_history: raw.completed_scope_history,
        };
        Ok(ProjectDetail {
            overview,
            project,
            milestones,
            updates,
        })
    }

    /// Creates a project; `input` needs a name and at least one team.
    pub async fn create_project(&self, input: &ProjectInput) -> Result<LinearProject> {
        let query = format!(
            r#"
mutation CreateProject($input: ProjectCreateInput!) {{
  projectCreate(input: $input) {{
    success
    project {{ {PROJECT_FIELDS} }}
  }}
}}
"#
        );
        let variables = json!({ "input": project_input_json(input) });
        let project: WireProject = self
            .mutate(&query, variables, "projectCreate", "project")
            .await?;
        Ok(project.into())
    }

    pub async fn update_project(&self, id: &str, input: &ProjectInput) -> Result<LinearProject> {
        let query = format!(
            r#"
mutation UpdateProject($id: String!, $input: ProjectUpdateInput!) {{
  projectUpdate(id: $id, input: $input) {{
    success
    project {{ {PROJECT_FIELDS} }}
  }}
}}
"#
        );
        let variables = json!({ "id": id.trim(), "input": project_input_json(input) });
        let project: WireProject = self
            .mutate(&query, variables, "projectUpdate", "project")
            .await?;
        Ok(project.into())
    }

    /// Posts a status update to a project, optionally reporting its health.
    pub async fn create_project_update(
        &self,
        project_id: &str,
        body: &str,
        health: Option<ProjectHealth>,
    ) -> Result<ProjectUpdate> {
        let query = format!(
            r#"
mutation PostProjectUpdate($input: ProjectUpdateCreateInput!) {{
  projectUpdateCreate(input: $input) {{
    success
    projectUpdate {{ {PROJECT_UPDATE_FIELDS} }}
  }}
}}
"#
        );
        let project_id = project_id.trim();
        let mut input = json!({ "projectId": project_id, "body": body });
        if let Some(health) = health {
            input["health"] = json!(health.wire());
        }
        let update: WireProjectUpdate = self
            .mutate(
                &query,
                json!({ "input": input }),
                "projectUpdateCreate",
                "projectUpdate",
            )
            .await?;
        Ok(update.into_model(project_id))
    }

    /// Lists the statuses this workspace's projects can be in.
    pub async fn list_project_statuses(&self) -> Result<Vec<ProjectStatus>> {
        let data: ProjectStatusesData = self.execute_graphql(QUERY_PROJECT_STATUSES, None).await?;
        Ok(data.project_statuses.nodes)
    }
}

impl WireMilestone {
    pub(super) fn into_model(self, project_id: &str) -> ProjectMilestone {
        ProjectMilestone {
            id: self.id,
            project_id: self
                .project
                .map_or_else(|| project_id.to_string(), |p| p.id),
            name: self.name,
            description: self.description.filter(|d| !d.trim().is_empty()),
            target_date: self.target_date,
            sort_order: self.sort_order,
            progress: self.progress,
        }
    }
}

fn project_input_json(input: &ProjectInput) -> Value {
    let mut obj = Map::new();
    let mut set = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            obj.insert(key.to_string(), value);
        }
    };
    set("name", input.name.as_deref().map(Value::from));
    set("description", input.description.as_deref().map(Value::from));
    set("teamIds", input.team_ids.as_ref().map(|ids| json!(ids)));
    set("leadId", input.lead_id.as_deref().map(text_or_null));
    set("statusId", input.status_id.as_deref().map(Value::from));
    set("targetDate", input.target_date.as_deref().map(text_or_null));
    set("startDate", input.start_date.as_deref().map(text_or_null));
    Value::Object(obj)
}

/// An empty string asks Linear to clear the field.
fn text_or_null(text: &str) -> Value {
    if text.is_empty() {
        Value::Null
    } else {
        Value::from(text)
    }
}
