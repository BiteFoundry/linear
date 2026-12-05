//! Mutating issue and comment operations on [`LinearService`].

use std::sync::atomic::Ordering;

use anyhow::Result;
use chrono::Utc;

use super::{
    issue_extras, issue_ops, resolve, ArchiveOutcome, CreateIssueRequest, LinearService,
    ServiceBackend, UpdateIssueRequest,
};
use crate::models::{
    CodedError, CreateIssueInput, LinearComment, LinearCycle, LinearIssue, LinearProject,
    LinearTeam, LinearUser, UpdateIssueInput, WorkflowState, WorkflowStateType,
};

pub(super) struct RelationSpecs<'a> {
    state: Option<&'a str>,
    assignee: Option<&'a str>,
    cycle: Option<&'a str>,
    project: Option<&'a str>,
    parent: Option<&'a str>,
    labels: Option<&'a [String]>,
}

impl<'a> RelationSpecs<'a> {
    pub(super) fn of_update(req: &'a UpdateIssueRequest) -> Self {
        Self {
            state: req.state.as_deref(),
            assignee: req.assignee.as_deref(),
            cycle: req.cycle.as_deref(),
            project: req.project.as_deref(),
            parent: req.parent.as_deref(),
            labels: req.labels.as_deref(),
        }
    }
}

#[derive(Clone)]
pub(super) struct ResolvedRelations {
    state: Option<WorkflowState>,
    assignee: Option<LinearUser>,
    cycle: Option<LinearCycle>,
    project: Option<LinearProject>,
    parent: Option<LinearIssue>,
    labels: Option<(Vec<String>, Vec<String>)>,
}

