//! Custom views: the saved views and the issues Linear's filter selects for one.

use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

use super::{
    queries::ISSUE_FIELDS,
    types::{NodeConnection, WireIssue, WireProjectLead},
    LinearClient,
};
use crate::models::{CustomView, LinearIssue};

const QUERY_CUSTOM_VIEWS: &str = r#"
query CustomViews {
  customViews(first: 100) {
    nodes {
      id
      name
      description
      icon
      color
      shared
      modelName
      team { id }
      owner { name displayName }
    }
  }
}
"#;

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
        let data: CustomViewsData = self.execute_graphql(QUERY_CUSTOM_VIEWS, None).await?;
        Ok(data
            .custom_views
            .nodes
            .into_iter()
            .map(|raw| CustomView {
                id: raw.id,
                name: raw.name,
                description: raw.description.filter(|d| !d.trim().is_empty()),
                icon: raw.icon,
                color: raw.color,
                shared: raw.shared,
                model_name: raw.model_name,
                team_id: raw.team.map(|t| t.id),
                owner_name: raw.owner.and_then(WireProjectLead::into_name),
            })
            .collect())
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
