//! Mutating issue and comment operations on [`LinearService`].

use std::sync::atomic::Ordering;

use anyhow::Result;
use chrono::Utc;

use super::{
    resolve, ArchiveOutcome, CreateIssueRequest, LinearService, ServiceBackend, UpdateIssueRequest,
};
use crate::{
    demo,
    models::{
        CodedError, CreateIssueInput, LinearComment, LinearCycle, LinearIssue, LinearProject,
        LinearTeam, LinearUser, UpdateIssueInput, WorkflowState, WorkflowStateType,
    },
};

struct RelationSpecs<'a> {
    state: Option<&'a str>,
    assignee: Option<&'a str>,
    cycle: Option<&'a str>,
    project: Option<&'a str>,
    parent: Option<&'a str>,
    labels: Option<&'a [String]>,
}

struct ResolvedRelations {
    state: Option<WorkflowState>,
    assignee: Option<LinearUser>,
    cycle: Option<LinearCycle>,
    project: Option<LinearProject>,
    parent: Option<LinearIssue>,
    labels: Option<(Vec<String>, Vec<String>)>,
}

impl LinearService {
    async fn resolve_relations(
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

    pub async fn create_issue(&self, req: &CreateIssueRequest) -> Result<LinearIssue> {
        let title = req.title.trim();
        if title.is_empty() {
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

        match &self.backend {
            ServiceBackend::Demo { seq } => {
                let num = seq.fetch_add(1, Ordering::Relaxed);
                let mut issue = self.build_demo_issue(num, &team, title, req, rel)?;
                issue.due_date = due_date;
                self.storage
                    .upsert_issues_batch(std::slice::from_ref(&issue))?;
                Ok(issue)
            }
            ServiceBackend::Live { client } => {
                let label_ids = rel.labels.map(|(ids, _)| ids).filter(|v| !v.is_empty());
                let input = CreateIssueInput {
                    team_id: team.id,
                    title: title.to_string(),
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

    fn build_demo_issue(
        &self,
        num: u64,
        team: &LinearTeam,
        title: &str,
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
            title: title.to_string(),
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
        let rel = self
            .resolve_relations(
                &existing.team_id,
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

        match &self.backend {
            ServiceBackend::Demo { .. } => {
                let mut updated = apply_demo_patch(existing, req, rel);
                if let Some(due) = due_date {
                    updated.due_date = Some(due).filter(|d| !d.is_empty());
                }
                self.storage
                    .upsert_issues_batch(std::slice::from_ref(&updated))?;
                Ok(updated)
            }
            ServiceBackend::Live { client } => {
                let input = UpdateIssueInput {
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
                };
                let updated = client.update_issue(&existing.id, &input).await?;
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
            ServiceBackend::Demo { seq } => {
                let viewer = demo::demo_viewer_context().viewer;
                let now = Utc::now().to_rfc3339();
                let id = format!("cmt-demo-{}", seq.fetch_add(1, Ordering::Relaxed));
                let comment = LinearComment {
                    id,
                    issue_id: issue.id.clone(),
                    body: trimmed_body.to_string(),
                    user_id: Some(viewer.id),
                    user_name: Some(viewer.display_name),
                    created_at: now.clone(),
                    updated_at: now,
                };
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
                Ok(ArchiveOutcome {
                    id: issue.id,
                    identifier: issue.identifier,
                    archived,
                })
            }
            ServiceBackend::Live { client } => {
                let archived = client.archive_issue(&issue.id).await?;
                if archived {
                    let _ = self.storage.set_issue_archived(&issue.id, true);
                }
                Ok(ArchiveOutcome {
                    id: issue.id,
                    identifier: issue.identifier,
                    archived,
                })
            }
        }
    }
}

impl LinearService {
    /// Restores an archived issue; Linear restores its sub-issues along with it.
    pub async fn unarchive_issue(&self, id_or_key: &str) -> Result<ArchiveOutcome> {
        let issue = self.get_issue(id_or_key).await?.issue;
        let restored = match &self.backend {
            ServiceBackend::Demo { .. } => true,
            ServiceBackend::Live { client } => client.unarchive_issue(&issue.id).await?,
        };
        if restored {
            self.storage.set_issue_archived(&issue.id, false)?;
        }
        Ok(ArchiveOutcome {
            id: issue.id,
            identifier: issue.identifier,
            archived: !restored,
        })
    }
}

fn apply_demo_patch(
    mut updated: LinearIssue,
    req: &UpdateIssueRequest,
    rel: ResolvedRelations,
) -> LinearIssue {
    if let Some(ref t) = req.title {
        updated.title = t.trim().to_string();
    }
    if let Some(ref d) = req.description {
        updated.description = Some(d.clone());
    }
    if let Some(p) = req.priority {
        updated.priority = p;
    }
    if let Some(est) = req.estimate {
        updated.estimate = Some(est);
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
