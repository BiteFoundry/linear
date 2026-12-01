use std::sync::atomic::Ordering;

use anyhow::Result;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDateTime, SecondsFormat, TimeZone, Utc};

use super::{resolve, ArchiveOutcome, LinearService, ServiceBackend};
use crate::{
    demo::v03,
    models::{
        CodedError, EstimationType, LinearIssue, LinearLabel, LinearTeam, ProjectMilestone,
        WorkflowState,
    },
    storage::Storage,
};

impl LinearService {
    pub async fn toggle_issue_subscription(
        &self,
        id: &str,
        viewer: Option<&str>,
    ) -> Result<(LinearIssue, bool)> {
        let current_viewer;
        let viewer = match viewer {
            Some(id) => id,
            None => {
                current_viewer = self.whoami().await?.viewer.id;
                &current_viewer
            }
        };
        let subscribed = match &self.backend {
            ServiceBackend::Live { client } => client.issue_has_subscriber(id, viewer).await?,
            ServiceBackend::Demo { .. } => self
                .get_issue(id)
                .await?
                .issue
                .subscriber_ids
                .iter()
                .any(|id| id == viewer),
        };
        let issue = self.set_issue_subscription(id, !subscribed).await?;
        Ok((issue, !subscribed))
    }

    pub async fn subscribe_issue(&self, id: &str) -> Result<LinearIssue> {
        self.set_issue_subscription(id, true).await
    }

    pub async fn unsubscribe_issue(&self, id: &str) -> Result<LinearIssue> {
        self.set_issue_subscription(id, false).await
    }

    async fn set_issue_subscription(&self, id: &str, subscribe: bool) -> Result<LinearIssue> {
        let changed = match &self.backend {
            ServiceBackend::Live { client } => client.set_issue_subscription(id, subscribe).await?,
            ServiceBackend::Demo { .. } => {
                v03::subscribe(self.get_issue(id).await?.issue, subscribe)
            }
        };
        self.storage.upsert_issue_with_subscribers(&changed)?;
        Ok(changed)
    }

    pub async fn delete_issue(&self, id: &str) -> Result<ArchiveOutcome> {
        let issue = self.get_issue(id).await?.issue;
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_issue(&issue.id).await?;
        }
        self.storage.set_issue_archived(&issue.id, true)?;
        if self.is_demo() {
            self.demo_history
                .record(&issue.id, vec!["Moved issue to trash".into()]);
        }
        Ok(ArchiveOutcome {
            id: issue.id,
            identifier: issue.identifier,
            archived: true,
        })
    }

    pub async fn remind_issue(&self, id: &str, at: &str) -> Result<String> {
        let at = reminder_at(at, Local::now())?;
        let issue = self.get_issue(id).await?.issue;
        match &self.backend {
            ServiceBackend::Live { client } => client.remind_issue(&issue.id, &at).await?,
            ServiceBackend::Demo { seq, .. } => v03::remind(
                &self.storage,
                &issue,
                &at,
                seq.fetch_add(1, Ordering::Relaxed),
            )?,
        }
        Ok(at)
    }

    pub async fn add_issue_label(&self, id: &str, label: &str) -> Result<LinearIssue> {
        self.set_issue_label(id, label, true).await
    }

    pub async fn remove_issue_label(&self, id: &str, label: &str) -> Result<LinearIssue> {
        self.set_issue_label(id, label, false).await
    }

    async fn set_issue_label(&self, id: &str, label: &str, add: bool) -> Result<LinearIssue> {
        let issue = self.get_issue(id).await?.issue;
        self.ensure_metadata_ready().await?;
        let labels = self.storage.list_labels(Some(&issue.team_id))?;
        let label = label.trim();
        let label = labels
            .iter()
            .find(|l| l.id == label)
            .or_else(|| labels.iter().find(|l| l.name.eq_ignore_ascii_case(label)))
            .ok_or_else(|| CodedError::not_found(format!("Label not found: {label}")))?;
        let changed = match &self.backend {
            ServiceBackend::Live { client } => {
                let mut changed = client.set_issue_label(&issue.id, &label.id, add).await?;
                changed.subscriber_ids.clone_from(&issue.subscriber_ids);
                changed.subscriber_names.clone_from(&issue.subscriber_names);
                changed
            }
            ServiceBackend::Demo { .. } => v03::label(issue.clone(), label, add),
        };
        self.storage
            .upsert_issues_batch(std::slice::from_ref(&changed))?;
        if self.is_demo() {
            self.demo_history.record_update(&issue, &changed);
        }
        Ok(changed)
    }

    pub async fn create_label(
        &self,
        name: &str,
        team: Option<&str>,
        color: Option<&str>,
    ) -> Result<LinearLabel> {
        self.ensure_metadata_ready().await?;
        let team_id = team
            .map(|spec| resolve::resolve_team(&self.storage, spec))
            .transpose()?
            .map(|team| team.id);
        let label = match &self.backend {
            ServiceBackend::Live { client } => {
                client
                    .create_label(name.trim(), team_id.as_deref(), color)
                    .await?
            }
            ServiceBackend::Demo { seq, .. } => v03::new_label(
                name.trim(),
                team_id,
                color,
                seq.fetch_add(1, Ordering::Relaxed),
            ),
        };
        self.storage.upsert_label(&label)?;
        Ok(label)
    }

    pub(super) async fn resolve_issue_milestone(
        &self,
        project_id: Option<&str>,
        spec: &str,
    ) -> Result<Option<ProjectMilestone>> {
        let spec = spec.trim();
        if spec.is_empty() || spec.eq_ignore_ascii_case("none") {
            return Ok(None);
        }
        let project_id =
            project_id.ok_or_else(|| CodedError::invalid_argument("Issue has no project"))?;
        let project = match self.get_project(project_id).await? {
            detail
                if detail
                    .milestones
                    .iter()
                    .any(|m| m.id == spec || m.name.eq_ignore_ascii_case(spec)) =>
            {
                detail
            }
            _ => self.refresh_project(project_id).await?,
        };
        project
            .milestones
            .into_iter()
            .find(|m| m.id == spec || m.name.eq_ignore_ascii_case(spec))
            .map(Some)
            .ok_or_else(|| CodedError::not_found(format!("Milestone not found: {spec}")).into())
    }
}

