//! Initiatives on [`LinearService`].

use anyhow::Result;

use super::{resolve, LinearService};
use crate::models::{InitiativeDetail, LinearInitiative};

impl LinearService {
    pub async fn list_initiatives(&self) -> Result<Vec<LinearInitiative>> {
        self.ensure_knowledge_ready().await?;
        self.storage.list_initiatives()
    }

    /// Returns an initiative with the cached projects it groups.
    pub async fn get_initiative(&self, spec: &str) -> Result<InitiativeDetail> {
        self.ensure_knowledge_ready().await?;
        self.ensure_metadata_ready().await?;
        let initiative = resolve::resolve_initiative(&self.storage, spec)?;
        let projects = self
            .storage
            .list_projects()?
            .into_iter()
            .filter(|p| initiative.project_ids.contains(&p.id))
            .collect();
        Ok(InitiativeDetail {
            initiative,
            projects,
        })
    }
}
