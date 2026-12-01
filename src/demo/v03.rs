use std::{collections::HashMap, path::Path, sync::Mutex};

use anyhow::{Context, Result};
use chrono::Utc;
use serde_json::json;

use super::demo_viewer_context;
use crate::{
    models::{
        issue_stage3::describe_change, priority_label, IssueAttachment, IssueHistoryEntry,
        IssueTemplate, LinearComment, LinearIssue, LinearLabel, LinearNotification, LinearTeam,
    },
    storage::Storage,
};

pub(crate) fn subscribe(mut issue: LinearIssue, subscribe: bool) -> LinearIssue {
    let viewer = demo_viewer_context().viewer;
    match (
        subscribe,
        issue.subscriber_ids.iter().position(|id| id == &viewer.id),
    ) {
        (true, None) => {
            issue.subscriber_ids.push(viewer.id);
            issue.subscriber_names.push(viewer.display_name);
        }
        (false, Some(index)) => {
            issue.subscriber_ids.remove(index);
            issue.subscriber_names.remove(index);
        }
        _ => {}
    }
    issue
}

pub(crate) fn label(mut issue: LinearIssue, label: &LinearLabel, add: bool) -> LinearIssue {
    issue.set_label(label, add);
    issue
}

pub(crate) fn new_label(
    name: &str,
    team_id: Option<String>,
    color: Option<&str>,
    seq: u64,
) -> LinearLabel {
    LinearLabel {
        id: format!("lbl-demo-{seq}"),
        name: name.into(),
        color: color.unwrap_or("#969696").into(),
        team_id,
    }
}

pub(crate) fn remind(storage: &Storage, issue: &LinearIssue, at: &str, seq: u64) -> Result<()> {
    storage.insert_notification(&LinearNotification {
        id: format!("ntf-demo-{seq}"),
        notification_type: "issueReminder".into(),
        snoozed_until_at: Some(at.into()),
        created_at: at.into(),
        updated_at: at.into(),
        issue_id: Some(issue.id.clone()),
        issue_identifier: Some(issue.identifier.clone()),
        issue_title: Some(issue.title.clone()),
        ..Default::default()
    })
}

pub(crate) fn project_labels() -> Vec<crate::models::ProjectLabel> {
    [
        ("pl-platform", "Platform", "#5E6AD2"),
        ("pl-launch", "Launch", "#26B5CE"),
    ]
    .into_iter()
    .map(|(id, name, color)| crate::models::ProjectLabel {
        id: id.into(),
        name: name.into(),
        color: color.into(),
        is_group: false,
    })
    .collect()
}

pub(crate) fn project_overview(id: &str) -> crate::models::ProjectOverview {
    use crate::models::{ProjectLink, ProjectMember, ProjectOverview};

    if id != "proj-sqlite" {
        return ProjectOverview::default();
    }
    let user = demo_viewer_context().viewer;
    ProjectOverview {
        content: Some(
            "## Overview\nKeep the workspace usable offline with a local SQLite cache.".into(),
        ),
        members: vec![ProjectMember {
            id: user.id,
            name: user.name,
            display_name: user.display_name,
        }],
        external_links: vec![ProjectLink {
            id: "pl-link-spec".into(),
            label: "Sync design".into(),
            url: "https://github.com/BiteFoundry/linear".into(),
        }],
        label_ids: vec!["pl-platform".into()],
        label_names: vec!["Platform".into()],
        scope_history: vec![4.0, 6.0, 6.0, 8.0],
        completed_scope_history: vec![0.0, 2.0, 4.0, 6.0],
    }
}

pub(crate) fn templates() -> Vec<IssueTemplate> {
    vec![IssueTemplate {
        id: "tpl-bug".into(),
        name: "Bug report".into(),
        description: Some("Capture reproduction steps and expected behavior".into()),
        team_id: Some("team-eng".into()),
        sort_order: 0.0,
        template_data: json!({
            "title": "Report a bug",
            "description": "## Steps to reproduce\n\n## Expected behavior",
            "priority": 2,
            "labelIds": ["lbl-bug"]
        }),
    }]
}

pub(crate) fn set_comment_resolved(mut comment: LinearComment, resolved: bool) -> LinearComment {
    comment.updated_at = Utc::now().to_rfc3339();
    comment.resolved_at = resolved.then(|| comment.updated_at.clone());
    comment.resolving_user_name = resolved.then(|| demo_viewer_context().viewer.display_name);
    comment
}

