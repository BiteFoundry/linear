use anyhow::Result;

use super::{resolve, LinearService, ServiceBackend};
use crate::models::{Favorite, FavoriteKind};

impl LinearService {
    pub async fn list_favorites(&self) -> Result<Vec<Favorite>> {
        if let ServiceBackend::Live { client } = &self.backend {
            self.storage
                .replace_favorites(&client.list_favorites().await?)?;
        }
        self.storage.list_favorites()
    }

    pub async fn add_favorite(&self, kind: FavoriteKind, spec: &str) -> Result<Favorite> {
        let (id, label) = match kind {
            FavoriteKind::Issue => {
                let issue = self.get_issue(spec).await?.issue;
                (issue.id, format!("{} {}", issue.identifier, issue.title))
            }
            FavoriteKind::Project => {
                self.ensure_metadata_ready().await?;
                let project = resolve::resolve_project(&self.storage, spec)?;
                (project.id, project.name)
            }
            FavoriteKind::View => {
                self.ensure_knowledge_ready().await?;
                let view = resolve::resolve_custom_view(&self.storage, spec)?;
                (view.id, view.name)
            }
            FavoriteKind::Document => {
                self.ensure_knowledge_ready().await?;
                let document = resolve::resolve_document(&self.storage, spec)?;
                (document.id, document.title)
            }
        };
        let favorite = match &self.backend {
            ServiceBackend::Live { client } => client.add_favorite(kind, &id).await?,
            ServiceBackend::Demo { .. } => {
                let order = self
                    .storage
                    .list_favorites()?
                    .last()
                    .map_or(0.0, |f| f.sort_order + 1.0);
                Favorite::demo(kind, id, label, order)
            }
        };
        self.storage.upsert_favorite(&favorite)?;
        Ok(favorite)
    }

    pub async fn remove_favorite(&self, id: &str) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            client.remove_favorite(id).await?;
        }
        self.storage.delete_favorite(id)
    }
}
