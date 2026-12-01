use anyhow::Result;
use serde::Serialize;

use super::{LinearService, ServiceBackend};
use crate::models::{CodedError, LinearDocument, LinearIssue, LinearProject};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum SearchScope {
    #[default]
    All,
    Issues,
    Projects,
    Documents,
}

#[derive(Debug, Default, Serialize)]
pub struct RemoteSearchResults {
    pub issues: Vec<LinearIssue>,
    pub projects: Vec<LinearProject>,
    pub documents: Vec<LinearDocument>,
}

impl LinearService {
    /// Searches across the workspace with a per-kind limit.
    pub async fn search_remote(
        &self,
        query: &str,
        scope: SearchScope,
        limit: usize,
    ) -> Result<RemoteSearchResults> {
        let query = query.trim();
        if query.is_empty() {
            return Err(CodedError::invalid_argument("search query must not be empty").into());
        }
        let limit = if limit == 0 { 25 } else { limit };
        let mut results = RemoteSearchResults::default();
        match &self.backend {
            ServiceBackend::Live { client } => match scope {
                SearchScope::All => {
                    (results.issues, results.projects, results.documents) = tokio::try_join!(
                        client.search_issues_remote(query, limit),
                        client.search_projects_remote(query, limit),
                        client.search_documents_remote(query, limit),
                    )?;
                }
                SearchScope::Issues => {
                    results.issues = client.search_issues_remote(query, limit).await?
                }
                SearchScope::Projects => {
                    results.projects = client.search_projects_remote(query, limit).await?
                }
                SearchScope::Documents => {
                    results.documents = client.search_documents_remote(query, limit).await?
                }
            },
            ServiceBackend::Demo { .. } => {
                if matches!(scope, SearchScope::All | SearchScope::Issues) {
                    results.issues = self
                        .storage
                        .search_cached_issues(query, None, limit, true)?
                        .into_iter()
                        .map(|hit| hit.issue)
                        .collect();
                }
                if matches!(scope, SearchScope::All | SearchScope::Projects) {
                    let query = query.to_lowercase();
                    results.projects = self
                        .storage
                        .list_projects()?
                        .into_iter()
                        .filter(|project| {
                            let name = project.name.to_lowercase();
                            let description = project
                                .description
                                .as_deref()
                                .unwrap_or_default()
                                .to_lowercase();
                            query
                                .split_whitespace()
                                .all(|term| name.contains(term) || description.contains(term))
                        })
                        .take(limit)
                        .collect();
                }
                if matches!(scope, SearchScope::All | SearchScope::Documents) {
                    results.documents = self.storage.find_documents(query, limit)?;
                }
            }
        }
        Ok(results)
    }
}
