use std::sync::Arc;

use anyhow::Result;
use tokio::sync::mpsc::UnboundedSender;

use super::{
    effects::AsyncResult,
    effects_v03::{IssueOperationFinished, IssueOperationResult},
};
use crate::{
    models::CodedError,
    service::{LinearService, UpdateIssueRequest},
    ui::{
        action::overlays_v03::IssueOperation,
        state_favorites::{ViewAction, ViewChange},
        TuiState,
    },
};

pub(super) fn spawn_issue_history(
    service: Option<&Arc<LinearService>>,
    id: String,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(service) = service.cloned() else {
        return;
    };
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = service
            .get_issue_history(&id, 50)
            .await
            .map_err(|err| format!("{err:#}"));
        let _ = tx.send(AsyncResult::IssueHistoryLoaded(id, result));
    });
}

pub(super) fn spawn_current_branch(
    service: Option<&Arc<LinearService>>,
    quiet: bool,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(service) = service.cloned() else {
        return;
    };
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = service
            .current_branch_issue(None)
            .await
            .map(Box::new)
            .map_err(|err| format!("{err:#}"));
        let _ = tx.send(AsyncResult::CurrentBranchLoaded { quiet, result });
    });
}

pub(super) fn spawn_issue_operation(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    issue_id: String,
    operation: IssueOperation,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("issue-op:{issue_id}");
    state.tasks.start(&task_id, "Issue operation");
    let tx = tx.clone();
    let mut label_task = None;
    let mut label_revision = None;
    if matches!(operation, IssueOperation::Label { .. }) {
        label_revision = Some(1);
        if let Some((previous, task)) = state.label_tasks.remove(&issue_id) {
            label_revision = Some(previous + 1);
            label_task = Some(task);
        }
    }
    let target = issue_id.clone();
    let task = tokio::spawn(async move {
        if let Some(previous) = label_task {
            let _ = previous.await;
        }
        let creates_label = matches!(operation, IssueOperation::CreateLabel { .. });
        let result = perform(&svc, &issue_id, operation)
            .await
            .map_err(|e| format!("{e:#}"));
        let cached_issue = if label_revision.is_some() && result.is_err() {
            svc.storage().get_issue(&issue_id).ok().flatten()
        } else {
            None
        };
        let labels = creates_label
            .then(|| svc.storage().list_labels(None).ok())
            .flatten();
        let _ = tx.send(AsyncResult::IssueOperation(Box::new(
            IssueOperationFinished {
                task_id,
                issue_id,
                labels,
                label_revision,
                cached_issue,
                result,
            },
        )));
    });
    if let Some(revision) = label_revision {
        state.label_tasks.insert(target, (revision, task));
    }
}

