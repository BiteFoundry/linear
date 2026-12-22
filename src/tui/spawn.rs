//! Background tasks behind TUI effects: workspace sync, issue writes, inspector requests,
//! and Inbox writes. Each reports back through an [`AsyncResult`].

use std::sync::Arc;

use chrono::{Duration, Utc};
use tokio::sync::mpsc::UnboundedSender;

use super::effects::{AsyncResult, InboxChange, SyncSnapshot};
use crate::{
    models::{LinearIssue, WorkspaceMetadata},
    service::{search::SearchScope, LinearService, UpdateDocumentRequest, UpdateIssueRequest},
    sync::now_rfc3339,
    ui::{
        state_catalog::ProjectRequest,
        state_detail::CachedDetails,
        state_knowledge::DocumentRequest,
        state_types::{DetailRequest, InboxWrite, SubmittedDraft},
        TuiState,
    },
};

pub(super) fn spawn_remote_search(
    service: Option<&Arc<LinearService>>,
    term: Arc<str>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(service) = service.cloned() else {
        return;
    };
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = service
            .search_remote(&term, SearchScope::All, 25)
            .await
            .map_err(|e| e.to_string());
        let _ = tx.send(AsyncResult::RemoteSearchLoaded { term, result });
    });
}

pub(super) fn spawn_sync(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    open_branch: bool,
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
                project_labels: Some(storage.list_project_labels()?),
                labels: storage.list_labels(None)?,
                users: storage.list_users()?,
                templates: Some(storage.list_templates()?),
            };
            let issues = storage.list_issues_filtered(&crate::models::IssueFilter {
                limit: 500,
                ..Default::default()
            })?;
            let details = CachedDetails::load(storage, &issues);
            Ok::<_, anyhow::Error>(Box::new(SyncSnapshot {
                viewer,
                meta,
                issues,
                details,
                notifications: storage.list_notifications(&now_rfc3339(), false)?,
                rate_limit: svc.rate_limit_status(),
            }))
        }
        .await
        .map_err(|e| format!("{e:#}"));
        let _ = tx.send(AsyncResult::SyncCompleted {
            task_id,
            result: res,
        });
        if open_branch {
            super::spawn_v03::spawn_current_branch(Some(&svc), true, &tx);
        }
    });
}

/// Runs a project request, then reads the project back from the cache.
pub(super) fn spawn_project_request(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    project_id: String,
    request: ProjectRequest,
    draft: Option<SubmittedDraft>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("project:{project_id}");
    state.tasks.start(&task_id, "Update project");
    let done = request.done_message();
    let picker = if let ProjectRequest::Pick(kind) = request {
        Some(kind)
    } else {
        None
    };
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = super::spawn_v03::perform_project_request(&svc, &project_id, request)
            .await
            .map(Box::new);
        let _ = tx.send(AsyncResult::ProjectLoaded {
            picker,
            task_id,
            done,
            result: result.map_err(|e| (e, draft)),
        });
    });
}

/// Runs a document request and answers with the document as the cache then holds it.
pub(super) fn spawn_document_request(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    document_id: String,
    request: DocumentRequest,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("document:{document_id}");
    state.tasks.start(&task_id, "Update document");
    let done = request.done_message();
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = match request {
            DocumentRequest::Refresh => svc.refresh_document(&document_id).await,
            DocumentRequest::Create(target, title, content) => {
                svc.create_document_for(&target, &title, Some(&content))
                    .await
            }
            DocumentRequest::Delete => svc.delete_document(&document_id).await,
            DocumentRequest::Restore => svc.unarchive_document(&document_id).await,
            DocumentRequest::SetContent(content) => {
                let req = UpdateDocumentRequest {
                    content: Some(content),
                    ..Default::default()
                };
                svc.update_document(&document_id, &req).await
            }
        };
        let _ = tx.send(AsyncResult::DocumentLoaded {
            task_id,
            done,
            result: result.map(Box::new).map_err(|e| format!("{e:#}")),
        });
    });
}

/// Asks Linear which issues a saved view lists now.
pub(super) fn spawn_view_issues(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    view_id: String,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("view:{view_id}");
    state.tasks.start(&task_id, "Load view");
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = svc
            .refresh_view_issues(&view_id)
            .await
            .map_err(|e| format!("{e:#}"));
        let _ = tx.send(AsyncResult::ViewLoaded {
            task_id,
            view_id,
            result,
        });
    });
}

