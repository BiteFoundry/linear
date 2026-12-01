//! Custom views on [`LinearService`]: the saved views and the issues each one selects.

use anyhow::Result;

use super::{resolve, IssueListQuery, LinearService, ServiceBackend};
use crate::{
    models::{CodedError, CustomView, LinearIssue},
    sync::now_rfc3339,
};

/// How many issues of a view are fetched and cached.
const VIEW_ISSUE_LIMIT: usize = 100;

impl LinearService {
    pub async fn list_custom_views(&self) -> Result<Vec<CustomView>> {
        self.ensure_knowledge_ready().await?;
        self.storage.list_custom_views()
    }

    /// Returns the issues of a custom view as last fetched, fetching them once if they never
    /// were (see [`Self::refresh_view_issues`]).
    pub async fn get_view_issues(&self, spec: &str) -> Result<Vec<LinearIssue>> {
        self.ensure_knowledge_ready().await?;
        let view = resolve::resolve_custom_view(&self.storage, spec)?;
        let never_fetched = self.storage.get_sync_cursor(&fetched_key(&view))?.is_none();
        if never_fetched || self.is_demo() {
            return self.fetch_view_issues(&view).await;
        }
        self.storage.list_view_issues(&view.id)
    }

    /// Asks Linear which issues a custom view selects now, and caches them.
    pub async fn refresh_view_issues(&self, spec: &str) -> Result<Vec<LinearIssue>> {
        self.ensure_knowledge_ready().await?;
        let view = resolve::resolve_custom_view(&self.storage, spec)?;
        self.fetch_view_issues(&view).await
    }

    async fn fetch_view_issues(&self, view: &CustomView) -> Result<Vec<LinearIssue>> {
        if view.model_name != "Issue" {
            return Err(CodedError::invalid_argument(format!(
                "view `{}` lists {}s, not issues",
                view.name,
                view.model_name.to_lowercase()
            ))
            .into());
        }
        let ServiceBackend::Live { client } = &self.backend else {
            // The demo has no filter engine; its three views map to fixed queries.
            return self.list_issues(&demo_view_query(&view.id)).await;
        };
        let issues = client.list_view_issues(&view.id, VIEW_ISSUE_LIMIT).await?;
        self.storage.upsert_issues_batch(&issues)?;
        let ids: Vec<&str> = issues.iter().map(|i| i.id.as_str()).collect();
        self.storage.store_view_issues(&view.id, &ids)?;
        self.storage
            .set_sync_cursor(&fetched_key(view), &now_rfc3339())?;
        Ok(issues)
    }
}

fn fetched_key(view: &CustomView) -> String {
    format!("view_issues_fetched_at:{}", view.id)
}

fn demo_view_query(view_id: &str) -> IssueListQuery {
    let base = IssueListQuery {
        limit: VIEW_ISSUE_LIMIT,
        ..Default::default()
    };
    match view_id {
        "view-mine" => IssueListQuery { mine: true, ..base },
        "view-urgent" => IssueListQuery {
            priority: Some(1),
            ..base
        },
        _ => IssueListQuery {
            label: Some("bug".to_string()),
            ..base
        },
    }
}
