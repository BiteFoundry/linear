//! Initiatives: the workspace's strategic goals and the projects under each.

use anyhow::Result;
use serde::Deserialize;

use super::{
    types::{NodeConnection, WireProjectLead},
    LinearClient,
};
use crate::models::{LinearInitiative, ProjectHealth};

const QUERY_INITIATIVES: &str = r#"
query Initiatives {
  initiatives(first: 50) {
    nodes {
      id
      name
      description
      status
      health
      targetDate
      url
      owner { name displayName }
      projects(first: 50) { nodes { id } }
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
struct WireInitiative {
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    health: Option<String>,
    #[serde(default)]
    target_date: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    owner: Option<WireProjectLead>,
    #[serde(default)]
    projects: NodeConnection<WireId>,
}

#[derive(Debug, Default, Deserialize)]
struct InitiativesData {
    initiatives: NodeConnection<WireInitiative>,
}

impl LinearClient {
    /// Lists the workspace's initiatives with the IDs of their projects.
    pub async fn list_initiatives(&self) -> Result<Vec<LinearInitiative>> {
        let data: InitiativesData = self.execute_graphql(QUERY_INITIATIVES, None).await?;
        Ok(data
            .initiatives
            .nodes
            .into_iter()
            .map(|raw| LinearInitiative {
                id: raw.id,
                name: raw.name,
                description: raw.description.filter(|d| !d.trim().is_empty()),
                status: raw.status.to_ascii_lowercase(),
                health: raw.health.as_deref().and_then(ProjectHealth::parse),
                target_date: raw.target_date,
                owner_name: raw.owner.and_then(WireProjectLead::into_name),
                url: raw.url,
                project_ids: raw.projects.nodes.into_iter().map(|p| p.id).collect(),
            })
            .collect())
    }
}
