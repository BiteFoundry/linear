use std::sync::Arc;

use tokio::{sync::mpsc::UnboundedSender, task::AbortHandle};

use crate::{
    config::AppConfig,
    service::LinearService,
    sync::{
        now_rfc3339,
        realtime::{self, RealtimeUpdate},
    },
    ui::TuiState,
};

use super::effects::AsyncResult;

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
        RealtimeUpdate::ProjectUpserted(project) => {
            match state.projects.iter_mut().find(|p| p.id == project.id) {
                Some(slot) => *slot = project,
                None => state.projects.push(project),
            }
            state.rebuild_nav_items();
            state.detail_cache.clear();
        }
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
