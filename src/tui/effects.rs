//! Side-effect execution for the Linear TUI: async GraphQL/SQLite writes with rollback,
//! `$EDITOR` external editing via `run_with_suspended_tui`, ANSI printing, clipboard, OSC 52,
//! and config theme persistence.

use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use bitefoundry_auth::open_browser_if_allowed;
use bitefoundry_theme::TerminalColorTier;
use bitefoundry_tui_chrome::{
    edit_text_in_external_editor, lines_to_ansi_string, print_lines_with_pager,
    run_with_suspended_tui, EventReader, TerminalGuard, ASCII_ICONS,
};
use ratatui::text::Line;
use tokio::sync::mpsc::UnboundedSender;

use super::{
    login::{spawn_api_key_login, spawn_browser_login},
    spawn::{
        spawn_add_comment, spawn_archive_issue, spawn_create_issue, spawn_detail_request,
        spawn_inbox_write, spawn_remote_search, spawn_sync, spawn_update_issue, spawn_view_issues,
    },
};
use crate::ui::state_types::{CommentTarget, SubmittedDraft as Draft};
use crate::{
    auth::oauth::NO_BROWSER_ENV,
    config::{self, AppConfig},
    models::{
        IssueDetail, LinearComment, LinearDocument, LinearIssue, LinearNotification, ProjectDetail,
        RateLimitSnapshot, ViewerContext, WorkspaceMetadata,
    },
    service::{search::RemoteSearchResults, LinearService, UpdateIssueRequest},
    sync::realtime::RealtimeUpdate,
    tui::runner::TuiTerminal,
    ui::{
        detail_view::build_detail_stream, state::UiEffect, state_detail::CachedDetails,
        state_favorites::ViewChange, TuiState,
    },
};

#[derive(Debug)]
pub enum InboxChange {
    Optimistic,
    Archived(String),
    ReadAll(Vec<LinearNotification>),
    ArchivedAll(Vec<LinearNotification>, Option<String>),
    Restored(Vec<LinearNotification>, String),
}

/// Snapshot returned when a background workspace sync finishes.
pub struct SyncSnapshot {
    pub viewer: Option<ViewerContext>,
    pub meta: WorkspaceMetadata,
    pub issues: Vec<LinearIssue>,
    pub details: CachedDetails,
    pub notifications: Vec<LinearNotification>,
    pub rate_limit: RateLimitSnapshot,
}

type WriteError = (anyhow::Error, Option<Draft>);
/// Result delivered asynchronously from a background `tokio::spawn` task back to the TUI loop.
pub enum AsyncResult {
    RemoteSearchLoaded {
        term: Arc<str>,
        result: Result<RemoteSearchResults, String>,
    },
    RankedSearchLoaded(Arc<str>, super::effects_v04::RankedResult),
    Realtime(RealtimeUpdate),
    IssueHistoryLoaded(
        String,
        Result<Vec<crate::models::IssueHistoryEntry>, String>,
    ),
    CurrentBranchLoaded {
        quiet: bool,
        result: Result<Box<LinearIssue>, String>,
    },
    IssueOperation(Box<super::effects_v03::IssueOperationFinished>),
    SyncCompleted {
        task_id: String,
        result: Result<Box<SyncSnapshot>, String>,
    },
    IssueCreated {
        task_id: String,
        result: Result<LinearIssue, WriteError>,
    },
    IssueUpdated {
        task_id: String,
        prev_snapshot: Box<LinearIssue>,
        result: Result<LinearIssue, String>,
    },
    CommentAdded {
        task_id: String,
        issue_id: String,
        identifier: String,
        result: Result<LinearComment, WriteError>,
    },
    IssueArchived {
        task_id: String,
        identifier: String,
        prev_snapshot: Box<LinearIssue>,
        result: Result<(), String>,
    },
    /// An inspector request finished; on success it carries the issue as the cache now
    /// holds it and the toast to show, if any.
    IssueDetailLoaded {
        task_id: String,
        done: Option<&'static str>,
        result: Result<Box<IssueDetail>, WriteError>,
    },
    /// An Inbox write finished. Failures carry the cached inbox for rollback.
    InboxWritten {
        task_id: String,
        result: Result<InboxChange, (String, Vec<LinearNotification>)>,
    },
    /// A project request finished; on success it carries the project as the cache now holds
    /// it and the toast to show, if any.
    ProjectLoaded {
        picker: Option<crate::ui::action::overlays_projects::CatalogPicker>,
        task_id: String,
        done: Option<&'static str>,
        result: Result<Box<ProjectDetail>, WriteError>,
    },
    /// A document request finished; on success it carries the document as the cache now
    /// holds it and the toast to show, if any.
    DocumentLoaded {
        task_id: String,
        done: Option<&'static str>,
        result: Result<Box<LinearDocument>, String>,
    },
    /// A saved view's issues arrived.
    ViewLoaded {
        task_id: String,
        view_id: String,
        result: Result<Vec<LinearIssue>, String>,
    },
    ViewChanged(Result<Box<ViewChange>, String>),
    LoginCompleted(Result<(Arc<LinearService>, ViewerContext), String>),
}

