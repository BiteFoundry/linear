use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::json;

use super::{resolve, LinearService, ServiceBackend};
use crate::{
    linear::{IssueFilterSuggestion, SemanticSearchHit, SemanticSearchType},
    models::{
        CodedError, IssueFilter, LinearDocument, LinearIssue, LinearProject, WorkflowStateType,
    },
};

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
    /// Returns mixed resource types in relevance order.
    pub async fn semantic_search(
        &self,
        query: &str,
        types: &[SemanticSearchType],
        limit: usize,
        include_archived: bool,
    ) -> Result<Vec<SemanticSearchHit>> {
        use SemanticSearchType::*;
        let query = query.trim();
        if query.is_empty() {
            return Err(CodedError::invalid_argument("search query must not be empty").into());
        }
        if let ServiceBackend::Live { client } = &self.backend {
            return client
                .semantic_search(query, types, limit, include_archived)
                .await;
        }

        let mut hits = Vec::new();
        let includes = |kind| types.is_empty() || types.contains(&kind);
        if includes(Issue) {
            let issues = self
                .storage
                .search_cached_issues(query, None, limit, include_archived)?;
            hits.extend(
                issues
                    .into_iter()
                    .map(|hit| SemanticSearchHit::from(hit.issue)),
            );
        }
        let normalized = query.to_lowercase();
        if includes(Project) {
            let mut projects = self.storage.list_projects()?;
            if include_archived {
                projects.extend(self.storage.archived_projects()?);
            }
            let projects = projects
                .into_iter()
                .filter(|p| text_matches(&normalized, &p.name, p.description.as_deref()));
            hits.extend(projects.take(limit).map(SemanticSearchHit::Project));
        }
        if includes(Initiative) {
            let initiatives = self
                .storage
                .list_initiatives()?
                .into_iter()
                .filter(|i| text_matches(&normalized, &i.name, i.description.as_deref()));
            hits.extend(initiatives.take(limit).map(SemanticSearchHit::Initiative));
        }
        if includes(Document) && hits.len() < limit {
            let docs = self
                .storage
                .find_documents(query, limit - hits.len(), include_archived)?;
            hits.extend(docs.into_iter().map(SemanticSearchHit::Document));
        }
        hits.truncate(limit);
        Ok(hits)
    }

    pub async fn suggest_issue_filter(
        &self,
        prompt: &str,
        team_id: Option<&str>,
        project_id: Option<&str>,
    ) -> Result<IssueFilterSuggestion> {
        let prompt = prompt.trim();
        if prompt.is_empty() {
            return Err(CodedError::invalid_argument("filter prompt must not be empty").into());
        }
        if let ServiceBackend::Live { client } = &self.backend {
            return client
                .suggest_issue_filter(prompt, team_id, project_id)
                .await;
        }
        let (state, priority) = demo_filter_terms(prompt);
        let filter = (state.is_some() || priority.is_some()).then(|| {
            json!({
                "state": state.map(|state| json!({ "type": { "eq": state.as_str() } })),
                "priority": priority.map(|priority| json!({ "eq": priority })),
                "team": team_id.map(|id| json!({ "id": { "eq": id } })),
                "project": project_id.map(|id| json!({ "id": { "eq": id } })),
            })
        });
        Ok(IssueFilterSuggestion {
            filter,
            log_id: None,
        })
    }

    pub async fn search_issues_by_filter_prompt(
        &self,
        prompt: &str,
        team_id: Option<&str>,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<LinearIssue>> {
        let filter = self
            .suggest_issue_filter(prompt, team_id, project_id)
            .await?
            .filter
            .context("No issue filter suggested")?;
        match &self.backend {
            ServiceBackend::Live { client } => client.search_issues_by_filter(filter, limit).await,
            ServiceBackend::Demo { .. } => {
                let (state_type, priority) = demo_filter_terms(prompt);
                self.storage.list_issues_filtered(&IssueFilter {
                    team_key: team_id
                        .map(|id| resolve::resolve_team(&self.storage, id).map(|t| t.key))
                        .transpose()?,
                    project_id: project_id.map(str::to_owned),
                    state_type,
                    priority,
                    limit,
                    ..Default::default()
                })
            }
        }
    }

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
                        .filter(|p| text_matches(&query, &p.name, p.description.as_deref()))
                        .take(limit)
                        .collect();
                }
                if matches!(scope, SearchScope::All | SearchScope::Documents) {
                    results.documents = self.storage.find_documents(query, limit, false)?;
                }
            }
        }
        Ok(results)
    }
}

fn text_matches(query: &str, title: &str, description: Option<&str>) -> bool {
    let title = title.to_lowercase();
    let description = description.unwrap_or_default().to_lowercase();
    query
        .split_whitespace()
        .all(|term| title.contains(term) || description.contains(term))
}

fn demo_filter_terms(prompt: &str) -> (Option<WorkflowStateType>, Option<i32>) {
    use WorkflowStateType::*;
    let prompt = prompt.to_ascii_lowercase();
    let mut words = prompt.split(|ch: char| !ch.is_ascii_alphabetic());
    let state = words.clone().find_map(|word| match word {
        "completed" | "done" => Some(Completed),
        "started" | "progress" => Some(Started),
        "todo" | "unstarted" => Some(Unstarted),
        "canceled" | "cancelled" => Some(Canceled),
        "backlog" => Some(Backlog),
        "triage" => Some(Triage),
        _ => None,
    });
    let priority = words.find_map(|word| match word {
        "urgent" => Some(1),
        "high" => Some(2),
        "medium" => Some(3),
        "low" => Some(4),
        _ => None,
    });
    (state, priority)
}
