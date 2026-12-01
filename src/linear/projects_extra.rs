use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    projects::{WireMilestone, WireProjectUpdate, PROJECT_FIELDS, PROJECT_UPDATE_FIELDS},
    types::{NodeConnection, WireProject},
    LinearClient,
};
use crate::models::{
    LinearProject, MilestoneInput, ProjectHealth, ProjectLabel, ProjectLink, ProjectMilestone,
    ProjectUpdate,
};

const MILESTONE_FIELDS: &str = "id name description targetDate sortOrder progress project { id }";

#[derive(Deserialize)]
struct ProjectLabelsPage {
    #[serde(rename = "projectLabels")]
    labels: NodeConnection<ProjectLabel>,
}

impl LinearClient {
    pub async fn create_project_link(
        &self,
        project: &str,
        label: &str,
        url: &str,
    ) -> Result<ProjectLink> {
        let field = "entityExternalLinkCreate";
        let query = "mutation($projectId: String!, $label: String!, $url: String!) {
            entityExternalLinkCreate(input: { projectId: $projectId, label: $label, url: $url }) {
                success entityExternalLink { id label url }
            }
        }";
        let vars = json!({"projectId":project, "label":label, "url":url});
        self.mutate(query, vars, field, "entityExternalLink").await
    }
    pub async fn update_project_link(
        &self,
        id: &str,
        label: Option<&str>,
        url: Option<&str>,
    ) -> Result<ProjectLink> {
        let field = "entityExternalLinkUpdate";
        let query = "mutation($id: String!, $input: EntityExternalLinkUpdateInput!) {
            entityExternalLinkUpdate(id: $id, input: $input) { success entityExternalLink { id label url } }
        }";
        let mut vars = json!({"id": id, "input": {}});
        if let Some(label) = label {
            vars["input"]["label"] = json!(label);
        }
        if let Some(url) = url {
            vars["input"]["url"] = json!(url);
        }
        self.mutate(query, vars, field, "entityExternalLink").await
    }
    pub async fn delete_project_link(&self, id: &str) -> Result<()> {
        let field = "entityExternalLinkDelete";
        let query = format!("mutation($id: String!) {{ {field}(id: $id) {{ success entityId }} }}");
        self.mutation_payload(&query, json!({"id": id}), field)
            .await
            .map(drop)
    }
    pub async fn create_project_label(
        &self,
        name: &str,
        color: Option<&str>,
    ) -> Result<ProjectLabel> {
        let field = "projectLabelCreate";
        let query = "mutation($input: ProjectLabelCreateInput!) {
            projectLabelCreate(input: $input) { success projectLabel { id name color } }
        }";
        let mut vars = json!({"input": {"name":name}});
        if let Some(color) = color {
            vars["input"]["color"] = json!(color);
        }
        self.mutate(query, vars, field, "projectLabel").await
    }

    pub async fn list_project_labels(&self) -> Result<Vec<ProjectLabel>> {
        self.more_project_labels(Vec::new(), None).await
    }

    pub(super) async fn more_project_labels(
        &self,
        mut labels: Vec<ProjectLabel>,
        mut after: Option<String>,
    ) -> Result<Vec<ProjectLabel>> {
        loop {
            let data: ProjectLabelsPage = self
                .execute_graphql(
                    "query ProjectLabels($after: String) {
                    projectLabels(first: 250, after: $after) {
                        nodes { id name color isGroup }
                        pageInfo { hasNextPage endCursor }
                    }
                }",
                    Some(json!({ "after": after })),
                )
                .await?;
            labels.extend(data.labels.nodes);
            match data
                .labels
                .page_info
                .filter(|p| p.has_next_page)
                .and_then(|p| p.end_cursor)
            {
                Some(cursor) => after = Some(cursor),
                None => return Ok(labels),
            }
        }
    }

    pub async fn delete_project(&self, id: &str) -> Result<()> {
        self.catalog_delete("projectDelete", id).await
    }

    pub async fn unarchive_project(&self, id: &str) -> Result<LinearProject> {
        let project: WireProject = self
            .catalog_restore("projectUnarchive", id, PROJECT_FIELDS)
            .await?;
        Ok(project.into())
    }

    pub async fn set_project_label(
        &self,
        id: &str,
        label: &str,
        add: bool,
    ) -> Result<Vec<ProjectLabel>> {
        let field = if add {
            "projectAddLabel"
        } else {
            "projectRemoveLabel"
        };
        #[derive(Deserialize)]
        struct Labels {
            labels: NodeConnection<ProjectLabel>,
        }

        let result: Labels = self
            .mutate(
                &format!(
                    "mutation($id: String!, $labelId: String!) {{
                {field}(id: $id, labelId: $labelId) {{
                    success project {{ labels(first: 30) {{ nodes {{ id name color }} }} }}
                }}
            }}"
                ),
                json!({ "id": id, "labelId": label }),
                field,
                "project",
            )
            .await?;
        Ok(result.labels.nodes)
    }

    pub async fn create_milestone(
        &self,
        project: &str,
        input: &MilestoneInput,
    ) -> Result<ProjectMilestone> {
        let mut input = milestone_json(input)?;
        input["projectId"] = json!(project);
        let raw: WireMilestone = self.mutate(
            &format!("mutation($input: ProjectMilestoneCreateInput!) {{
                projectMilestoneCreate(input: $input) {{ success projectMilestone {{ {MILESTONE_FIELDS} }} }}
            }}"),
            json!({ "input": input }), "projectMilestoneCreate", "projectMilestone",
        ).await?;
        Ok(raw.into_model(project))
    }

    pub async fn update_milestone(
        &self,
        id: &str,
        input: &MilestoneInput,
    ) -> Result<ProjectMilestone> {
        let raw: WireMilestone = self.mutate(
            &format!("mutation($id: String!, $input: ProjectMilestoneUpdateInput!) {{
                projectMilestoneUpdate(id: $id, input: $input) {{ success projectMilestone {{ {MILESTONE_FIELDS} }} }}
            }}"),
            json!({ "id": id, "input": milestone_json(input)? }), "projectMilestoneUpdate", "projectMilestone",
        ).await?;
        Ok(raw.into_model(""))
    }

    pub async fn delete_milestone(&self, id: &str) -> Result<()> {
        self.catalog_delete("projectMilestoneDelete", id).await
    }

    pub async fn edit_project_update(
        &self,
        id: &str,
        body: &str,
        health: Option<ProjectHealth>,
    ) -> Result<ProjectUpdate> {
        let mut input = json!({ "body": body });
        if let Some(health) = health {
            input["health"] = json!(health.wire());
        }
        let raw: WireProjectUpdate = self
            .mutate(
                &format!(
                    "mutation($id: String!, $input: ProjectUpdateUpdateInput!) {{
                projectUpdateUpdate(id: $id, input: $input) {{
                    success projectUpdate {{ {PROJECT_UPDATE_FIELDS} project {{ id }} }}
                }}
            }}"
                ),
                json!({ "id": id, "input": input }),
                "projectUpdateUpdate",
                "projectUpdate",
            )
            .await?;
        Ok(raw.into_model(""))
    }

    pub async fn archive_project_update(&self, id: &str) -> Result<()> {
        self.catalog_delete("projectUpdateArchive", id).await
    }

    pub(super) async fn catalog_delete(&self, field: &str, id: &str) -> Result<()> {
        let query = format!("mutation($id: String!) {{ {field}(id: $id) {{ success }} }}");
        self.mutation_payload(&query, json!({ "id": id }), field)
            .await?;
        Ok(())
    }

    pub(super) async fn catalog_restore<T: serde::de::DeserializeOwned>(
        &self,
        field: &str,
        id: &str,
        fields: &str,
    ) -> Result<T> {
        let query = format!(
            "mutation($id: String!) {{ {field}(id: $id) {{ success entity {{ {fields} }} }} }}"
        );
        self.mutate(&query, json!({ "id": id }), field, "entity")
            .await
    }
}

fn milestone_json(input: &MilestoneInput) -> Result<Value> {
    let mut value = serde_json::to_value(input)?;
    if input.target_date.as_deref() == Some("") {
        value["targetDate"] = Value::Null;
    }
    Ok(value)
}