pub(super) fn spawn_create_issue(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    req: crate::service::CreateIssueRequest,
    draft: Option<SubmittedDraft>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("create:{}", req.title);
    state.tasks.start(&task_id, format!("Create {}", req.title));
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = svc.create_issue(&req).await;
        let _ = tx.send(AsyncResult::IssueCreated {
            task_id,
            result: res.map_err(|e| (e, draft)),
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
    draft: Option<SubmittedDraft>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("comment:{issue_id}");
    state.tasks.start(&task_id, format!("Comment {identifier}"));
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = svc.add_comment(&issue_id, &body).await;
        let _ = tx.send(AsyncResult::CommentAdded {
            task_id,
            issue_id,
            identifier,
            result: res.map_err(|e| (e, draft)),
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

/// Runs an inspector request, then reads the issue back from the cache.
pub(super) fn spawn_detail_request(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    issue_id: String,
    request: DetailRequest,
    draft: Option<SubmittedDraft>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let task_id = format!("detail:{issue_id}");
    state.tasks.start(&task_id, "Update issue details");
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = async {
            match &request {
                DetailRequest::Refresh => return svc.refresh_issue(&issue_id).await,
                DetailRequest::Link { kind, other } => {
                    svc.link_issues(&issue_id, *kind, other).await?;
                }
                DetailRequest::Unlink { relation_id } => svc.unlink_issues(relation_id).await?,
                DetailRequest::Reply { comment_id, body } => {
                    svc.reply_to_comment(comment_id, body).await?;
                }
                DetailRequest::EditComment { comment_id, body } => {
                    svc.edit_comment(comment_id, body).await?;
                }
                DetailRequest::DeleteComment { comment_id } => {
                    svc.delete_comment(comment_id).await?;
                }
                DetailRequest::SetCommentResolved {
                    comment_id,
                    resolved,
                } => {
                    svc.set_comment_resolved(comment_id, *resolved).await?;
                }
                DetailRequest::AttachFile(path) => {
                    svc.upload_attachment(&issue_id, path, None).await?;
                }
                DetailRequest::AttachUrl(url) => {
                    svc.attach_link(&issue_id, url, None).await?;
                }
                DetailRequest::AttachmentTitle(id, title) => {
                    svc.update_attachment_title(id, title).await?;
                }
                DetailRequest::React { comment_id, emoji } => {
                    match comment_id {
                        Some(comment_id) => svc.react_to_comment(comment_id, emoji).await?,
                        None => svc.react_to_issue(&issue_id, emoji).await?,
                    };
                }
                DetailRequest::Unreact { reaction_id } => svc.remove_reaction(reaction_id).await?,
            }
            svc.after_write(svc.get_issue(&issue_id).await)
        }
        .await
        .map(Box::new);
        let _ = tx.send(AsyncResult::IssueDetailLoaded {
            task_id,
            done: request.done_message(),
            result: res.map_err(|e| (e, draft)),
        });
    });
}

pub(super) fn spawn_inbox_write(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    write: InboxWrite,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(svc) = service.cloned() else {
        return;
    };
    let id = match &write {
        InboxWrite::SetRead { id, .. }
        | InboxWrite::Snooze { id, .. }
        | InboxWrite::Archive { id }
        | InboxWrite::Unarchive { id } => id.as_str(),
        InboxWrite::ReadAll => "read-all",
        InboxWrite::ArchiveAll => "archive-all",
    };
    let task_id = format!("inbox:{id}");
    state.tasks.start(&task_id, "Update inbox");
    let tx = tx.clone();
    tokio::spawn(async move {
        let cached = || svc.storage().list_notifications(&now_rfc3339(), false);
        let result = async {
            Ok::<_, anyhow::Error>(match write {
                InboxWrite::SetRead { id, read } => {
                    svc.set_notification_read(&id, read).await?;
                    InboxChange::Optimistic
                }
                InboxWrite::Snooze { id, hours } => {
                    let until = Utc::now() + Duration::hours(hours);
                    svc.snooze_notification(&id, Some(until)).await?;
                    InboxChange::Optimistic
                }
                InboxWrite::Archive { id } => {
                    svc.archive_notification(&id).await?;
                    InboxChange::Archived(id)
                }
                InboxWrite::ReadAll => {
                    svc.mark_all_notifications_read().await?;
                    InboxChange::ReadAll(cached()?)
                }
                InboxWrite::ArchiveAll => {
                    let last = svc.archive_all_notifications().await?;
                    InboxChange::ArchivedAll(cached()?, last)
                }
                InboxWrite::Unarchive { id } => {
                    svc.unarchive_notification(&id).await?;
                    InboxChange::Restored(cached()?, id)
                }
            })
        }
        .await
        .map_err(|err| (format!("{err:#}"), cached().unwrap_or_default()));
        let _ = tx.send(AsyncResult::InboxWritten { task_id, result });
    });
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    async fn write_inbox(svc: &Arc<LinearService>, write: InboxWrite) -> AsyncResult {
        let mut state = TuiState::new_demo("linear-dark", true, true);
        let (tx, mut rx) = unbounded_channel();
        spawn_inbox_write(&mut state, Some(svc), write, &tx);
        rx.recv().await.expect("inbox write result")
    }

    async fn request_detail(svc: &Arc<LinearService>, request: DetailRequest) -> AsyncResult {
        let mut state = TuiState::new_demo("linear-dark", true, true);
        let (tx, mut rx) = unbounded_channel();
        spawn_detail_request(
            &mut state,
            Some(svc),
            "iss-eng-1".into(),
            request,
            None,
            &tx,
        );
        rx.recv().await.expect("detail result")
    }

    #[tokio::test]
    async fn a_project_update_is_posted_and_the_project_read_back() {
        let svc = Arc::new(LinearService::demo().expect("demo service"));
        let mut state = TuiState::new_demo("linear-dark", true, true);
        let (tx, mut rx) = unbounded_channel();
        let request = ProjectRequest::PostUpdate {
            body: "Slipping a week".into(),
            health: Some(crate::models::ProjectHealth::OffTrack),
        };
        spawn_project_request(
            &mut state,
            Some(&svc),
            "proj-sqlite".into(),
            request,
            None,
            &tx,
        );
        let Some(AsyncResult::ProjectLoaded { done, result, .. }) = rx.recv().await else {
            panic!("project requests answer with ProjectLoaded");
        };
        assert_eq!(done, Some("Project update posted"));
        let detail = result.expect("project detail");
        assert_eq!(detail.updates.len(), 3);
        assert_eq!(detail.updates[0].body, "Slipping a week");
        assert_eq!(
            detail.project.health,
            Some(crate::models::ProjectHealth::OffTrack)
        );
        assert_eq!(detail.milestones.len(), 3);

        spawn_project_request(
            &mut state,
            Some(&svc),
            "proj-sqlite".into(),
            ProjectRequest::Refresh,
            None,
            &tx,
        );
        let Some(AsyncResult::ProjectLoaded { done, result, .. }) = rx.recv().await else {
            panic!("project requests answer with ProjectLoaded");
        };
        assert_eq!(done, None);
        assert_eq!(result.expect("project detail").updates.len(), 3);
    }

    #[tokio::test]
    async fn a_document_is_saved_and_read_back() {
        let svc = Arc::new(LinearService::demo().expect("demo service"));
        let mut state = TuiState::new_demo("linear-dark", true, true);
        let (tx, mut rx) = unbounded_channel();
        let id = "doc-sync-design".to_string();
        let request = DocumentRequest::SetContent("# Rewritten".into());
        spawn_document_request(&mut state, Some(&svc), id.clone(), request, &tx);
        let Some(AsyncResult::DocumentLoaded { done, result, .. }) = rx.recv().await else {
            panic!("document requests answer with DocumentLoaded");
        };
        assert_eq!(done, Some("Document saved"));
        let saved = result.expect("saved document");
        assert_eq!(saved.content.as_deref(), Some("# Rewritten"));
        assert_eq!(saved.title, "Delta sync design");

        spawn_document_request(&mut state, Some(&svc), id, DocumentRequest::Refresh, &tx);
        let Some(AsyncResult::DocumentLoaded { done, result, .. }) = rx.recv().await else {
            panic!("document requests answer with DocumentLoaded");
        };
        assert_eq!(done, None);
        let read = result.expect("document");
        assert_eq!(read.content.as_deref(), Some("# Rewritten"));

        let missing = "doc-missing".to_string();
        spawn_document_request(
            &mut state,
            Some(&svc),
            missing,
            DocumentRequest::Refresh,
            &tx,
        );
        let Some(AsyncResult::DocumentLoaded { result, .. }) = rx.recv().await else {
            panic!("document requests answer with DocumentLoaded");
        };
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn a_saved_view_loads_the_issues_the_demo_rail_lists_for_it() {
        let svc = Arc::new(LinearService::demo().expect("demo service"));
        let mut state = TuiState::new_demo("linear-dark", true, true);
        let (tx, mut rx) = unbounded_channel();
        for view_id in ["view-mine", "view-urgent", "view-bugs"] {
            spawn_view_issues(&mut state, Some(&svc), view_id.into(), &tx);
            let Some(AsyncResult::ViewLoaded { result, .. }) = rx.recv().await else {
                panic!("view requests answer with ViewLoaded");
            };
            let issues = result.expect("view issues");
            let nav = crate::ui::NavItem::SavedView {
                id: view_id.into(),
                name: String::new(),
            };
            assert_eq!(issues.len(), state.count_for_nav(&nav), "{view_id}");
            for issue in &issues {
                assert!(state.saved_views.lists(view_id, &issue.id), "{view_id}");
            }
        }
    }

    #[tokio::test]
    async fn detail_requests_write_through_the_service_and_return_the_cached_issue() {
        let svc = Arc::new(LinearService::demo().expect("demo service"));
        let requests = [
            DetailRequest::Reply {
                comment_id: "cmt-1".into(),
                body: "Thanks".into(),
            },
            DetailRequest::React {
                comment_id: None,
                emoji: "🚀".into(),
            },
            DetailRequest::Link {
                kind: crate::models::IssueRelationKind::Related,
                other: "ENG-3".into(),
            },
            DetailRequest::Unlink {
                relation_id: "rel-1".into(),
            },
        ];
        let mut last = None;
        for request in requests {
            let AsyncResult::IssueDetailLoaded { done, result, .. } =
                request_detail(&svc, request).await
            else {
                panic!("detail requests answer with IssueDetailLoaded");
            };
            assert!(done.is_some());
            last = Some(result.expect("request succeeds"));
        }
        let detail = last.expect("four results");
        assert_eq!(detail.comments.len(), 2);
        assert_eq!(detail.comments[1].parent_id.as_deref(), Some("cmt-1"));
        assert_eq!(detail.reactions.len(), 4);
        let related: Vec<&str> = detail
            .relations
            .iter()
            .map(|r| r.other_identifier.as_str())
            .collect();
        assert_eq!(related, ["ENG-3"]);

        let missing = DetailRequest::DeleteComment {
            comment_id: "cmt-missing".into(),
        };
        let AsyncResult::IssueDetailLoaded { result, .. } = request_detail(&svc, missing).await
        else {
            panic!("detail requests answer with IssueDetailLoaded");
        };
        assert!(result
            .expect_err("unknown comment")
            .0
            .to_string()
            .contains("cmt-missing"));
    }

    #[tokio::test]
    async fn inbox_write_reaches_the_cache_and_a_failure_returns_the_cached_inbox() {
        let svc = Arc::new(LinearService::demo().expect("demo service"));

        let read = InboxWrite::SetRead {
            id: "ntf-1".into(),
            read: true,
        };
        let done = write_inbox(&svc, read).await;
        assert!(matches!(
            done,
            AsyncResult::InboxWritten { result: Ok(_), .. }
        ));
        assert_eq!(svc.unread_inbox_count().expect("unread count"), 2);

        let snooze = InboxWrite::Snooze {
            id: "ntf-2".into(),
            hours: 4,
        };
        let _ = write_inbox(&svc, snooze).await;
        let visible = svc.storage().list_notifications(&now_rfc3339(), false);
        assert_eq!(visible.expect("visible inbox").len(), 7);

        let missing = InboxWrite::Archive {
            id: "ntf-missing".into(),
        };
        let AsyncResult::InboxWritten {
            result: Err((err, cached)),
            ..
        } = write_inbox(&svc, missing).await
        else {
            panic!("archiving an unknown notification must fail");
        };
        assert!(err.contains("ntf-missing"), "{err}");
        assert_eq!(cached.len(), 7);
    }
}
