use anyhow::Result;
use chrono::{DateTime, SecondsFormat, Utc};

use super::{resolve, LinearService, UpdateIssueRequest};
use crate::models::{CodedError, IssueRelationKind, LinearIssue, WorkflowStateType};

#[derive(Debug, Clone)]
pub enum TriageAction {
    Accept,
    Decline,
    Duplicate(String),
    Snooze(DateTime<Utc>),
}

impl LinearService {
    pub async fn triage_accept(&self, id: &str) -> Result<LinearIssue> {
        self.triage_transition(id, true, None).await
    }

    pub async fn triage_decline(&self, id: &str) -> Result<LinearIssue> {
        self.triage_transition(id, false, None).await
    }

    pub async fn triage_duplicate(&self, id: &str, canonical_id: &str) -> Result<LinearIssue> {
        self.triage_transition(id, false, Some(canonical_id)).await
    }

    pub async fn triage_snooze(&self, id: &str, until: DateTime<Utc>) -> Result<LinearIssue> {
        self.update_issue(
            id,
            &UpdateIssueRequest {
                snoozed_until_at: Some(until.to_rfc3339_opts(SecondsFormat::Millis, true)),
                ..Default::default()
            },
        )
        .await
    }

    pub async fn apply_triage(&self, id: &str, action: TriageAction) -> Result<LinearIssue> {
        match action {
            TriageAction::Accept => self.triage_accept(id).await,
            TriageAction::Decline => self.triage_decline(id).await,
            TriageAction::Duplicate(other) => self.triage_duplicate(id, &other).await,
            TriageAction::Snooze(until) => self.triage_snooze(id, until).await,
        }
    }

    async fn triage_transition(
        &self,
        id: &str,
        accept: bool,
        duplicate: Option<&str>,
    ) -> Result<LinearIssue> {
        self.ensure_metadata_ready().await?;
        let detail = self.get_issue(id).await?;
        let issue = detail.issue;
        let states = self.storage.list_workflow_states(Some(&issue.team_id))?;
        let target = if accept {
            let team = resolve::resolve_team(&self.storage, &issue.team_id)?;
            states
                .iter()
                .find(|s| team.default_issue_state_id.as_ref() == Some(&s.id))
                .or_else(|| {
                    states.iter().find(|s| {
                        matches!(
                            s.state_type,
                            WorkflowStateType::Unstarted | WorkflowStateType::Backlog
                        )
                    })
                })
        } else {
            states
                .iter()
                .find(|s| s.state_type == WorkflowStateType::Canceled)
        };
        let target = target.ok_or_else(|| {
            CodedError::not_found(format!(
                "No {} workflow state for {}",
                if accept { "default" } else { "canceled" },
                issue.team_key
            ))
        })?;
        if let Some(other) = duplicate {
            let already_linked = detail.relations.iter().any(|relation| {
                relation.kind == IssueRelationKind::DuplicateOf
                    && (relation.other_issue_id == other.trim()
                        || relation.other_identifier.eq_ignore_ascii_case(other.trim()))
            });
            if !already_linked {
                self.link_issues(&issue.id, IssueRelationKind::DuplicateOf, other)
                    .await?;
            }
        }
        self.transition_issue(&issue.id, &target.id).await
    }
}