/// Terminal handles passed when temporarily suspending the TUI for `$EDITOR` or ANSI print pager.
pub struct TerminalHandles<'a> {
    pub terminal: &'a mut TuiTerminal,
    pub guard: &'a mut TerminalGuard,
    pub event_reader: &'a EventReader,
}

/// Drains and executes all pending [`UiEffect`]s queued on `state`.
pub fn dispatch_effects(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    cfg: &mut AppConfig,
    cfg_dir: &Path,
    config_dir_override: Option<&Path>,
    term: &mut TerminalHandles<'_>,
    (async_tx, write_tx): (&UnboundedSender<AsyncResult>, &UnboundedSender<AsyncResult>),
) -> bool {
    let effects = state.take_effects();
    let mut mutated = false;
    for effect in effects {
        let tx = if effect.is_write() {
            write_tx
        } else {
            async_tx
        };
        match effect {
            UiEffect::CopyClipboard(text) => {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(text);
                }
            }
            UiEffect::EmitOsc52(seq) => {
                let mut stdout = io::stdout();
                let _ = stdout.write_all(seq.as_bytes());
                let _ = stdout.flush();
            }
            UiEffect::OpenUrl(url) => {
                let opened = open_browser_if_allowed(&url, Some(NO_BROWSER_ENV));
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(url.clone());
                }
                if opened {
                    state.toast_info(format!("Opened {url}"));
                } else {
                    state.toast_info(format!("URL copied: {url}"));
                }
                mutated = true;
            }
            UiEffect::SubmitApiKeyLogin(api_key) => {
                spawn_api_key_login(
                    api_key,
                    cfg.clone(),
                    cfg_dir.to_path_buf(),
                    config_dir_override.map(Path::to_path_buf),
                    tx,
                );
                mutated = true;
            }
            UiEffect::StartBrowserLogin => {
                state.onboarding_browser_abort = Some(spawn_browser_login(
                    cfg.clone(),
                    cfg_dir.to_path_buf(),
                    config_dir_override.map(Path::to_path_buf),
                    tx,
                ));
                mutated = true;
            }
            UiEffect::ToggleMouseCapture(enabled) => {
                let _ = term.guard.set_mouse_capture(enabled);
            }
            UiEffect::SaveTheme(theme_id) => {
                cfg.theme = theme_id;
                if let Err(err) = cfg.save_to(&config::config_path_in(cfg_dir)) {
                    state.toast_error(err.to_string());
                }
                mutated = true;
            }
            UiEffect::EditExternal {
                issue_id,
                identifier,
                current_description,
            } => {
                handle_external_edit(state, term, &issue_id, &identifier, &current_description);
                mutated = true;
            }
            UiEffect::PrintIssue { issue_id } => {
                handle_print_issue(state, term, &issue_id);
                mutated = true;
            }
            UiEffect::IssueOperation(issue_id, operation) => {
                super::spawn_v03::spawn_issue_operation(state, service, issue_id, operation, tx);
                mutated = true;
            }
            UiEffect::SyncWorkspace { open_branch } => {
                spawn_sync(state, service, open_branch, tx);
                mutated = true;
            }
            UiEffect::LoadIssueHistory(id) => {
                super::spawn_v03::spawn_issue_history(service, id, tx);
                mutated = true;
            }
            UiEffect::CurrentBranchIssue { quiet } => {
                super::spawn_v03::spawn_current_branch(service, quiet, tx);
                mutated = true;
            }
            UiEffect::SearchRemote(term) => {
                spawn_remote_search(service, term, tx);
                mutated = true;
            }
            UiEffect::SearchRanked { term, kind } => {
                super::spawn_v04::spawn_ranked_search(service, term, kind, tx);
                mutated = true;
            }
            UiEffect::InboxWrite(write) => {
                spawn_inbox_write(state, service, write, tx);
                mutated = true;
            }
            effect @ (UiEffect::Project { .. }
            | UiEffect::Document { .. }
            | UiEffect::CreateDocumentInEditor(..)
            | UiEffect::EditDocument { .. }) => {
                super::effects_v03::dispatch_catalog_effect(state, term, service, effect, tx);
                mutated = true;
            }
            UiEffect::ManageView(action) => {
                super::spawn_v03::spawn_view_action(service, action, tx);
                mutated = true;
            }
            UiEffect::LoadView { view_id } => {
                spawn_view_issues(state, service, view_id, tx);
                mutated = true;
            }
            UiEffect::Detail {
                issue_id,
                request,
                draft,
            } => {
                spawn_detail_request(state, service, issue_id, request, draft, tx);
                mutated = true;
            }
            effect => {
                spawn_issue_write(state, service, effect, tx);
                mutated = true;
            }
        }
    }
    mutated
}