pub(crate) fn local_attachment(
    issue: &str,
    id: String,
    title: &str,
    path: &Path,
) -> Result<IssueAttachment> {
    let url = reqwest::Url::from_file_path(path)
        .ok()
        .context("Could not open the local file URL")?;
    Ok(IssueAttachment {
        metadata_json: None,
        id,
        issue_id: issue.into(),
        title: title.into(),
        subtitle: None,
        url: url.into(),
        source_type: None,
        created_at: Utc::now().to_rfc3339(),
    })
}

#[derive(Default)]
pub(crate) struct DemoHistory(Mutex<HashMap<String, Vec<IssueHistoryEntry>>>);

impl DemoHistory {
    pub(crate) fn list(&self, issue: &LinearIssue, limit: u32) -> Vec<IssueHistoryEntry> {
        let activity = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        activity
            .get(&issue.id)
            .into_iter()
            .flatten()
            .rev()
            .cloned()
            .chain(std::iter::once(IssueHistoryEntry {
                id: format!("{}-created", issue.id),
                created_at: issue.created_at.clone(),
                actor: issue
                    .creator_name
                    .clone()
                    .unwrap_or_else(|| demo_viewer_context().viewer.display_name),
                changes: vec!["Created issue".into()],
            }))
            .take(limit as usize)
            .collect()
    }

    pub(crate) fn record(&self, id: &str, changes: Vec<String>) {
        if changes.is_empty() {
            return;
        }
        let mut activity = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entries = activity.entry(id.to_owned()).or_default();
        entries.push(IssueHistoryEntry {
            id: format!("{id}-{}", entries.len()),
            created_at: Utc::now().to_rfc3339(),
            actor: demo_viewer_context().viewer.display_name,
            changes,
        });
    }

    pub(crate) fn record_update(&self, old: &LinearIssue, new: &LinearIssue) {
        let mut changes = Vec::new();
        for (field, from, to) in [
            ("title", Some(old.title.as_str()), Some(new.title.as_str())),
            (
                "status",
                Some(old.state_name.as_str()),
                Some(new.state_name.as_str()),
            ),
            (
                "assignee",
                old.assignee_name.as_deref(),
                new.assignee_name.as_deref(),
            ),
            (
                "priority",
                Some(priority_label(old.priority)),
                Some(priority_label(new.priority)),
            ),
            (
                "cycle",
                old.cycle_name.as_deref(),
                new.cycle_name.as_deref(),
            ),
            (
                "project",
                old.project_name.as_deref(),
                new.project_name.as_deref(),
            ),
        ] {
            describe_change(&mut changes, field, from, to);
        }
        for (verb, previous, current) in [
            ("Added", &old.label_names, &new.label_names),
            ("Removed", &new.label_names, &old.label_names),
        ] {
            changes.extend(
                current
                    .iter()
                    .filter(|name| !previous.contains(name))
                    .map(|name| format!("{verb} label {name}")),
            );
        }
        self.record(&new.id, changes);
    }
}

pub(crate) fn move_team(issue: &mut LinearIssue, team: LinearTeam, number: u64) {
    issue.team_id = team.id;
    issue.team_key = team.key;
    issue.identifier = format!("{}-{number}", issue.team_key);
    issue.url = Some(format!(
        "https://linear.app/bitefoundry-demo/issue/{}",
        issue.identifier
    ));
    issue.branch_name = Some(format!("demo/{}", issue.identifier.to_ascii_lowercase()));
}

pub(super) const CANCELED_STATE: (&str, &str, crate::models::WorkflowStateType, &str, f64) = (
    "canceled",
    "Canceled",
    crate::models::WorkflowStateType::Canceled,
    "#E5484D",
    6.0,
);

pub(super) fn seed_membership(index: usize, issue: &mut crate::models::LinearIssue) {
    if index % 3 == 1 {
        issue.creator_id = Some("usr-jordan".into());
        issue.creator_name = Some("Jordan Lee".into());
    }
    if index % 3 == 2 {
        issue.subscriber_ids.push("usr-alex".into());
        issue.subscriber_names.push("Alex Kim".into());
    }
}

pub(super) fn favorites() -> Vec<crate::models::Favorite> {
    use crate::models::{Favorite, FavoriteKind};
    [
        (FavoriteKind::View, "view-bugs", "Bugs"),
        (FavoriteKind::Project, "proj-kanban", "Kanban Polish"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (kind, id, label))| Favorite::demo(kind, id.into(), label.into(), i as f64))
    .collect()
}