async fn perform(
    svc: &LinearService,
    id: &str,
    operation: IssueOperation,
) -> Result<IssueOperationResult> {
    use crate::service::triage::TriageAction;
    use IssueOperation::*;
    let (issue, message) = match operation {
        Triage(action) => {
            let message = match &action {
                TriageAction::Accept => "Accepted",
                TriageAction::Decline => "Declined",
                TriageAction::Duplicate(_) => "Marked duplicate",
                TriageAction::Snooze(_) => "Snoozed",
            };
            (svc.apply_triage(id, action).await?, message)
        }
        ToggleSubscription(viewer) => {
            let (issue, subscribed) = svc.toggle_issue_subscription(id, viewer.as_deref()).await?;
            let message = if subscribed {
                "Subscribed to"
            } else {
                "Unsubscribed from"
            };
            (issue, message)
        }
        Delete => return Ok(IssueOperationResult::Deleted(svc.delete_issue(id).await?)),
        Restore => {
            let outcome = svc.unarchive_issue(id).await?;
            anyhow::ensure!(
                !outcome.archived,
                CodedError::api_error("Could not restore issue", None)
            );
            (svc.get_issue(&outcome.id).await?.issue, "Restored")
        }
        Remind(at) => {
            return Ok(IssueOperationResult::Reminder(
                svc.remind_issue(id, &at).await?,
            ))
        }
        Label { label, add: true } => (svc.add_issue_label(id, &label).await?, "Added label to"),
        Label { label, add: false } => (
            svc.remove_issue_label(id, &label).await?,
            "Removed label from",
        ),
        CreateLabel { name, team_id } => {
            let label = svc.create_label(&name, Some(&team_id), None).await?;
            (
                svc.add_issue_label(id, &label.id).await?,
                "Created and added label to",
            )
        }
        LoadMilestones(project) => {
            let project = svc.refresh_project(&project).await?;
            return Ok(IssueOperationResult::Milestones(Box::new(project)));
        }
        SetMilestone(spec) => {
            let patch = UpdateIssueRequest {
                milestone: Some(spec),
                ..Default::default()
            };
            (svc.update_issue(id, &patch).await?, "Updated milestone on")
        }
        MoveTeam(team) => {
            let patch = UpdateIssueRequest {
                team: Some(team),
                ..Default::default()
            };
            (svc.update_issue(id, &patch).await?, "Moved issue to")
        }
    };
    Ok(IssueOperationResult::Updated(Box::new(issue), message))
}

pub(super) fn spawn_view_action(
    service: Option<&Arc<LinearService>>,
    action: ViewAction,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(service) = service.cloned() else {
        return;
    };
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = perform_view_action(&service, action)
            .await
            .map(Box::new)
            .map_err(|err| err.to_string());
        let _ = tx.send(AsyncResult::ViewChanged(result));
    });
}

async fn perform_view_action(svc: &LinearService, action: ViewAction) -> Result<ViewChange> {
    Ok(match action {
        ViewAction::Favorite(kind, target) => {
            ViewChange::AddedFavorite(svc.add_favorite(kind, &target).await?)
        }
        ViewAction::Unfavorite(id) => {
            svc.remove_favorite(&id).await?;
            ViewChange::RemovedFavorite(id)
        }
        ViewAction::OpenIssue(id) => {
            ViewChange::OpenIssue(Box::new(svc.get_issue(&id).await?.issue))
        }
        ViewAction::Save(name, team, filter) => ViewChange::Saved(
            svc.create_custom_view(&name, team.as_deref(), filter, false)
                .await?,
        ),
        ViewAction::Overwrite(id, filter) => {
            ViewChange::Saved(svc.update_custom_view(&id, None, Some(filter)).await?)
        }
        ViewAction::Delete(id) => {
            svc.delete_custom_view(&id).await?;
            ViewChange::Deleted(id)
        }
    })
}