/// Applies an [`AsyncResult`] received from a completed background task into `state`.
pub fn apply_async_result(
    state: &mut TuiState,
    service: &mut Option<Arc<LinearService>>,
    msg: AsyncResult,
) {
    match msg {
        AsyncResult::RemoteSearchLoaded { term, result } => {
            super::effects_v04::apply_remote_search(state, term, result);
        }
        AsyncResult::RankedSearchLoaded(term, result) => state.complete_search(term, result),
        AsyncResult::IssueHistoryLoaded(id, result) => state.complete_issue_history(id, result),
        AsyncResult::CurrentBranchLoaded { quiet, result } => match result {
            Ok(issue) => state.open_found_issue(*issue),
            Err(err) if !quiet => state.toast_error(err),
            Err(_) => {}
        },
        AsyncResult::Realtime(update) => {
            if let Some(service) = service {
                super::effects_v03::apply_realtime(state, service, update);
            }
        }
        AsyncResult::IssueOperation(result) => {
            super::effects_v03::apply_issue_operation(state, *result);
        }
        AsyncResult::SyncCompleted { task_id, result } => {
            apply_sync_result(state, &task_id, result);
        }
        AsyncResult::IssueDetailLoaded {
            task_id,
            done,
            result,
        } => match result {
            Ok(detail) => {
                state.tasks.finish(&task_id);
                state.apply_issue_detail(*detail);
                if let Some(msg) = done {
                    state.toast_info(msg);
                }
            }
            Err(e) => write_failed(state, &task_id, "Issue update", e),
        },
        AsyncResult::InboxWritten { task_id, result } => {
            apply_inbox_result(state, &task_id, result);
        }
        AsyncResult::ProjectLoaded {
            picker,
            task_id,
            done,
            result,
        } => match result {
            Ok(detail) => {
                state.tasks.finish(&task_id);
                let id = detail.project.id.clone();
                state.apply_project_detail(*detail);
                if let Some(picker) = picker {
                    if !state.overlay.is_open()
                        && state.active_catalog()
                            == Some(crate::ui::state_catalog::Catalog::Projects)
                        && state.selected_project().is_some_and(|p| p.id == id)
                    {
                        state.show_catalog_picker(picker, &id);
                    }
                }
                if let Some(msg) = done {
                    state.toast_info(msg);
                }
            }
            Err(e) => write_failed(state, &task_id, "Project update", e),
        },
        AsyncResult::DocumentLoaded {
            task_id,
            done,
            result,
        } => match result {
            Ok(document) => {
                state.tasks.finish(&task_id);
                state.apply_document(*document);
                if let Some(msg) = done {
                    state.toast_info(msg);
                }
            }
            Err(err) => {
                state.tasks.fail(&task_id, err.clone());
                state.toast_error(format!("Document update failed: {err}"));
            }
        },
        AsyncResult::ViewChanged(result) => match result {
            Ok(change) => state.apply_view_change(*change),
            Err(message) => state.toast_error(message),
        },
        AsyncResult::ViewLoaded {
            task_id,
            view_id,
            result,
        } => match result {
            Ok(issues) => {
                state.tasks.finish(&task_id);
                state.apply_view_issues(&view_id, issues);
            }
            Err(err) => {
                state.tasks.fail(&task_id, err.clone());
                state.toast_error(format!("View failed to load: {err}"));
            }
        },
        AsyncResult::LoginCompleted(result) => {
            state.onboarding_submitting = false;
            state.onboarding_browser_pending = false;
            state.onboarding_browser_abort = None;
            match result {
                Ok((live_svc, viewer)) => {
                    *service = Some(Arc::clone(&live_svc));
                    state.onboarding_api_key.clear();
                    state.onboarding_api_key.shrink_to_fit();
                    state.onboarding_error = None;
                    state.load_from_storage(&live_svc, Some(viewer));
                    state.authenticated = true;
                    state.syncing = true;
                    state.push_effect(UiEffect::SyncWorkspace { open_branch: true });
                    state.toast_info("Signed in to Linear — syncing workspace...");
                }
                Err(msg) => state.onboarding_error = Some(msg),
            }
        }
        other => apply_issue_write_result(state, other),
    }
}

