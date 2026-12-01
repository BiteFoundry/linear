//! Background tasks behind TUI effects: workspace sync and issue writes. Each reports back
//! through an [`AsyncResult`].

use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;

use super::effects::{AsyncResult, SyncSnapshot};
use crate::{
    models::{LinearIssue, WorkspaceMetadata},
    service::{LinearService, UpdateIssueRequest},
    ui::TuiState,
};

pub(super) fn spawn_sync(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        state.syncing = false;
        return;
    };
    let task_id = "sync-workspace".to_string();
    state.tasks.start(&task_id, "Sync workspace");
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = async {
            let _ = svc.sync_now().await?;
            let viewer = svc.whoami().await.ok();
            let storage = svc.storage();
            let meta = WorkspaceMetadata {
                teams: storage.list_teams()?,
                workflow_states: storage.list_workflow_states(None)?,
                cycles: storage.list_cycles(None)?,
                projects: storage.list_projects()?,
                labels: storage.list_labels(None)?,
                users: storage.list_users()?,
            };
            let issues = storage.list_issues_filtered(&crate::models::IssueFilter {
                limit: 500,
                ..Default::default()
            })?;
            let mut comments = std::collections::HashMap::new();
            for iss in &issues {
                if let Some(det) = storage.get_issue_detail(&iss.id)? {
                    if !det.comments.is_empty() {
                        comments.insert(iss.id.clone(), det.comments);
                    }
                }
            }
            Ok::<_, anyhow::Error>(Box::new(SyncSnapshot {
                viewer,
                meta,
                issues,
                comments,
                rate_limit: svc.rate_limit_status(),
            }))
        }
        .await
        .map_err(|e| format!("{e:#}"));
        let _ = tx.send(AsyncResult::SyncCompleted {
            task_id,
            result: res,
        });
    });
}

pub(super) fn spawn_create_issue(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    req: crate::service::CreateIssueRequest,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("create:{}", req.title);
    state.tasks.start(&task_id, format!("Create {}", req.title));
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = svc.create_issue(&req).await.map_err(|e| format!("{e:#}"));
        let _ = tx.send(AsyncResult::IssueCreated {
            task_id,
            result: res,
        });
    });
}

pub(super) fn spawn_update_issue(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    issue_id: String,
    identifier: String,
    prev_snapshot: Box<LinearIssue>,
    patch: UpdateIssueRequest,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("update:{issue_id}");
    state.tasks.start(&task_id, format!("Update {identifier}"));
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = svc
            .update_issue(&issue_id, &patch)
            .await
            .map_err(|e| format!("{e:#}"));
        let _ = tx.send(AsyncResult::IssueUpdated {
            task_id,
            prev_snapshot,
            result: res,
        });
    });
}

pub(super) fn spawn_add_comment(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    issue_id: String,
    identifier: String,
    body: String,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("comment:{issue_id}");
    state.tasks.start(&task_id, format!("Comment {identifier}"));
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = svc
            .add_comment(&issue_id, &body)
            .await
            .map_err(|e| format!("{e:#}"));
        let _ = tx.send(AsyncResult::CommentAdded {
            task_id,
            issue_id,
            identifier,
            result: res,
        });
    });
}

pub(super) fn spawn_archive_issue(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    issue_id: String,
    identifier: String,
    prev_snapshot: Box<LinearIssue>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("archive:{issue_id}");
    state.tasks.start(&task_id, format!("Archive {identifier}"));
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = svc
            .archive_issue(&issue_id)
            .await
            .map(|_| ())
            .map_err(|e| format!("{e:#}"));
        let _ = tx.send(AsyncResult::IssueArchived {
            task_id,
            identifier,
            prev_snapshot,
            result: res,
        });
    });
}