pub(super) fn moved_issue_state(
    storage: &Storage,
    issue: &LinearIssue,
    team: &LinearTeam,
) -> Result<Option<WorkflowState>> {
    let states = storage.list_workflow_states(Some(&team.id))?;
    let index = states
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(&issue.state_name))
        .or_else(|| states.iter().position(|s| s.state_type == issue.state_type))
        .or_else(|| {
            states
                .iter()
                .position(|s| team.default_issue_state_id.as_ref() == Some(&s.id))
        });
    Ok(states.into_iter().nth(index.unwrap_or(0)))
}

/// Valid values and their display labels for a team's configured scale.
pub fn team_estimation_choices(team: &LinearTeam) -> Vec<(f64, String)> {
    let values = match team.estimation_type {
        EstimationType::NotUsed => return Vec::new(),
        EstimationType::Exponential => [1, 2, 4, 8, 16, 32, 64],
        EstimationType::Fibonacci | EstimationType::TShirt => [1, 2, 3, 5, 8, 13, 21],
        EstimationType::Linear => [1, 2, 3, 4, 5, 6, 7],
    };
    let title = ["XS", "S", "M", "L", "XL", "XXL", "XXXL"];
    let count = if team.estimation_extended { 7 } else { 5 };
    let mut choices = Vec::new();
    if team.estimation_allow_zero {
        choices.push((0.0, "0".into()));
    }
    choices.extend(
        values
            .into_iter()
            .take(count)
            .enumerate()
            .map(|(i, points)| {
                let name = if team.estimation_type == EstimationType::TShirt {
                    title[i].into()
                } else {
                    points.to_string()
                };
                (f64::from(points), name)
            }),
    );
    choices
}

fn reminder_at(spec: &str, now: DateTime<Local>) -> Result<String> {
    Ok(reminder_time(spec, now)?.to_rfc3339_opts(SecondsFormat::Millis, true))
}

pub(crate) fn reminder_time(spec: &str, now: DateTime<Local>) -> Result<DateTime<Utc>> {
    let local_time = |day: chrono::NaiveDate| {
        day.and_hms_opt(9, 0, 0)
            .and_then(|at| Local.from_local_datetime(&at).earliest())
    };
    let at = match spec.trim() {
        "1h" => Some(now + Duration::hours(1)),
        "4h" => Some(now + Duration::hours(4)),
        "tomorrow-9am" => now.date_naive().succ_opt().and_then(local_time),
        "next-monday-9am" => {
            let days = 7 - i64::from(now.weekday().num_days_from_monday());
            now.date_naive()
                .checked_add_signed(Duration::days(days))
                .and_then(local_time)
        }
        value => DateTime::parse_from_rfc3339(value)
            .ok()
            .map(|at| at.with_timezone(&Local))
            .or_else(|| {
                NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M")
                    .ok()
                    .and_then(|at| Local.from_local_datetime(&at).earliest())
            }),
    };
    let at = at.ok_or_else(|| {
        CodedError::invalid_argument("Use an ISO 8601 timestamp or YYYY-MM-DD HH:MM")
    })?;
    Ok(at.with_timezone(&Utc))
}
