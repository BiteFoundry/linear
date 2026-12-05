//! 2-lane Linear synchronization engine with incremental `updatedAt` cursors, exponential
//! error backoff, and per-endpoint circuit breaking.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use bitefoundry_runtime::sync::{
    CircuitBreakerConfig, EndpointCircuitBreaker, ErrorBackoffState, PeriodicBackoffTracker,
    SyncSharedState,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};
use tracing::{debug, warn};

use crate::{
    config::AppConfig,
    linear::LinearClient,
    models::{is_unauthenticated_error, IssueDetail, RateLimitSnapshot, WorkspaceMetadata},
    storage::Storage,
};

/// `sync_cursors` key storing the latest observed issue `updatedAt` ISO-8601 watermark.
pub const ISSUES_UPDATED_AT_CURSOR_KEY: &str = "issues_updated_at";
const DEFAULT_PAGE_SIZE: usize = 100;
const MAX_DELTA_PAGES: usize = 200;
const AUTH_PAUSE_DURATION: Duration = Duration::from_secs(60);

/// Summary produced by [`delta_sync_issues`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeltaSyncReport {
    pub pages_fetched: usize,
    pub issues_upserted: usize,
    pub previous_cursor: Option<String>,
    pub new_cursor: Option<String>,
}

/// Active TUI / daemon focus hint used to prioritize on-demand detail refreshes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusTarget {
    pub team_key: Option<String>,
    pub issue_id: Option<String>,
}

/// Commands accepted by the background sync engine and IPC daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncCommand {
    BootstrapWorkspace,
    DeltaSync,
    RefreshIssue { id_or_identifier: String },
    Nudge,
    Shutdown,
}

/// Events broadcast by the sync engine to attached TUI and daemon subscribers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncEvent {
    SyncStateChanged {
        busy: bool,
        summary: String,
    },
    WorkspaceBootstrapped {
        teams: usize,
        states: usize,
        cycles: usize,
        projects: usize,
    },
    IssuesDeltaSynced {
        report: DeltaSyncReport,
        rate_limit: RateLimitSnapshot,
    },
    IssueDetailRefreshed {
        issue_id: String,
        identifier: String,
        comments: usize,
    },
    SyncError {
        message: String,
    },
}

/// Handle for issuing commands, focus hints, and interactive activity pings to a running sync loop.
#[derive(Clone)]
pub struct SyncController {
    focus_tx: watch::Sender<FocusTarget>,
    cmd_tx: mpsc::UnboundedSender<SyncCommand>,
    shared: Arc<SyncSharedState>,
}

impl SyncController {
    /// Wraps pre-existing channels (e.g. from a `DaemonClient` bridge).
    pub fn from_channels(
        focus_tx: watch::Sender<FocusTarget>,
        cmd_tx: mpsc::UnboundedSender<SyncCommand>,
    ) -> Self {
        Self {
            focus_tx,
            cmd_tx,
            shared: Arc::new(SyncSharedState::new()),
        }
    }