impl LinearService {
    pub(super) async fn resolve_relations(
        &self,
        team_id: &str,
        specs: RelationSpecs<'_>,
    ) -> Result<ResolvedRelations> {
        let state = match specs.state.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(resolve::resolve_state(&self.storage, Some(team_id), spec)?),
            None => None,
        };
        let assignee = match specs.assignee.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(resolve::resolve_user(&self.storage, spec)?),
            None => None,
        };
        let cycle = match specs.cycle.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(resolve::resolve_cycle(&self.storage, Some(team_id), spec)?),
            None => None,
        };
        let project = match specs.project.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(resolve::resolve_project(&self.storage, spec)?),
            None => None,
        };
        let parent = match specs.parent.map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => Some(self.get_issue(spec).await?.issue),
            None => None,
        };
        let labels = match specs.labels {
            Some(list) => Some(resolve::resolve_labels(&self.storage, Some(team_id), list)?),
            None => None,
        };
        Ok(ResolvedRelations {
            state,
            assignee,
            cycle,
            project,
            parent,
            labels,
        })
    }

    pub(super) async fn resolve_create_issue(
        &self,
        req: &CreateIssueRequest,
    ) -> Result<(LinearTeam, ResolvedRelations, Option<String>)> {
        if req.title.trim().is_empty() {
            return Err(CodedError::invalid_argument("issue title must not be empty").into());
        }
        if let Some(p) = req.priority {
            resolve::validate_priority(p)?;
        }
        let due_date = resolve::parse_due_date(req.due_date.as_deref())?.filter(|d| !d.is_empty());
        self.ensure_metadata_ready().await?;
        let team = resolve::resolve_team(&self.storage, &req.team)?;
        let rel = self
            .resolve_relations(
                &team.id,
                RelationSpecs {
                    state: req.state.as_deref(),
                    assignee: req.assignee.as_deref(),
                    cycle: req.cycle.as_deref(),
                    project: req.project.as_deref(),
                    parent: req.parent.as_deref(),
                    labels: req.labels.as_deref(),
                },
            )
            .await?;
        Ok((team, rel, due_date))
    }

    pub async fn create_issue(&self, req: &CreateIssueRequest) -> Result<LinearIssue> {
        let (team, rel, due_date) = self.resolve_create_issue(req).await?;
        match &self.backend {
            ServiceBackend::Demo { seq, .. } => {
                let num = seq.fetch_add(1, Ordering::Relaxed);
                let mut issue = self.build_demo_issue(num, &team, req, rel)?;
                issue.due_date = due_date;
                self.storage
                    .upsert_issues_batch(std::slice::from_ref(&issue))?;
                Ok(issue)
            }
            ServiceBackend::Live { client } => {
                let label_ids = rel.labels.map(|(ids, _)| ids).filter(|v| !v.is_empty());
                let input = CreateIssueInput {
                    template_id: req.template_id.clone(),
                    team_id: team.id,
                    title: req.title.trim().to_string(),
                    description: req.description.clone(),
                    priority: req.priority,
                    estimate: req.estimate,
                    state_id: rel.state.map(|s| s.id),
                    assignee_id: rel.assignee.map(|u| u.id),
                    cycle_id: rel.cycle.map(|c| c.id),
                    project_id: rel.project.map(|p| p.id),
                    parent_id: rel.parent.map(|p| p.id),
                    label_ids,
                    due_date,
                };
                let created = client.create_issue(&input).await?;
                self.storage
                    .upsert_issues_batch(std::slice::from_ref(&created))?;
                Ok(created)
            }
        }
    }

    pub(super) fn build_demo_issue(
        &self,
        num: u64,
        team: &LinearTeam,
        req: &CreateIssueRequest,
        rel: ResolvedRelations,
    ) -> Result<LinearIssue> {
        let chosen_state = match rel.state {
            Some(s) => s,
            None => self
                .storage
                .list_workflow_states(Some(&team.id))?
                .into_iter()
                .find(|s| s.state_type == WorkflowStateType::Backlog)
                .or_else(|| {
                    self.storage
                        .list_workflow_states(Some(&team.id))
                        .ok()
                        .and_then(|v| v.into_iter().next())
                })
                .ok_or_else(|| CodedError::api_error("Demo team has no workflow states", None))?,
        };
        let (label_ids, label_names) = rel.labels.unwrap_or_default();
        let now = Utc::now().to_rfc3339();
        let identifier = format!("{}-{num}", team.key);
        Ok(LinearIssue {
            id: format!("iss-demo-{num}"),
            identifier: identifier.clone(),
            title: req.title.trim().to_string(),
            description: req.description.clone(),
            priority: req.priority.unwrap_or(0),
            estimate: req.estimate,
            state_id: chosen_state.id,
            state_name: chosen_state.name,
            state_type: chosen_state.state_type,
            team_id: team.id.clone(),
            team_key: team.key.clone(),
            assignee_id: rel.assignee.as_ref().map(|u| u.id.clone()),
            assignee_name: rel.assignee.as_ref().map(|u| u.display_name.clone()),
            cycle_id: rel.cycle.as_ref().map(|c| c.id.clone()),
            cycle_name: rel.cycle.as_ref().map(LinearCycle::display_label),
            project_id: rel.project.as_ref().map(|p| p.id.clone()),
            project_name: rel.project.as_ref().map(|p| p.name.clone()),
            parent_id: rel.parent.as_ref().map(|p| p.id.clone()),
            parent_identifier: rel.parent.as_ref().map(|p| p.identifier.clone()),
            label_ids,
            label_names,
            url: Some(format!(
                "https://linear.app/bitefoundry-demo/issue/{identifier}"
            )),
            archived: false,
            created_at: now.clone(),
            updated_at: now,
            due_date: None,
            branch_name: Some(format!("demo/{}", identifier.to_ascii_lowercase())),
            sort_order: 0.0,
            sub_issue_sort_order: None,
            sla_started_at: None,
            sla_medium_risk_at: None,
            sla_high_risk_at: None,
            sla_breaches_at: None,
            sla_type: None,
            completed_at: None,
            canceled_at: None,
            creator_id: Some(crate::demo::demo_viewer_context().viewer.id),
            creator_name: Some(crate::demo::demo_viewer_context().viewer.display_name),
            project_milestone_id: None,
            project_milestone_name: None,
            snoozed_until_at: None,
            subscriber_ids: Vec::new(),
            subscriber_names: Vec::new(),
        })
    }

    pub async fn update_issue(
        &self,
        id_or_key: &str,
        req: &UpdateIssueRequest,
    ) -> Result<LinearIssue> {
        if req.is_empty() {
            return Err(CodedError::invalid_argument(
                "update requires at least one field to modify",
            )
            .into());
        }
        if let Some(p) = req.priority {
            resolve::validate_priority(p)?;
        }
        let due_date = resolve::parse_due_date(req.due_date.as_deref())?;
        self.ensure_metadata_ready().await?;
        let existing = self.get_issue(id_or_key).await?.issue;
        let team = req
            .team
            .as_deref()
            .map(|spec| resolve::resolve_team(&self.storage, spec))
            .transpose()?;
        let team_id = team
            .as_ref()
            .map_or(existing.team_id.as_str(), |t| t.id.as_str());
        let mut rel = self
            .resolve_relations(team_id, RelationSpecs::of_update(req))
            .await?;
        if let Some(team) = team.as_ref().filter(|t| t.id != existing.team_id) {
            if rel.state.is_none() {
                rel.state = issue_ops::moved_issue_state(&self.storage, &existing, team)?;
            }
        }
        let milestone = match req.milestone.as_deref() {
            Some(spec) => {
                self.resolve_issue_milestone(
                    rel.project
                        .as_ref()
                        .map(|p| p.id.as_str())
                        .or(existing.project_id.as_deref()),
                    spec,
                )
                .await?
            }
            None => None,
        };
        let expected = req.expected_updated_at.as_deref();
        let stored = Some(existing.updated_at.as_str());
        self.check_updated_at(expected, "issue", &existing.id, stored)
            .await?;

        match &self.backend {
            ServiceBackend::Demo { seq, .. } => {
                let mut updated = apply_demo_patch(existing.clone(), req, rel, due_date);
                if let Some(until) = &req.snoozed_until_at {
                    updated.snoozed_until_at = Some(until.clone());
                }
                if let Some(team) = team.filter(|t| t.id != updated.team_id) {
                    if req.cycle.is_none() {
                        updated.cycle_id = None;
                        updated.cycle_name = None;
                    }
                    crate::demo::v03::move_team(
                        &mut updated,
                        team,
                        seq.fetch_add(1, Ordering::Relaxed),
                    );
                }
                if req.milestone.is_some() {
                    updated.project_milestone_id = milestone.as_ref().map(|m| m.id.clone());
                    updated.project_milestone_name = milestone.map(|m| m.name);
                }
                self.storage
                    .upsert_issues_batch(std::slice::from_ref(&updated))?;
                self.demo_history.record_update(&existing, &updated);
                Ok(updated)
            }
            ServiceBackend::Live { client } => {
                let mut input = update_input(req, rel, due_date);
                input.team_id = team.map(|t| t.id);
                input.snoozed_until_at.clone_from(&req.snoozed_until_at);
                input.project_milestone_id = req
                    .milestone
                    .as_ref()
                    .map(|_| milestone.map(|m| m.id).unwrap_or_default());
                let mut updated = client.update_issue(&existing.id, &input).await?;
                updated.subscriber_ids = existing.subscriber_ids;
                updated.subscriber_names = existing.subscriber_names;
                self.storage
                    .upsert_issues_batch(std::slice::from_ref(&updated))?;
                Ok(updated)
            }
        }
    }

    pub async fn transition_issue(&self, id_or_key: &str, state: &str) -> Result<LinearIssue> {
        self.update_issue(
            id_or_key,
            &UpdateIssueRequest {
                state: Some(state.to_string()),
                ..Default::default()
            },
        )
        .await
    }

    pub async fn assign_issue(&self, id_or_key: &str, assignee: &str) -> Result<LinearIssue> {
        self.update_issue(
            id_or_key,
            &UpdateIssueRequest {
                assignee: Some(assignee.to_string()),
                ..Default::default()
            },
        )
        .await
    }

    pub async fn move_issue_to_cycle(&self, id_or_key: &str, cycle: &str) -> Result<LinearIssue> {
        self.update_issue(
            id_or_key,
            &UpdateIssueRequest {
                cycle: Some(cycle.to_string()),
                ..Default::default()
            },
        )
        .await
    }

    pub async fn move_issue_to_project(
        &self,
        id_or_key: &str,
        project: &str,
    ) -> Result<LinearIssue> {
        self.update_issue(
            id_or_key,
            &UpdateIssueRequest {
                project: Some(project.to_string()),
                ..Default::default()
            },
        )
        .await
    }

    pub async fn add_comment(&self, id_or_key: &str, body: &str) -> Result<LinearComment> {
        let trimmed_body = body.trim();
        if trimmed_body.is_empty() {
            return Err(CodedError::invalid_argument("comment body must not be empty").into());
        }
        let issue = self.get_issue(id_or_key).await?.issue;
        match &self.backend {
            ServiceBackend::Demo { seq, .. } => {
                let comment = issue_extras::demo_comment(seq, &issue.id, None, trimmed_body);
                self.storage
                    .upsert_comments(&issue.id, std::slice::from_ref(&comment))?;
                Ok(comment)
            }
            ServiceBackend::Live { client } => {
                let comment = client.add_comment(&issue.id, trimmed_body).await?;
                self.storage
                    .upsert_comments(&issue.id, std::slice::from_ref(&comment))?;
                Ok(comment)
            }
        }
    }

    pub async fn archive_issue(&self, id_or_key: &str) -> Result<ArchiveOutcome> {
        let issue = self.get_issue(id_or_key).await?.issue;
        match &self.backend {
            ServiceBackend::Demo { .. } => {
                let archived = self.storage.set_issue_archived(&issue.id, true)?;
                self.demo_history
                    .record(&issue.id, vec!["Archived issue".into()]);
                Ok(ArchiveOutcome {
                    id: issue.id,
                    identifier: issue.identifier,
                    archived,
                })
            }
            ServiceBackend::Live { client } => {
                client.archive_issue(&issue.id).await?;
                self.storage.set_issue_archived(&issue.id, true)?;
                Ok(ArchiveOutcome {
                    id: issue.id,
                    identifier: issue.identifier,
                    archived: true,
                })
            }
        }
    }
}

