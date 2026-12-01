//! Read-only query operations on [`LinearService`].

use anyhow::Result;
use serde_json::{json, Value};

use super::{resolve, IssueListQuery, LinearService, ServiceBackend};
use crate::models::{
    CodedError, IssueDetail, IssueFilter, IssueSearchHit, LinearCycle, LinearIssue, LinearLabel,
    LinearProject, LinearTeam, LinearUser, WorkflowState, WorkflowStateType,
};

impl LinearService {
    pub async fn list_teams(&self) -> Result<Vec<LinearTeam>> {
        self.ensure_metadata_ready().await?;
        self.storage.list_teams()
    }

    pub async fn list_workflow_states(&self, team: Option<&str>) -> Result<Vec<WorkflowState>> {
        self.ensure_metadata_ready().await?;
        let team_id = match team.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(resolve::resolve_team(&self.storage, spec)?.id),
            None => None,
        };
        self.storage.list_workflow_states(team_id.as_deref())
    }

    pub async fn list_cycles(&self, team: Option<&str>) -> Result<Vec<LinearCycle>> {
        self.ensure_metadata_ready().await?;
        let team_id = match team.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(resolve::resolve_team(&self.storage, spec)?.id),
            None => None,
        };
        self.storage.list_cycles(team_id.as_deref())
    }

    pub async fn list_projects(&self) -> Result<Vec<LinearProject>> {
        self.ensure_metadata_ready().await?;
        self.storage.list_projects()
    }

    pub async fn list_labels(&self, team: Option<&str>) -> Result<Vec<LinearLabel>> {
        self.ensure_metadata_ready().await?;
        let team_id = match team.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(resolve::resolve_team(&self.storage, spec)?.id),
            None => None,
        };
        self.storage.list_labels(team_id.as_deref())
    }

    pub async fn list_users(&self) -> Result<Vec<LinearUser>> {
        self.ensure_metadata_ready().await?;
        self.storage.list_users()
    }

    pub async fn list_members_workload(
        &self,
        user_filter: Option<&str>,
    ) -> Result<Vec<crate::models::workspace::MemberWorkload>> {
        self.ensure_issues_ready().await?;
        let mut members = self.storage.cached_members_workload()?;
        if let Some(user) = user_filter {
            let id = resolve::resolve_user(&self.storage, user)?.id;
            members.retain(|member| member.id == id);
        }
        Ok(members)
    }

    pub async fn list_issues(&self, query: &IssueListQuery) -> Result<Vec<LinearIssue>> {
        let personal = query.created_by_me || query.subscribed;
        if personal {
            self.ensure_metadata_ready().await?;
        } else {
            self.ensure_issues_ready().await?;
        }
        let mut filter = IssueFilter {
            include_archived: query.include_archived,
            limit: if query.limit == 0 { 50 } else { query.limit },
            ..Default::default()
        };

        let mut resolved_team_id: Option<String> = None;
        if let Some(team_spec) = query
            .team
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let team = resolve::resolve_team(&self.storage, team_spec)?;
            filter.team_key = Some(team.key);
            resolved_team_id = Some(team.id);
        }

        if let Some(p) = query.priority {
            filter.priority = Some(resolve::validate_priority(p)?);
        }

        let multi_state_ids =
            self.apply_state_filter(query, resolved_team_id.as_deref(), &mut filter)?;

        let viewer = if query.mine || personal {
            Some(self.whoami().await?.viewer.id)
        } else {
            None
        };
        filter.creator_id = viewer.clone().filter(|_| query.created_by_me);
        filter.subscriber_id = viewer.clone().filter(|_| query.subscribed);
        if query.mine {
            filter.assignee_id = viewer;
        } else if let Some(assignee_spec) = query
            .assignee
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let user = resolve::resolve_user(&self.storage, assignee_spec)?;
            filter.assignee_id = Some(user.id);
        }

        if let Some(cycle_spec) = query
            .cycle
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let cycle =
                resolve::resolve_cycle(&self.storage, resolved_team_id.as_deref(), cycle_spec)?;
            filter.cycle_id = Some(cycle.id);
        }

        if let Some(proj_spec) = query
            .project
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let proj = resolve::resolve_project(&self.storage, proj_spec)?;
            filter.project_id = Some(proj.id);
        }

        if let Some(label_spec) = query
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            filter.label_name = Some(label_spec.to_string());
        }

        if let (true, ServiceBackend::Live { client }) = (personal, &self.backend) {
            return client
                .list_filtered_issues(
                    personal_filter(
                        &filter,
                        resolved_team_id.as_deref(),
                        multi_state_ids.as_deref(),
                    ),
                    filter.include_archived,
                    filter.limit,
                )
                .await;
        }

        if let Some(state_ids) = multi_state_ids {
            let base = self.storage.list_issues_filtered(&IssueFilter {
                limit: 500,
                ..filter.clone()
            })?;
            return Ok(base
                .into_iter()
                .filter(|i| state_ids.contains(&i.state_id))
                .take(filter.limit)
                .collect());
        }

        self.storage.list_issues_filtered(&filter)
    }

    fn apply_state_filter(
        &self,
        query: &IssueListQuery,
        team_id: Option<&str>,
        filter: &mut IssueFilter,
    ) -> Result<Option<Vec<String>>> {
        if query.triage {
            filter.state_type = Some(WorkflowStateType::Triage);
            filter.triage_visible_at = Some(crate::sync::now_rfc3339());
            return Ok(None);
        }
        let Some(st_spec) = query
            .state
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(None);
        };

        let state = resolve::resolve_state(&self.storage, team_id, st_spec)?;
        if team_id.is_some() {
            filter.state_id = Some(state.id);
            return Ok(None);
        }
        if matches!(
            st_spec.to_ascii_lowercase().as_str(),
            "triage" | "backlog" | "unstarted" | "started" | "completed" | "canceled" | "cancelled"
        ) {
            filter.state_type = Some(state.state_type);
            return Ok(None);
        }
        let matching_ids: Vec<String> = self
            .storage
            .list_workflow_states(None)?
            .into_iter()
            .filter(|s| s.name.eq_ignore_ascii_case(st_spec))
            .map(|s| s.id)
            .collect();
        if matching_ids.len() > 1 {
            return Ok(Some(matching_ids));
        }
        filter.state_id = Some(matching_ids.into_iter().next().unwrap_or(state.id));
        Ok(None)
    }

    pub async fn list_my_issues(
        &self,
        team: Option<&str>,
        limit: usize,
    ) -> Result<Vec<LinearIssue>> {
        self.list_issues(&IssueListQuery {
            team: team.map(str::to_string),
            mine: true,
            limit,
            ..Default::default()
        })
        .await
    }

    pub async fn list_triage(&self, team: Option<&str>, limit: usize) -> Result<Vec<LinearIssue>> {
        self.list_issues(&IssueListQuery {
            team: team.map(str::to_string),
            triage: true,
            limit,
            ..Default::default()
        })
        .await
    }

    pub async fn get_issue(&self, id_or_key: &str) -> Result<IssueDetail> {
        let key = id_or_key.trim();
        if key.is_empty() {
            return Err(CodedError::invalid_argument("issue ID or identifier is required").into());
        }
        match &self.backend {
            ServiceBackend::Demo { .. } => self
                .storage
                .get_issue_detail(key)?
                .ok_or_else(|| CodedError::not_found(format!("Issue not found: {key}")).into()),
            ServiceBackend::Live { client } => {
                if let Some(cached) = self.storage.get_issue_detail(key)? {
                    return Ok(cached);
                }
                let detail = client.get_issue_detail(key).await?;
                self.storage.store_issue_detail(&detail)?;
                Ok(detail)
            }
        }
    }

    pub async fn search_issues(
        &self,
        query: &str,
        team: Option<&str>,
        limit: usize,
    ) -> Result<Vec<IssueSearchHit>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(CodedError::invalid_argument("search query must not be empty").into());
        }
        self.ensure_issues_ready().await?;
        let team_key = match team.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(resolve::resolve_team(&self.storage, spec)?.key),
            None => None,
        };
        self.storage.search_issues(
            trimmed,
            team_key.as_deref(),
            if limit == 0 { 25 } else { limit },
        )
    }
}

fn personal_filter(
    filter: &IssueFilter,
    team: Option<&str>,
    state_ids: Option<&[String]>,
) -> Value {
    let mut result = json!({});
    for (relation, value) in [
        ("team", team),
        ("state", filter.state_id.as_deref()),
        ("assignee", filter.assignee_id.as_deref()),
        ("cycle", filter.cycle_id.as_deref()),
        ("project", filter.project_id.as_deref()),
        ("creator", filter.creator_id.as_deref()),
    ] {
        if let Some(id) = value {
            result[relation] = json!({"id": {"eq": id}});
        }
    }
    if let Some(ids) = state_ids {
        result["state"] = json!({"id": {"in": ids}});
    }
    if let Some(ty) = filter.state_type {
        result["state"] = json!({"type": {"eq": ty.as_str()}});
    }
    if let Some(priority) = filter.priority {
        result["priority"] = json!({"eq": priority});
    }
    if let Some(label) = &filter.label_name {
        result["labels"] = json!({"some": {"name": {"eqIgnoreCase": label}}});
    }
    if let Some(id) = &filter.subscriber_id {
        result["subscribers"] = json!({"some": {"id": {"eq": id}}});
    }
    result
}
