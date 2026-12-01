//! Side-effect execution for the Linear TUI: async GraphQL/SQLite writes with rollback,
//! `$EDITOR` external editing via `run_with_suspended_tui`, ANSI printing, clipboard, OSC 52,
//! and config theme persistence.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bitefoundry_auth::open_browser_if_allowed;
use bitefoundry_runtime::tls::client_builder;
use bitefoundry_theme::TerminalColorTier;
use bitefoundry_tui_chrome::{
    edit_text_in_external_editor, lines_to_ansi_string, print_lines_with_pager,
    run_with_suspended_tui, EventReader, TerminalGuard, ASCII_ICONS,
};
use ratatui::text::Line;
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    auth::{
        oauth::{start_pkce_oauth_login, NO_BROWSER_ENV},
        LinearAuthManager, LinearCredentials,
    },
    config::{self, AppConfig},
    linear::LinearClient,
    models::{LinearComment, LinearIssue, RateLimitSnapshot, ViewerContext, WorkspaceMetadata},
    service::{LinearService, UpdateIssueRequest},
    tui::runner::TuiTerminal,
    ui::{detail_view::build_detail_stream, state::UiEffect, TuiState},
};

/// How long the onboarding screen waits for the user to approve access in the browser.
const BROWSER_LOGIN_TIMEOUT: Duration = Duration::from_secs(180);

/// Snapshot returned when a background workspace sync finishes.
pub struct SyncSnapshot {
    pub viewer: Option<ViewerContext>,
    pub meta: WorkspaceMetadata,
    pub issues: Vec<LinearIssue>,
    pub comments: std::collections::HashMap<String, Vec<LinearComment>>,
    pub rate_limit: RateLimitSnapshot,
}

/// Result delivered asynchronously from a background `tokio::spawn` task back to the TUI loop.
pub enum AsyncResult {
    SyncCompleted {
        task_id: String,
        result: Result<Box<SyncSnapshot>, String>,
    },
    IssueCreated {
        task_id: String,
        result: Result<LinearIssue, String>,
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
        result: Result<LinearComment, String>,
    },
    IssueArchived {
        task_id: String,
        identifier: String,
        prev_snapshot: Box<LinearIssue>,
        result: Result<(), String>,
    },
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
    async_tx: &UnboundedSender<AsyncResult>,
) -> bool {
    let effects = state.take_effects();
    if effects.is_empty() {
        return false;
    }

    let mut mutated = false;
    for effect in effects {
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
                    async_tx,
                );
                mutated = true;
            }
            UiEffect::StartBrowserLogin => {
                state.onboarding_browser_abort = Some(spawn_browser_login(
                    cfg.clone(),
                    cfg_dir.to_path_buf(),
                    config_dir_override.map(Path::to_path_buf),
                    async_tx,
                ));
                mutated = true;
            }
            UiEffect::ToggleMouseCapture(enabled) => {
                let _ = term.guard.set_mouse_capture(enabled);
            }
            UiEffect::SaveTheme(theme_id) => {
                cfg.theme = theme_id;
                let _ = cfg.save_to(&config::config_path_in(cfg_dir));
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
            UiEffect::SyncWorkspace => {
                spawn_sync(state, service, async_tx);
                mutated = true;
            }
            UiEffect::CreateIssue(req) => {
                spawn_create_issue(state, service, req, async_tx);
                mutated = true;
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
                mutated = true;
            }
            UiEffect::AddComment {
                issue_id,
                identifier,
                body,
            } => {
                spawn_add_comment(state, service, issue_id, identifier, body, async_tx);
                mutated = true;
            }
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
        AsyncResult::SyncCompleted { task_id, result } => {
            state.syncing = false;
            match result {
                Ok(snap) => {
                    state.tasks.finish(&task_id);
                    let count = snap.issues.len();
                    if let Some(v) = snap.viewer {
                        state.viewer = Some(v);
                        state.authenticated = true;
                    }
                    state.apply_workspace_snapshot(
                        snap.meta,
                        snap.issues,
                        snap.comments,
                        snap.rate_limit,
                    );
                    state.toast_info(format!("Synced {count} issues"));
                }
                Err(err) => {
                    state.tasks.fail(&task_id, err.clone());
                    state.toast_error(format!("Sync failed: {err}"));
                }
            }
        }
        AsyncResult::IssueCreated { task_id, result } => match result {
            Ok(issue) => {
                let ident = issue.identifier.clone();
                state.tasks.finish(&task_id);
                state.upsert_issue_in_memory(issue);
                state.toast_info(format!("Created {ident}"));
            }
            Err(err) => {
                state.tasks.fail(&task_id, err.clone());
                state.toast_error(format!("Create failed: {err}"));
            }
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
            Err(err) => {
                state.tasks.fail(&task_id, err.clone());
                state.toast_error(format!("Comment failed: {err}"));
            }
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
                    state.push_effect(UiEffect::SyncWorkspace);
                    state.toast_info("Signed in to Linear — syncing workspace...");
                }
                Err(msg) => state.onboarding_error = Some(msg),
            }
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
    match run_with_suspended_tui(term.terminal, term.guard, Some(term.event_reader), || {
        edit_text_in_external_editor(current_description, "md")
    }) {
        Ok(Some(updated)) => {
            state.optimistic_update_issue(
                issue_id,
                UpdateIssueRequest {
                    description: Some(updated),
                    ..Default::default()
                },
                format!("Updated {identifier} description"),
            );
        }
        Ok(None) => state.toast_info("No changes in $EDITOR"),
        Err(err) => state.toast_error(format!("$EDITOR error: {err}")),
    }
}

