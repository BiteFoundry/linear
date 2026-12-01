//! Custom views on [`LinearService`]: the saved views and the issues each one selects.

use anyhow::Result;
use serde_json::{json, Map, Value};

use super::{resolve, LinearService, ServiceBackend};
use crate::{
    models::{CodedError, CustomView, IssueFilter, LinearIssue},
    storage::views::fetched_key,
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
        let never_fetched = self
            .storage
            .get_sync_cursor(&fetched_key(&view.id))?
            .is_none();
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
            let filter = view.filter_data.as_ref().unwrap_or(&Value::Null);
            let issues = self.storage.list_issues_filtered(&IssueFilter::default())?;
            let issues: Vec<_> = issues
                .into_iter()
                .filter(|issue| {
                    view.team_id.as_ref().is_none_or(|id| issue.team_id == *id)
                        && demo_matches(issue, filter)
                })
                .collect();
            self.store_view_results(view, &issues)?;
            return Ok(issues);
        };
        let issues = client.list_view_issues(&view.id, VIEW_ISSUE_LIMIT).await?;
        self.storage.upsert_issues_batch(&issues)?;
        self.store_view_results(view, &issues)?;
        Ok(issues)
    }

    fn store_view_results(&self, view: &CustomView, issues: &[LinearIssue]) -> Result<()> {
        let ids: Vec<&str> = issues.iter().map(|i| i.id.as_str()).collect();
        self.storage.store_view_issues(&view.id, &ids)?;
        self.storage
            .set_sync_cursor(&fetched_key(&view.id), &now_rfc3339())
    }

    pub async fn create_custom_view(
        &self,
        name: &str,
        team: Option<&str>,
        filter: Value,
        shared: bool,
    ) -> Result<CustomView> {
        self.ensure_metadata_ready().await?;
        let team_id = team
            .map(|team| resolve::resolve_team(&self.storage, team).map(|t| t.id))
            .transpose()?;
        let view = match &self.backend {
            ServiceBackend::Live { client } => {
                let mut input = json!({ "name": name, "filterData": filter, "shared": shared });
                if let Some(team_id) = team_id {
                    input["teamId"] = json!(team_id);
                }
                client.create_custom_view(input).await?
            }
            ServiceBackend::Demo { seq, .. } => CustomView {
                id: format!(
                    "view-{}",
                    seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                ),
                name: name.into(),
                description: None,
                icon: None,
                color: None,
                shared,
                model_name: "Issue".into(),
                team_id,
                owner_name: Some(crate::demo::demo_viewer_context().viewer.name),
                filter_data: Some(filter),
            },
        };
        self.storage.upsert_custom_view(&view, false)?;
        Ok(view)
    }

    pub async fn get_custom_view(&self, spec: &str) -> Result<CustomView> {
        self.ensure_knowledge_ready().await?;
        resolve::resolve_custom_view(&self.storage, spec)
    }

    pub async fn update_custom_view(
        &self,
        spec: &str,
        name: Option<&str>,
        filter: Option<Value>,
    ) -> Result<CustomView> {
        let mut view = self.get_custom_view(spec).await?;
        let filter_changed = filter.is_some();
        match &self.backend {
            ServiceBackend::Live { client } => {
                let mut input = json!({});
                if let Some(name) = name {
                    input["name"] = json!(name);
                }
                if let Some(filter) = filter {
                    input["filterData"] = filter;
                }
                view = client.update_custom_view(&view.id, input).await?;
            }
            ServiceBackend::Demo { .. } => {
                if let Some(name) = name {
                    view.name = name.into();
                }
                if let Some(filter) = filter {
                    view.filter_data = Some(filter);
                }
            }
        }
        self.storage.upsert_custom_view(&view, filter_changed)?;
        Ok(view)
    }

    pub async fn delete_custom_view(&self, spec: &str) -> Result<()> {
        let view = self.get_custom_view(spec).await?;
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_custom_view(&view.id).await?;
        }
        self.storage.delete_custom_view(&view.id)
    }
}

/// Builds the issue filter used by both the CLI and TUI.
pub fn issue_view_filter(
    state: Value,
    priorities: &[i32],
    users: &[String],
    unassigned: bool,
    labels: &[String],
) -> Value {
    let ids = json!({"id": {"in": users}});
    let empty = json!({"null": true});
    let assignee = match (users.is_empty(), unassigned) {
        (false, false) => ids,
        (true, true) => empty,
        (false, true) => json!({"or": [ids, empty]}),
        (true, false) => Value::Null,
    };
    let filter: Map<_, _> = [
        ("state", !state.is_null(), state),
        (
            "priority",
            !priorities.is_empty(),
            json!({"in": priorities}),
        ),
        ("assignee", !assignee.is_null(), assignee),
        (
            "labels",
            !labels.is_empty(),
            json!({"some": {"id": {"in": labels}}}),
        ),
    ]
    .into_iter()
    .filter(|(_, enabled, _)| *enabled)
    .map(|(key, _, value)| (key.into(), value))
    .collect();
    Value::Object(filter)
}

fn demo_matches(issue: &LinearIssue, filter: &Value) -> bool {
    let matches_id = |actual: &str, comparator: &Value| {
        comparator["in"]
            .as_array()
            .is_none_or(|values| values.iter().any(|v| v == actual))
    };
    let user_matches = |assignee: &Value| match issue.assignee_id.as_deref() {
        Some(id) => assignee["null"] != true && matches_id(id, &assignee["id"]),
        None => assignee["id"].is_null(),
    };
    let assignee = &filter["assignee"];
    let labels = &filter["labels"]["some"];
    matches_id(issue.state_type.as_str(), &filter["state"]["type"])
        && matches_id(&issue.state_id, &filter["state"]["id"])
        && filter["priority"]["in"]
            .as_array()
            .is_none_or(|values| values.iter().any(|v| v == issue.priority))
        && assignee["or"].as_array().map_or_else(
            || user_matches(assignee),
            |terms| terms.iter().any(user_matches),
        )
        && (labels.is_null()
            || issue
                .label_ids
                .iter()
                .any(|id| matches_id(id, &labels["id"])))
}