fn apply_inbox_result(
    state: &mut TuiState,
    task_id: &str,
    result: Result<InboxChange, (String, Vec<LinearNotification>)>,
) {
    match result {
        Ok(change) => {
            state.tasks.finish(task_id);
            match change {
                InboxChange::Optimistic => {}
                InboxChange::Archived(id) => {
                    state.last_archived_notification = Some(id);
                    state.toast_info("Notification archived");
                }
                InboxChange::ReadAll(cached) => {
                    state.set_notifications(cached);
                    state.toast_info("Marked all notifications read");
                }
                InboxChange::ArchivedAll(cached, archived) => {
                    state.set_notifications(cached);
                    if archived.is_some() {
                        state.last_archived_notification = archived;
                    }
                    state.toast_info("Archived all notifications");
                }
                InboxChange::Restored(cached, id) => {
                    state.set_notifications(cached);
                    if state.last_archived_notification.as_deref() == Some(&id) {
                        state.last_archived_notification = None;
                    }
                    state.toast_info("Notification restored");
                }
            }
        }
        Err((err, cached)) => {
            state.tasks.fail(task_id, err.clone());
            state.set_notifications(cached);
            state.toast_error(format!("Inbox update failed: {err}"));
        }
    }
}

/// Starts the background task of an issue write: create, update, comment, or archive.
fn spawn_issue_write(
    state: &mut TuiState,
    service: Option<&Arc<LinearService>>,
    effect: UiEffect,
    async_tx: &UnboundedSender<AsyncResult>,
) {
    match effect {
        UiEffect::CreateIssue(req, draft) => {
            spawn_create_issue(state, service, req, draft, async_tx);
        }
        UiEffect::UpdateIssue {
            issue_id,
            identifier,
            prev_snapshot,
            patch,
            ..
        } => {
            spawn_update_issue(
                state,
                service,
                issue_id,
                identifier,
                prev_snapshot,
                patch,
                async_tx,
            );
        }
        UiEffect::AddComment {
            draft,
            issue_id,
            identifier,
            body,
        } => spawn_add_comment(state, service, issue_id, identifier, body, draft, async_tx),
        UiEffect::ArchiveIssue {
            issue_id,
            identifier,
            prev_snapshot,
        } => {
            spawn_archive_issue(
                state,
                service,
                issue_id,
                identifier,
                prev_snapshot,
                async_tx,
            );
        }
        _ => {}
    }
}

