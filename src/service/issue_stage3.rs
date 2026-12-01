use std::path::Path;

use anyhow::{Context, Result};

use super::{issue_extras::demo_id, resolve, LinearService, ServiceBackend};
use crate::{
    demo::v03,
    models::{CodedError, IssueAttachment, IssueHistoryEntry, IssueTemplate, LinearComment},
};

impl LinearService {
    pub async fn get_issue_history(&self, id: &str, limit: u32) -> Result<Vec<IssueHistoryEntry>> {
        match &self.backend {
            ServiceBackend::Live { client } => client.issue_history(id, limit).await,
            ServiceBackend::Demo { .. } => {
                let issue = self.get_issue(id).await?.issue;
                Ok(self.demo_history.list(&issue, limit))
            }
        }
    }

    pub async fn list_templates(&self, team: Option<&str>) -> Result<Vec<IssueTemplate>> {
        let templates = match &self.backend {
            ServiceBackend::Live { client } => client.list_templates().await?,
            ServiceBackend::Demo { .. } => self.storage.list_templates()?,
        };
        let team = if let Some(spec) = team {
            self.ensure_metadata_ready().await?;
            Some(resolve::resolve_team(&self.storage, spec)?)
        } else {
            None
        };
        let mut templates: Vec<_> = templates
            .into_iter()
            .filter(|t| {
                team.as_ref()
                    .is_none_or(|team| t.team_id.as_ref().is_none_or(|id| id == &team.id))
            })
            .collect();
        templates.sort_by(|a, b| {
            a.sort_order
                .total_cmp(&b.sort_order)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(templates)
    }

    pub async fn set_comment_resolved(&self, id: &str, resolved: bool) -> Result<LinearComment> {
        let comment = match &self.backend {
            ServiceBackend::Live { client } => client.set_comment_resolved(id, resolved).await?,
            ServiceBackend::Demo { .. } => {
                let comment = self
                    .storage
                    .get_comment(id)?
                    .ok_or_else(|| CodedError::not_found(format!("Comment not found: {id}")))?;
                v03::set_comment_resolved(comment, resolved)
            }
        };
        self.storage
            .upsert_comments(&comment.issue_id, std::slice::from_ref(&comment))?;
        Ok(comment)
    }

    pub async fn upload_attachment(
        &self,
        id: &str,
        path: &Path,
        title: Option<&str>,
    ) -> Result<IssueAttachment> {
        let path = std::path::absolute(path)?;
        let filename = path
            .file_name()
            .context("File path has no filename")?
            .to_string_lossy();
        let title = title.unwrap_or(&filename);
        let source = path.clone();
        let bytes = tokio::task::spawn_blocking(move || std::fs::read(source))
            .await?
            .with_context(|| format!("Could not read {}", path.display()))?;
        let issue = self.get_issue(id).await?.issue;
        let attachment = match &self.backend {
            ServiceBackend::Live { client } => {
                client
                    .upload_attachment(&issue.id, &filename, bytes, title)
                    .await?
            }
            ServiceBackend::Demo { seq, .. } => {
                v03::local_attachment(&issue.id, demo_id("att", seq), title, &path)?
            }
        };
        self.storage.insert_issue_attachment(&attachment)?;
        Ok(attachment)
    }
}