pub(super) async fn perform_project_request(
    svc: &LinearService,
    project: &str,
    request: crate::ui::state_catalog::ProjectRequest,
) -> Result<crate::models::ProjectDetail> {
    use crate::{models::ProjectDetail, ui::state_catalog::ProjectRequest::*};
    match request {
        Refresh | Pick(_) => return svc.refresh_project(project).await,
        Create(req) => {
            let created = svc.create_project(&req).await?;
            return svc.get_project(&created.id).await;
        }
        Update(req) => {
            svc.update_project(project, &req).await?;
        }
        Delete => {
            return Ok(ProjectDetail {
                project: svc.delete_project(project).await?,
                milestones: Vec::new(),
                updates: Vec::new(),
                overview: Default::default(),
            })
        }
        Restore => {
            let restored = svc.unarchive_project(project).await?;
            return svc.get_project(&restored.id).await;
        }
        Milestone {
            id: Some(id),
            input,
        } => {
            svc.update_milestone(&id, input).await?;
        }
        Milestone { id: None, input } => {
            svc.create_milestone(project, input).await?;
        }
        DeleteMilestone(id) => svc.delete_milestone(&id).await?,
        EditUpdate { id, body, health } => {
            svc.edit_project_update(&id, &body, health).await?;
        }
        ArchiveUpdate(id) => svc.archive_project_update(&id).await?,
        Label { id, add } => svc.set_project_label(project, &id, add).await?,
        CreateLabel(name, color) => {
            svc.create_project_label(&name, color.as_deref()).await?;
        }
        SaveLink(link) => {
            let id = (!link.id.is_empty()).then_some(link.id.as_str());
            let (label, url) = (Some(link.label.as_str()), Some(link.url.as_str()));
            svc.save_project_link(project, id, label, url).await?;
        }
        DeleteLink(id) => {
            svc.delete_project_link(project, &id).await?;
        }
        PostUpdate { body, health } => {
            svc.post_project_update(project, &body, health).await?;
        }
    }
    svc.after_write(svc.get_project(project).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::effects::apply_async_result;

    #[tokio::test]
    async fn rapid_label_writes_for_one_issue_keep_input_order() {
        let mut state = TuiState::new_demo("linear-dark", false, false);
        let mut service = Some(Arc::new(LinearService::demo().unwrap()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for add in [false, true, false] {
            spawn_issue_operation(
                &mut state,
                service.as_ref(),
                "iss-eng-1".into(),
                IssueOperation::Label {
                    label: "lbl-security".into(),
                    add,
                },
                &tx,
            );
        }
        for _ in 0..3 {
            apply_async_result(&mut state, &mut service, rx.recv().await.unwrap());
        }
        let issue = state.issues.iter().find(|i| i.id == "iss-eng-1").unwrap();
        assert_eq!(issue.label_ids, ["lbl-bug"]);
        assert!(state.label_tasks.is_empty());
    }

    #[tokio::test]
    async fn demo_issue_operations_update_tui_state_from_the_service() {
        let mut state = TuiState::new_demo("linear-dark", false, false);
        let mut service = Some(Arc::new(LinearService::demo().unwrap()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let issue_id = "iss-eng-1";

        for operation in [
            IssueOperation::ToggleSubscription(None),
            IssueOperation::CreateLabel {
                name: "Follow up".into(),
                team_id: "team-eng".into(),
            },
            IssueOperation::SetMilestone("ms-sqlite-1".into()),
        ] {
            spawn_issue_operation(
                &mut state,
                service.as_ref(),
                issue_id.into(),
                operation,
                &tx,
            );
            apply_async_result(&mut state, &mut service, rx.recv().await.unwrap());
        }
        let issue = state.issues.iter().find(|i| i.id == issue_id).unwrap();
        assert_eq!(issue.subscriber_names, ["Alex Kim"]);
        assert!(issue.label_names.iter().any(|name| name == "Follow up"));
        assert_eq!(issue.project_milestone_name.as_deref(), Some("Delta sync"));

        spawn_issue_operation(
            &mut state,
            service.as_ref(),
            issue_id.into(),
            IssueOperation::Delete,
            &tx,
        );
        apply_async_result(&mut state, &mut service, rx.recv().await.unwrap());
        assert!(state.visible_issues().iter().all(|i| i.id != issue_id));

        spawn_issue_operation(
            &mut state,
            service.as_ref(),
            "ENG-1".into(),
            IssueOperation::Restore,
            &tx,
        );
        apply_async_result(&mut state, &mut service, rx.recv().await.unwrap());
        assert!(state.visible_issues().iter().any(|i| i.id == issue_id));

        spawn_issue_operation(
            &mut state,
            service.as_ref(),
            issue_id.into(),
            IssueOperation::MoveTeam("team-des".into()),
            &tx,
        );
        apply_async_result(&mut state, &mut service, rx.recv().await.unwrap());
        let moved = state.issues.iter().find(|i| i.id == issue_id).unwrap();
        assert_eq!(moved.team_key, "DES");
        assert!(moved.identifier.starts_with("DES-"));
    }
}