fn handle_print_issue(state: &mut TuiState, term: &mut TerminalHandles<'_>, _issue_id: &str) {
    let Some(detail) = state.selected_issue_detail() else {
        return;
    };
    let ascii = state.icons == ASCII_ICONS;
    let stream = build_detail_stream(&detail, 80, &state.palette, ascii);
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

fn spawn_sync(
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

fn spawn_create_issue(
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

fn spawn_update_issue(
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

fn spawn_add_comment(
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

fn spawn_archive_issue(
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

fn spawn_api_key_login(
    api_key: String,
    cfg: AppConfig,
    cfg_dir: PathBuf,
    config_dir_override: Option<PathBuf>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let tx = tx.clone();
    tokio::spawn(async move {
        let auth = LinearAuthManager::new_in_dir(&cfg, &cfg_dir);
        let verify_auth = auth.clone().with_api_key_override(Some(api_key.clone()));
        let creds = LinearCredentials::personal_api_key(api_key);
        let res = complete_login(
            &cfg,
            config_dir_override.as_deref(),
            &auth,
            verify_auth,
            creds,
        )
        .await
        .map_err(|e| sanitize_login_error(&e));
        let _ = tx.send(AsyncResult::LoginCompleted(res));
    });
}

/// Runs the one-click browser (OAuth PKCE) sign-in; the returned handle cancels the wait.
fn spawn_browser_login(
    cfg: AppConfig,
    cfg_dir: PathBuf,
    config_dir_override: Option<PathBuf>,
    tx: &UnboundedSender<AsyncResult>,
) -> tokio::task::AbortHandle {
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = async {
            let http = client_builder(&cfg.tls_extra_ca_config())?
                .timeout(Duration::from_secs(30))
                .build()?;
            let pending = start_pkce_oauth_login(&cfg.resolved_oauth_client_id(), None).await?;
            if !open_browser_if_allowed(&pending.authorize_url, Some(NO_BROWSER_ENV)) {
                anyhow::bail!(
                    "Could not open a browser here. Run `linear login --oauth` in your shell, or paste an API key."
                );
            }
            let creds = pending.finish(&http, BROWSER_LOGIN_TIMEOUT).await?;

            // The verification request reads the OAuth token back from the store.
            let auth = LinearAuthManager::new_in_dir(&cfg, &cfg_dir);
            auth.save_credentials(&creds)?;
            let done = complete_login(
                &cfg,
                config_dir_override.as_deref(),
                &auth,
                auth.clone(),
                creds,
            )
            .await;
            if done.is_err() {
                let _ = auth.clear_credentials();
            }
            done
        }
        .await
        .map_err(|e| sanitize_login_error(&e));
        let _ = tx.send(AsyncResult::LoginCompleted(res));
    })
    .abort_handle()
}

/// Verifies `creds` with Linear's `viewer` query, stores them with the viewer identity, and
/// opens the live service.
async fn complete_login(
    cfg: &AppConfig,
    config_dir_override: Option<&Path>,
    auth: &LinearAuthManager,
    verify_auth: LinearAuthManager,
    mut creds: LinearCredentials,
) -> anyhow::Result<(Arc<LinearService>, ViewerContext)> {
    let viewer = LinearClient::new(cfg, verify_auth)?
        .viewer_and_org()
        .await?;
    creds.viewer_id = Some(viewer.viewer.id.clone());
    creds.viewer_email = viewer.viewer.email.clone();
    creds.org_name = Some(viewer.organization.name.clone());
    auth.save_credentials(&creds)?;

    let live_svc = Arc::new(LinearService::live(cfg.clone(), config_dir_override)?);
    Ok((live_svc, viewer))
}

fn sanitize_login_error(err: &anyhow::Error) -> String {
    let msg = format!("{err:#}");
    if msg.contains("lin_api_") {
        "Authentication failed. Check your Linear Personal API Key and try again.".to_string()
    } else {
        msg
    }
}
