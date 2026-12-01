use std::sync::Arc;

use tokio::{sync::mpsc::UnboundedSender, task::AbortHandle};

use super::effects::AsyncResult;
use crate::{
    config::AppConfig,
    models::{LinearIssue, LinearLabel, ProjectDetail},
    service::{ArchiveOutcome, LinearService},
    sync::{
        now_rfc3339,
        realtime::{self, RealtimeUpdate},
    },
    ui::{
        state::{OverlayState, PickerKind},
        TuiState,
    },
};

pub(super) fn start_realtime(
    service: Option<&Arc<LinearService>>,
    cfg: &AppConfig,
    tx: &UnboundedSender<AsyncResult>,
) -> Option<AbortHandle> {
    let service = service?;
    let client = service.realtime_client()?.clone();
    let storage = service.storage().clone();
    let cfg = cfg.clone();
    let tx = tx.clone();
    let task = tokio::spawn(async move {
        tokio::select! {
            () = tx.closed() => {}
            result = realtime::run(&client, &cfg, &storage, |update| {
                let _ = tx.send(AsyncResult::Realtime(update));
            }) => {
                if let Err(err) = result {
                    tracing::warn!(error = %err, "Linear subscriptions stopped");
                }
            }
        }
    });
    Some(task.abort_handle())
}

pub(super) fn apply_realtime(
    state: &mut TuiState,
    service: &LinearService,
    update: RealtimeUpdate,
) {
    let storage = service.storage();
    match update {
        RealtimeUpdate::IssueUpserted(issue_id) | RealtimeUpdate::CommentChanged(issue_id) => {
            if let Ok(Some(detail)) = storage.get_issue_detail(&issue_id) {
                let selection = state
                    .issue_list_active()
                    .then(|| state.selected_issue())
                    .flatten();
                state.apply_issue_detail(detail);
                if let Some(selected) = selection {
                    state.select_visible_issue(&selected.id);
                }
            }
        }
        RealtimeUpdate::InboxChanged => {
            if let Ok(notifications) = storage.list_notifications(&now_rfc3339(), false) {
                state.set_notifications(notifications);
            }
        }
        RealtimeUpdate::ProjectUpserted(project) => state.upsert_project_in_memory(project),
        RealtimeUpdate::DocumentUpserted(document) => state.apply_document(*document),
        RealtimeUpdate::DocumentRemoved(id) => {
            state.documents.retain(|doc| doc.id != id);
            state.detail_cache.clear();
            state.clamp_selections();
        }
        RealtimeUpdate::CycleUpserted(cycle) => {
            match state.cycles.iter_mut().find(|c| c.id == cycle.id) {
                Some(slot) => *slot = cycle,
                None => state.cycles.push(cycle),
            }
            state.detail_cache.clear();
            state.clamp_selections();
        }
        RealtimeUpdate::WorkspaceReloaded => state.load_from_storage(service, state.viewer.clone()),
    }
}

pub struct IssueOperationFinished {
    pub(super) task_id: String,
    pub(super) issue_id: String,
    pub(super) labels: Option<Vec<LinearLabel>>,
    pub(super) label_revision: Option<u64>,
    pub(super) cached_issue: Option<LinearIssue>,
    pub(super) result: Result<IssueOperationResult, String>,
}

