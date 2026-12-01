use anyhow::Result;

use super::demo_viewer_context;
use crate::{
    models::{LinearIssue, LinearLabel, LinearNotification, LinearTeam},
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