fn write_failed(state: &mut TuiState, id: &str, label: &str, (err, draft): WriteError) {
    if err.is::<crate::service::SavedRemotely>() {
        state.tasks.finish(id);
        state.toast_warn(format!("{err:#}"));
        return;
    }
    state.tasks.fail(id, format!("{err:#}"));
    let hint = match draft {
        None => "",
        Some(Draft::Create(m)) if state.create_draft.is_none() => {
            state.create_draft = Some(*m);
            " · press c to resume"
        }
        Some(Draft::Comment(m)) if state.comment_draft.is_none() => {
            match &state.comment_draft.insert(*m).target {
                CommentTarget::New => " · press m to resume",
                CommentTarget::Edit(_) | CommentTarget::Reply(_) => " · Shift+M to resume",
                CommentTarget::ProjectUpdate(_) => " · press u to resume",
                CommentTarget::EditProjectUpdate { .. } => " · Shift+U to resume",
            }
        }
        Some(other) => {
            match other {
                Draft::Create(m) => state.recovered_create_drafts.push_back(*m),
                Draft::Comment(m) => state.recovered_comment_drafts.push_back(*m),
            }
            " · kept behind current draft"
        }
    };
    state.toast_error(format!("{label} failed: {err:#}{hint}"));
}

/// Applies the result of an issue write; a failed optimistic one is rolled back.
fn apply_issue_write_result(state: &mut TuiState, msg: AsyncResult) {
    match msg {
        AsyncResult::IssueCreated { task_id, result } => match result {
            Ok(issue) => {
                let (id, mut message) = (issue.id.clone(), format!("Created {}", issue.identifier));
                state.tasks.finish(&task_id);
                state.upsert_issue_in_memory(issue);
                if state.reveal_created_issue(&id) {
                    message.push_str(" · showing Created tab");
                }
                state.toast_info(message);
            }
            Err(e) => write_failed(state, &task_id, "Create", e),
        },
        AsyncResult::IssueUpdated {
            task_id,
            prev_snapshot,
            result,
        } => match result {
            Ok(updated) => {
                state.tasks.finish(&task_id);
                state.upsert_issue_in_memory(updated);
            }
            Err(err) => {
                state.tasks.fail(&task_id, err.clone());
                state.rollback_issue(*prev_snapshot, &err);
            }
        },
        AsyncResult::CommentAdded {
            task_id,
            issue_id,
            identifier,
            result,
        } => match result {
            Ok(comment) => {
                state.tasks.finish(&task_id);
                state
                    .comments_by_issue
                    .entry(issue_id)
                    .or_default()
                    .push(comment);
                state.detail_cache.clear();
                state.toast_info(format!("Comment posted on {identifier}"));
            }
            Err(e) => write_failed(state, &task_id, "Comment", e),
        },
        AsyncResult::IssueArchived {
            task_id,
            identifier: _,
            prev_snapshot,
            result,
        } => match result {
            Ok(()) => {
                state.tasks.finish(&task_id);
            }
            Err(err) => {
                state.tasks.fail(&task_id, err.clone());
                state.rollback_issue(*prev_snapshot, &err);
            }
        },
        _ => {}
    }
}

fn apply_sync_result(
    state: &mut TuiState,
    task_id: &str,
    result: Result<Box<SyncSnapshot>, String>,
) {
    state.syncing = false;
    match result {
        Ok(snap) => {
            state.tasks.finish(task_id);
            let count = snap.issues.len();
            if let Some(v) = snap.viewer {
                state.viewer = Some(v);
                state.authenticated = true;
            }
            state.apply_workspace_snapshot(snap.meta, snap.issues, snap.details, snap.rate_limit);
            state.set_notifications(snap.notifications);
            state.toast_info(format!("Synced {count} issues"));
        }
        Err(err) => {
            state.tasks.fail(task_id, err.clone());
            state.toast_error(format!("Sync failed: {err}"));
        }
    }
}