pub(super) enum IssueOperationResult {
    Updated(Box<LinearIssue>, &'static str),
    Deleted(ArchiveOutcome),
    Reminder(String),
    Milestones(Box<ProjectDetail>),
}

pub(super) fn apply_issue_operation(state: &mut TuiState, finished: IssueOperationFinished) {
    if let Some(revision) = finished.label_revision {
        apply_label_result(state, finished, revision);
        return;
    }
    if let Some(labels) = finished.labels {
        state.labels = labels;
    }
    let result = match finished.result {
        Ok(result) => {
            state.tasks.finish(&finished.task_id);
            result
        }
        Err(err) => {
            state.tasks.fail(&finished.task_id, err.clone());
            state.toast_error(err);
            return;
        }
    };
    match result {
        IssueOperationResult::Updated(issue, message) => {
            state.toast_info(format!("{message} {}", issue.identifier));
            state.upsert_issue_in_memory(*issue);
        }
        IssueOperationResult::Deleted(issue) => {
            if let Some(row) = state.issues.iter_mut().find(|row| row.id == issue.id) {
                row.archived = true;
            }
            state.marked.remove(&issue.id);
            state.detail_cache.clear();
            state.clamp_selections();
            state.toast_info(format!("Deleted {}", issue.identifier));
        }
        IssueOperationResult::Reminder(at) => state.toast_info(format!("Reminder set for {at}")),
        IssueOperationResult::Milestones(project) => {
            let milestones = project.milestones.clone();
            state.apply_project_detail(*project);
            if matches!(&state.overlay, OverlayState::ListPicker { kind: PickerKind::Milestone, issue_id, .. } if *issue_id == finished.issue_id)
            {
                if let Some(issue) = state
                    .issues
                    .iter()
                    .find(|i| i.id == finished.issue_id)
                    .cloned()
                {
                    state.set_milestone_picker(&issue, milestones);
                }
            }
        }
    }
}

fn apply_label_result(state: &mut TuiState, finished: IssueOperationFinished, revision: u64) {
    let latest = state
        .label_tasks
        .get(&finished.issue_id)
        .is_some_and(|(current, _)| *current == revision);
    let issue = match finished.result {
        Ok(IssueOperationResult::Updated(issue, _)) => {
            if latest {
                state.tasks.finish(&finished.task_id);
            }
            Some(*issue)
        }
        Err(err) => {
            if latest {
                state.tasks.fail(&finished.task_id, err.clone());
            }
            state.toast_error(err);
            finished.cached_issue
        }
        _ => unreachable!("label operation result"),
    };
    if latest {
        state.label_tasks.remove(&finished.issue_id);
        if let Some(issue) = issue {
            if let Some(row) = state.issues.iter_mut().find(|row| row.id == issue.id) {
                row.label_ids.clone_from(&issue.label_ids);
                row.label_names.clone_from(&issue.label_names);
            }
            if let OverlayState::LabelPicker(picker) = &mut state.overlay {
                picker.sync_checks(&issue);
            }
            state.detail_cache.clear();
            state.clamp_selections();
        }
    }
}

pub(super) fn dispatch_catalog_effect(
    state: &mut TuiState,
    term: &mut super::effects::TerminalHandles<'_>,
    service: Option<&Arc<LinearService>>,
    effect: crate::ui::state::UiEffect,
    tx: &UnboundedSender<AsyncResult>,
) {
    use super::{
        effects::edit_in_editor,
        spawn::{spawn_document_request, spawn_project_request},
    };
    use crate::ui::{state::UiEffect, state_knowledge::DocumentRequest};
    match effect {
        UiEffect::Project {
            project_id,
            request,
        } => {
            spawn_project_request(state, service, project_id, request, tx);
        }
        UiEffect::Document {
            document_id,
            request,
        } => {
            spawn_document_request(state, service, document_id, request, tx);
        }
        UiEffect::CreateDocumentInEditor(mut request) => {
            if let Some(content) = edit_in_editor(state, term, "") {
                request.content = Some(content);
                spawn_document_request(
                    state,
                    service,
                    String::new(),
                    DocumentRequest::Create(request),
                    tx,
                );
            }
        }
        UiEffect::EditDocument {
            document_id,
            content,
        } => {
            if let Some(updated) = edit_in_editor(state, term, &content) {
                spawn_document_request(
                    state,
                    service,
                    document_id,
                    DocumentRequest::SetContent(updated),
                    tx,
                );
            }
        }
        _ => unreachable!("catalog effect"),
    }
}
