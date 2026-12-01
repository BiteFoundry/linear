//! Custom views: the saved views and the issues Linear's filter selects for one.

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    favorites::mutation_payload,
    queries::ISSUE_FIELDS,
    types::{NodeConnection, WireIssue, WireProjectLead},
    LinearClient,
};
use crate::models::{CustomView, LinearIssue};

const FIELDS: &str = "id name description icon color shared modelName filterData team { id }
                     owner { name displayName }";

#[derive(Debug, Deserialize)]
struct WireId {
    id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCustomView {
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    shared: bool,
    #[serde(default)]
    model_name: String,
    #[serde(default)]
    team: Option<WireId>,
    #[serde(default)]
    owner: Option<WireProjectLead>,
    filter_data: Option<Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CustomViewsData {
    custom_views: NodeConnection<WireCustomView>,
}

#[derive(Debug, Deserialize)]
struct ViewIssues {
    issues: NodeConnection<WireIssue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewIssuesData {
    custom_view: ViewIssues,
}

impl LinearClient {
    pub async fn list_custom_views(&self) -> Result<Vec<CustomView>> {
        let query =
            format!("query CustomViews {{ customViews(first: 100) {{ nodes {{ {FIELDS} }} }} }}");
        let data: CustomViewsData = self.execute_graphql(&query, None).await?;
        Ok(data
            .custom_views
            .nodes
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub async fn create_custom_view(&self, input: Value) -> Result<CustomView> {
        let query = format!(
            "mutation CustomViewCreate($input: CustomViewCreateInput!) {{
            customViewCreate(input: $input) {{ success customView {{ {FIELDS} }} }}
        }}"
        );
        self.write_custom_view(&query, "customViewCreate", json!({"input": input}))
            .await
    }

    pub async fn update_custom_view(&self, id: &str, input: Value) -> Result<CustomView> {
        let query = format!(
            "mutation CustomViewUpdate($id: String!, $input: CustomViewUpdateInput!) {{
            customViewUpdate(id: $id, input: $input) {{ success customView {{ {FIELDS} }} }}
        }}"
        );
        self.write_custom_view(
            &query,
            "customViewUpdate",
            json!({"id": id, "input": input}),
        )
        .await
    }

    pub async fn delete_custom_view(&self, id: &str) -> Result<()> {
        self.delete_reference("CustomViewDelete", "customViewDelete", id)
            .await
    }

    async fn write_custom_view(
        &self,
        query: &str,
        operation: &str,
        vars: Value,
    ) -> Result<CustomView> {
        let data: Value = self.execute_graphql(query, Some(vars)).await?;
        let mut payload = mutation_payload(data, operation)?;
        Ok(serde_json::from_value::<WireCustomView>(payload["customView"].take())?.into())
    }

    /// Fetches the first `first` issues of a custom view, in the order Linear returns them.
    pub async fn list_view_issues(&self, view_id: &str, first: usize) -> Result<Vec<LinearIssue>> {
        let query = format!(
            r#"
query ViewIssues($id: String!, $first: Int!) {{
  customView(id: $id) {{
    issues(first: $first) {{
      nodes {{
        {ISSUE_FIELDS}
      }}
    }}
  }}
}}
"#
        );
        let data: ViewIssuesData = self
            .execute_graphql(
                &query,
                Some(json!({ "id": view_id.trim(), "first": first })),
            )
            .await?;
        Ok(data
            .custom_view
            .issues
            .nodes
            .into_iter()
            .map(Into::into)
            .collect())
    }
}

impl From<WireCustomView> for CustomView {
    fn from(raw: WireCustomView) -> Self {
        Self {
            id: raw.id,
            name: raw.name,
            description: raw.description.filter(|d| !d.trim().is_empty()),
            icon: raw.icon,
            color: raw.color,
            shared: raw.shared,
            model_name: raw.model_name,
            team_id: raw.team.map(|t| t.id),
            owner_name: raw.owner.and_then(WireProjectLead::into_name),
            filter_data: raw.filter_data,
        }
    }
}