fn handle_external_edit(
    state: &mut TuiState,
    term: &mut TerminalHandles<'_>,
    issue_id: &str,
    identifier: &str,
    current_description: &str,
) {
    if let Some(updated) = edit_in_editor(state, term, current_description) {
        state.optimistic_update_issue(
            issue_id,
            UpdateIssueRequest {
                description: Some(updated),
                ..Default::default()
            },
            format!("Updated {identifier} description"),
        );
    }
}

/// Suspends the TUI to edit `text` as Markdown in `$EDITOR`. Returns the new text when it
/// was changed; otherwise says why not in a toast.
pub(super) fn edit_in_editor(
    state: &mut TuiState,
    term: &mut TerminalHandles<'_>,
    text: &str,
) -> Option<String> {
    let edited = run_with_suspended_tui(term.terminal, term.guard, Some(term.event_reader), || {
        edit_text_in_external_editor(text, "md")
    });
    match edited {
        Ok(Some(updated)) => return Some(updated),
        Ok(None) => state.toast_info("No changes in $EDITOR"),
        Err(err) => state.toast_error(format!("$EDITOR error: {err}")),
    }
    None
}

fn handle_print_issue(state: &mut TuiState, term: &mut TerminalHandles<'_>, _issue_id: &str) {
    let Some(detail) = state.selected_issue_detail() else {
        return;
    };
    let ascii = state.icons == ASCII_ICONS;
    let estimate = state.issue_estimate_label(&detail.issue);
    let stream = build_detail_stream(&detail, 80, &state.palette, ascii, estimate.as_deref());
    let mut lines: Vec<Line<'static>> = Vec::with_capacity(stream.total_lines());
    stream.for_each_visible_line(0, stream.total_lines(), |_g, _l, _m, line| {
        lines.push(line.clone());
    });
    let tier = if state.palette.no_color() {
        TerminalColorTier::NoColor
    } else {
        TerminalColorTier::TrueColor
    };
    let _rendered = lines_to_ansi_string(&lines, tier);
    let _ = run_with_suspended_tui(term.terminal, term.guard, Some(term.event_reader), || {
        print_lines_with_pager(&lines, tier, true)
    });
}

#[cfg(test)]
mod draft_tests {
    use super::*;
    use crate::ui::{action::overlays::handle_overlay_key, state::OverlayState};
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn state() -> TuiState {
        TuiState::new_demo("linear-dark", false, false)
    }