impl LinearService {
    /// Restores an archived issue; Linear restores its sub-issues along with it.
    pub async fn unarchive_issue(&self, id_or_key: &str) -> Result<ArchiveOutcome> {
        let cached = self.storage.get_issue(id_or_key)?;
        let id = cached.as_ref().map_or(id_or_key, |issue| issue.id.as_str());
        let entity = match &self.backend {
            ServiceBackend::Demo { .. } => None,
            ServiceBackend::Live { client } => client.unarchive_issue_entity(id).await?,
        };
        let issue = if let Some(entity) = entity {
            self.storage
                .upsert_issues_batch(std::slice::from_ref(&entity))?;
            entity
        } else if let Some(issue) = cached {
            self.storage.set_issue_archived(&issue.id, false)?;
            if self.is_demo() && issue.archived {
                self.demo_history
                    .record(&issue.id, vec!["Restored issue".into()]);
            }
            issue
        } else {
            self.get_issue(id).await?.issue
        };
        Ok(ArchiveOutcome {
            id: issue.id,
            identifier: issue.identifier,
            archived: false,
        })
    }
}

/// Builds Linear's update input from a request whose names were already resolved.
/// `due_date` is the parsed date, with an empty string meaning "clear it".
pub(super) fn update_input(
    req: &UpdateIssueRequest,
    rel: ResolvedRelations,
    due_date: Option<String>,
) -> UpdateIssueInput {
    UpdateIssueInput {
        sort_order: req.sort_order,
        sub_issue_sort_order: req.sub_issue_sort_order,
        title: req.title.clone(),
        description: req.description.clone(),
        priority: req.priority,
        estimate: req.estimate,
        state_id: rel.state.map(|s| s.id),
        assignee_id: rel.assignee.map(|u| u.id),
        cycle_id: rel.cycle.map(|c| c.id),
        project_id: rel.project.map(|p| p.id),
        parent_id: rel.parent.map(|p| p.id),
        label_ids: rel.labels.map(|(ids, _)| ids),
        due_date,
        clear_estimate: req.clear_estimate,
        ..Default::default()
    }
}