    pub fn request(&self, cmd: SyncCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn set_focus(&self, focus: FocusTarget) {
        let _ = self.focus_tx.send(focus);
    }

    pub fn notify_activity(&self) {
        self.shared.record_activity(Instant::now());
    }

    pub fn shared_state(&self) -> &Arc<SyncSharedState> {
        &self.shared
    }
}

/// Lane 1: Fetches workspace metadata (teams, workflow states, cycles, projects, labels, users)
/// and commits it atomically into local SQLite.
pub async fn bootstrap_workspace(
    client: &LinearClient,
    storage: &Storage,
) -> Result<WorkspaceMetadata> {
    let meta = client.fetch_workspace_metadata().await?;
    storage.upsert_workspace_metadata(&meta)?;
    debug!(
        teams = meta.teams.len(),
        states = meta.workflow_states.len(),
        cycles = meta.cycles.len(),
        projects = meta.projects.len(),
        "bootstrapped Linear workspace metadata"
    );
    Ok(meta)
}

/// Lane 2: Incrementally fetches issues updated at or after the persisted `issues_updated_at`
/// cursor via Relay pagination, upserting each page transactionally and advancing the cursor.
pub async fn delta_sync_issues(
    client: &LinearClient,
    storage: &Storage,
) -> Result<DeltaSyncReport> {
    let previous_cursor = storage.get_sync_cursor(ISSUES_UPDATED_AT_CURSOR_KEY)?;
    let mut after: Option<String> = None;
    let mut pages_fetched = 0usize;
    let mut issues_upserted = 0usize;
    let mut max_updated_at = previous_cursor.clone();

    for _ in 0..MAX_DELTA_PAGES {
        let page = client
            .list_issues_page(
                previous_cursor.as_deref(),
                after.as_deref(),
                DEFAULT_PAGE_SIZE,
            )
            .await?;
        pages_fetched += 1;

        for issue in &page.issues {
            if !issue.updated_at.is_empty()
                && max_updated_at
                    .as_deref()
                    .is_none_or(|cur| issue.updated_at.as_str() > cur)
            {
                max_updated_at = Some(issue.updated_at.clone());
            }
        }

        issues_upserted += storage.upsert_issues(&page.issues, true)?;

        if !page.page_info.has_next_page {
            break;
        }
        let Some(next_cursor) = page.page_info.end_cursor.filter(|c| !c.trim().is_empty()) else {
            break;
        };
        if after.as_deref() == Some(next_cursor.as_str()) {
            break;
        }
        after = Some(next_cursor);
    }

    if let Some(ref watermark) = max_updated_at {
        if max_updated_at != previous_cursor {
            storage.set_sync_cursor(ISSUES_UPDATED_AT_CURSOR_KEY, watermark)?;
        }
    }

    debug!(
        pages_fetched,
        issues_upserted,
        new_cursor = ?max_updated_at,
        "completed Linear delta issue sync"
    );

    Ok(DeltaSyncReport {
        pages_fetched,
        issues_upserted,
        previous_cursor,
        new_cursor: max_updated_at,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SyncLane {
    Workspace,
    Issues,
    IssueDetail,
}

/// Spawns the background 2-lane sync engine task and returns its [`SyncController`].
pub fn spawn_sync_engine(
    cfg: AppConfig,
    client: LinearClient,
    storage: Storage,
    event_tx: mpsc::UnboundedSender<SyncEvent>,
) -> SyncController {
    let (focus_tx, focus_rx) = watch::channel(FocusTarget::default());
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let shared = Arc::new(SyncSharedState::new());
    let controller = SyncController {
        focus_tx,
        cmd_tx,
        shared: Arc::clone(&shared),
    };

    tokio::spawn(run_sync_loop(
        cfg, client, storage, shared, focus_rx, cmd_rx, event_tx,
    ));

    controller
}

async fn run_sync_loop(
    cfg: AppConfig,
    client: LinearClient,
    storage: Storage,
    shared: Arc<SyncSharedState>,
    mut focus_rx: watch::Receiver<FocusTarget>,
    mut cmd_rx: mpsc::UnboundedReceiver<SyncCommand>,
    event_tx: mpsc::UnboundedSender<SyncEvent>,
) {
    let interval_secs = cfg.sync_interval_secs.max(15);
    let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await; // consume immediate first tick

    let mut backoff = ErrorBackoffState::new(5_000);
    let mut breaker = EndpointCircuitBreaker::<SyncLane>::new(CircuitBreakerConfig::default());
    let mut idle_tracker = PeriodicBackoffTracker::new();

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(SyncCommand::Shutdown) | None => break,
                    Some(SyncCommand::BootstrapWorkspace) => {
                        run_bootstrap_step(&client, &storage, &shared, &mut backoff, &mut breaker, &event_tx).await;
                    }
                    Some(SyncCommand::DeltaSync) | Some(SyncCommand::Nudge) => {
                        shared.clear_auth_pause();
                        run_delta_step(&client, &storage, &shared, &mut backoff, &mut breaker, &event_tx).await;
                    }
                    Some(SyncCommand::RefreshIssue { id_or_identifier }) => {
                        run_issue_detail_step(&client, &storage, &shared, &mut breaker, &event_tx, &id_or_identifier).await;
                    }
                }
            }
            changed = focus_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                let focus = focus_rx.borrow().clone();
                if let Some(issue_id) = focus.issue_id {
                    run_issue_detail_step(&client, &storage, &shared, &mut breaker, &event_tx, &issue_id).await;
                }
            }
            _ = ticker.tick() => {
                let now = Instant::now();
                if shared.is_auth_paused(now) || backoff.is_backed_off(now) {
                    continue;
                }
                let (idle_dur, seq) = shared.idle_snapshot(now);
                if !idle_tracker.on_tick(idle_dur, seq) {
                    continue;
                }
                run_delta_step(&client, &storage, &shared, &mut backoff, &mut breaker, &event_tx).await;
            }
        }
    }
}

async fn run_bootstrap_step(
    client: &LinearClient,
    storage: &Storage,
    shared: &SyncSharedState,
    backoff: &mut ErrorBackoffState,
    breaker: &mut EndpointCircuitBreaker<SyncLane>,
    event_tx: &mpsc::UnboundedSender<SyncEvent>,
) {
    let now = Instant::now();
    if !breaker.should_allow(&SyncLane::Workspace, now) {
        return;
    }
    let _ = event_tx.send(SyncEvent::SyncStateChanged {
        busy: true,
        summary: "Syncing workspace...".to_string(),
    });
    match bootstrap_workspace(client, storage).await {
        Ok(meta) => {
            backoff.record_success();
            breaker.record_success(&SyncLane::Workspace);
            if let Err(err) = super::knowledge::sync_knowledge(client, storage).await {
                warn!(error = %err, "Linear documents, initiatives, and views sync failed");
            }
            let _ = event_tx.send(SyncEvent::WorkspaceBootstrapped {
                teams: meta.teams.len(),
                states: meta.workflow_states.len(),
                cycles: meta.cycles.len(),
                projects: meta.projects.len(),
            });
            let _ = event_tx.send(SyncEvent::SyncStateChanged {
                busy: false,
                summary: "Idle".to_string(),
            });
            shrink_memory(storage);
        }
        Err(err) => {
            handle_sync_failure(
                SyncLane::Workspace,
                &err,
                shared,
                backoff,
                breaker,
                event_tx,
            );
        }
    }
}