    fn compose(state: &mut TuiState, create: bool, text: &str, submit: bool) {
        if create {
            state.open_create_issue_modal();
        } else {
            state.open_comment_modal();
        }
        match &mut state.overlay {
            OverlayState::CreateIssue(m) => m.title = text.into(),
            OverlayState::CommentComposer(m) => m.body = text.into(),
            _ => panic!("expected composer"),
        }
        let key = if submit {
            KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)
        } else {
            KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)
        };
        handle_overlay_key(state, key);
    }

    #[tokio::test]
    async fn overlapping_creates_and_comments_keep_b_then_recover_failed_a() {
        for create in [true, false] {
            for fail in [true, false] {
                let mut state = state();
                let mut svc = Some(Arc::new(LinearService::demo().unwrap()));
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                compose(&mut state, create, "A", true);
                let mut effect = state.take_effects().pop().unwrap();
                if fail {
                    match &mut effect {
                        UiEffect::CreateIssue(req, _) => req.team = "MISSING".into(),
                        UiEffect::AddComment { issue_id, .. } => *issue_id = "missing".into(),
                        _ => panic!("expected submission"),
                    }
                }
                spawn_issue_write(&mut state, svc.as_ref(), effect, &tx);
                compose(&mut state, create, "B", false);
                apply_async_result(&mut state, &mut svc, rx.recv().await.unwrap());
                if fail {
                    assert!(state
                        .toasts
                        .current()
                        .unwrap()
                        .message
                        .contains("kept behind current draft"));
                }
                if create {
                    state.open_create_issue_modal();
                    assert!(matches!(&state.overlay,OverlayState::CreateIssue(m) if m.title=="B"));
                    assert_eq!(
                        state.create_draft.as_ref().map(|d| d.title.as_str()),
                        fail.then_some("A")
                    );
                } else {
                    state.open_comment_modal();
                    assert!(
                        matches!(&state.overlay,OverlayState::CommentComposer(m) if m.body=="B")
                    );
                    assert_eq!(
                        state.comment_draft.as_ref().map(|d| d.body.as_str()),
                        fail.then_some("A")
                    );
                }
                handle_overlay_key(
                    &mut state,
                    KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
                );
                if fail {
                    if create {
                        state.open_create_issue_modal();
                        assert!(
                            matches!(&state.overlay,OverlayState::CreateIssue(m) if m.title=="A")
                        );
                    } else {
                        state.open_comment_modal();
                        assert!(
                            matches!(&state.overlay,OverlayState::CommentComposer(m) if m.body=="A")
                        );
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn failed_replies_edits_and_updates_restore_the_exact_composer() {
        for target in [
            CommentTarget::Reply("missing".into()),
            CommentTarget::Edit("missing".into()),
            CommentTarget::ProjectUpdate(None),
            CommentTarget::EditProjectUpdate {
                id: "missing".into(),
                health: None,
            },
        ] {
            let mut state = state();
            state.open_comment_modal();
            let OverlayState::CommentComposer(m) = &mut state.overlay else {
                panic!()
            };
            m.target = target.clone();
            m.issue_id = "missing".into();
            m.body = " original ".into();
            let original = m.clone();
            handle_overlay_key(
                &mut state,
                KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
            );
            let mut svc = Some(Arc::new(LinearService::demo().unwrap()));
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            match state.take_effects().pop().unwrap() {
                UiEffect::Detail {
                    issue_id,
                    request,
                    draft,
                } => spawn_detail_request(&mut state, svc.as_ref(), issue_id, request, draft, &tx),
                UiEffect::Project {
                    project_id,
                    request,
                    draft,
                } => crate::tui::spawn::spawn_project_request(
                    &mut state,
                    svc.as_ref(),
                    project_id,
                    request,
                    draft,
                    &tx,
                ),
                _ => panic!(),
            }
            apply_async_result(&mut state, &mut svc, rx.recv().await.unwrap());
            assert_eq!(state.comment_draft.as_ref().unwrap().target, target);
            state.open_comment_composer(crate::ui::state::CommentModal {
                body: String::new(),
                ..original
            });
            assert!(
                matches!(&state.overlay,OverlayState::CommentComposer(m) if m.body==" original ")
            );
        }
    }

    #[test]
    fn create_failure_recovers_but_post_write_sync_failure_only_warns() {
        let cfg = AppConfig::default();
        let client =
            crate::linear::LinearClient::new(&cfg, crate::auth::LinearAuthManager::new(&cfg))
                .unwrap();
        let svc =
            LinearService::live_with(client, crate::storage::Storage::open_in_memory().unwrap());
        for saved in [false, true] {
            let mut state = state();
            compose(&mut state, true, "original", true);
            let UiEffect::CreateIssue(_, draft) = state.take_effects().pop().unwrap() else {
                panic!()
            };
            let err = anyhow::anyhow!("read failed");
            let err = if saved {
                svc.after_write::<()>(Err(err)).unwrap_err()
            } else {
                err
            };
            apply_async_result(
                &mut state,
                &mut None,
                AsyncResult::IssueCreated {
                    task_id: "create".into(),
                    result: Err((err, draft)),
                },
            );
            assert_eq!(state.create_draft.is_none(), saved);
            let toast = &state.toasts.current().unwrap().message;
            assert_eq!(
                toast.contains("Saved remotely; local sync failed: read failed"),
                saved
            );
            assert_eq!(toast.contains("press c"), !saved);
        }
    }
}