/// Applies an update to a demo issue the way Linear would.
pub(super) fn apply_demo_patch(
    mut updated: LinearIssue,
    req: &UpdateIssueRequest,
    rel: ResolvedRelations,
    due_date: Option<String>,
) -> LinearIssue {
    updated.sort_order = req.sort_order.unwrap_or(updated.sort_order);
    updated.sub_issue_sort_order = req.sub_issue_sort_order.or(updated.sub_issue_sort_order);
    if let Some(due) = due_date {
        updated.due_date = Some(due).filter(|d| !d.is_empty());
    }
    if let Some(ref t) = req.title {
        updated.title = t.trim().to_string();
    }
    if let Some(ref d) = req.description {
        updated.description = Some(d.clone());
    }
    if let Some(p) = req.priority {
        updated.priority = p;
    }
    if req.clear_estimate || req.estimate.is_some() {
        updated.estimate = req.estimate.filter(|_| !req.clear_estimate);
    }
    if let Some(st) = rel.state {
        updated.state_id = st.id;
        updated.state_name = st.name;
        updated.state_type = st.state_type;
    }
    if let Some(u) = rel.assignee {
        updated.assignee_id = Some(u.id);
        updated.assignee_name = Some(u.display_name);
    }
    if let Some(c) = rel.cycle {
        updated.cycle_name = Some(c.display_label());
        updated.cycle_id = Some(c.id);
    }
    if let Some(p) = rel.project {
        updated.project_id = Some(p.id);
        updated.project_name = Some(p.name);
    }
    if let Some(par) = rel.parent {
        updated.parent_id = Some(par.id);
        updated.parent_identifier = Some(par.identifier);
    }
    if let Some((ids, names)) = rel.labels {
        updated.label_ids = ids;
        updated.label_names = names;
    }
    updated.updated_at = Utc::now().to_rfc3339();
    updated
}