async fn run_delta_step(
    client: &LinearClient,
    storage: &Storage,
    shared: &SyncSharedState,
    backoff: &mut ErrorBackoffState,
    breaker: &mut EndpointCircuitBreaker<SyncLane>,
    event_tx: &mpsc::UnboundedSender<SyncEvent>,
) {
    let now = Instant::now();
    if !breaker.should_allow(&SyncLane::Issues, now) {
        return;
    }
    let _ = event_tx.send(SyncEvent::SyncStateChanged {
        busy: true,
        summary: "Syncing issues...".to_string(),
    });
    match delta_sync_issues(client, storage).await {
        Ok(report) => {
            backoff.record_success();
            breaker.record_success(&SyncLane::Issues);
            if let Err(err) = super::inbox::sync_inbox(client, storage).await {
                warn!(error = %err, "Linear inbox sync failed");
            }
            if report.issues_upserted > 0 {
                shrink_memory(storage);
            }
            let _ = event_tx.send(SyncEvent::IssuesDeltaSynced {
                report,
                rate_limit: client.rate_limit_snapshot(),
            });
            let _ = event_tx.send(SyncEvent::SyncStateChanged {
                busy: false,
                summary: "Idle".to_string(),
            });
        }
        Err(err) => {
            handle_sync_failure(SyncLane::Issues, &err, shared, backoff, breaker, event_tx);
        }
    }
}

async fn run_issue_detail_step(
    client: &LinearClient,
    storage: &Storage,
    shared: &SyncSharedState,
    breaker: &mut EndpointCircuitBreaker<SyncLane>,
    event_tx: &mpsc::UnboundedSender<SyncEvent>,
    id_or_identifier: &str,
) {
    let now = Instant::now();
    if !breaker.should_allow(&SyncLane::IssueDetail, now) {
        return;
    }
    match client.get_issue_detail(id_or_identifier).await {
        Ok(detail) => {
            breaker.record_success(&SyncLane::IssueDetail);
            let _ = event_tx.send(save_issue_detail(storage, detail));
        }
        Err(err) => {
            let mut tmp_backoff = ErrorBackoffState::new(5_000);
            handle_sync_failure(
                SyncLane::IssueDetail,
                &err,
                shared,
                &mut tmp_backoff,
                breaker,
                event_tx,
            );
        }
    }
}

/// Caches a refreshed issue detail; `IssueDetailRefreshed` is only reported once it is saved.
fn save_issue_detail(storage: &Storage, detail: IssueDetail) -> SyncEvent {
    match storage.store_issue_detail(&detail) {
        Ok(()) => SyncEvent::IssueDetailRefreshed {
            issue_id: detail.issue.id,
            identifier: detail.issue.identifier,
            comments: detail.comments.len(),
        },
        Err(err) => {
            warn!(error = %err, "Failed to save refreshed issue detail");
            SyncEvent::SyncError {
                message: format!("Failed to save {}: {err:#}", detail.issue.identifier),
            }
        }
    }
}

/// Hands SQLite's spare page cache back to the OS after a sync wrote rows.
fn shrink_memory(storage: &Storage) {
    let storage = storage.clone();
    tokio::task::spawn_blocking(move || storage.shrink_memory());
}

fn handle_sync_failure(
    lane: SyncLane,
    err: &anyhow::Error,
    shared: &SyncSharedState,
    backoff: &mut ErrorBackoffState,
    breaker: &mut EndpointCircuitBreaker<SyncLane>,
    event_tx: &mpsc::UnboundedSender<SyncEvent>,
) {
    let now = Instant::now();
    warn!(lane = ?lane, error = %err, "Linear sync step failed");
    if is_unauthenticated_error(err) {
        shared.pause_auth(now, AUTH_PAUSE_DURATION);
    } else {
        backoff.record_transient_failure(now);
        breaker.record_failure(lane, now);
    }
    let _ = event_tx.send(SyncEvent::SyncError {
        message: format!("{err:#}"),
    });
    let _ = event_tx.send(SyncEvent::SyncStateChanged {
        busy: false,
        summary: if is_unauthenticated_error(err) {
            "Not signed in".to_string()
        } else {
            "Retrying soon".to_string()
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::seed_demo_storage;

    #[test]
    fn issue_detail_is_reported_refreshed_only_once_it_is_saved() {
        let storage = Storage::open_in_memory().unwrap();
        seed_demo_storage(&storage).unwrap();
        let detail = storage.get_issue_detail("ENG-1").unwrap().unwrap();
        let saved = save_issue_detail(&storage, detail.clone());
        assert!(
            matches!(saved, SyncEvent::IssueDetailRefreshed { .. }),
            "{saved:?}"
        );

        storage
            .pool
            .write_conn()
            .execute_batch("DROP TABLE issue_comments")
            .unwrap();
        let failed = save_issue_detail(&storage, detail);
        assert!(matches!(failed, SyncEvent::SyncError { .. }), "{failed:?}");
    }
}
