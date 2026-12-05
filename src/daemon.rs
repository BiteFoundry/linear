//! Thin single-instance background sync daemon wrapper over `bitefoundry-runtime::daemon`.

use std::path::Path;

use anyhow::Result;
use bitefoundry_runtime::daemon::{
    self as rt, DaemonBackend, DaemonBindOutcome, DaemonHostConfig, DaemonStartConfig,
    IpcTransportConfig, SyncStatusSnapshot, TuiConnectOptions,
};
pub use bitefoundry_runtime::daemon::{
    ensure_daemon_started_at, stop_daemon_at, try_connect_tui_at, DaemonClient, DaemonHost,
    DaemonPaths, DaemonRuntimeInfo, DaemonStatus,
};
use tokio::sync::mpsc;

use crate::{
    auth::LinearAuthManager,
    config::{self, AppConfig},
    linear::LinearClient,
    storage::Storage,
    sync::{self, FocusTarget, SyncCommand, SyncController, SyncEvent},
};

/// IPC transport settings shared across Linear daemon host and clients.
pub fn ipc_config() -> IpcTransportConfig {
    IpcTransportConfig::new("linear-cli", "linear-daemon.sock")
}

/// Default state/lock/socket paths under Linear's config directory.
pub fn current_paths() -> DaemonPaths {
    paths_in(&config::config_dir())
}

pub(crate) fn paths_in(config_dir: &Path) -> DaemonPaths {
    DaemonPaths::prefixed(config_dir, "linear")
}

/// Handle returned when a TUI client attaches to a live Linear background sync daemon.
pub struct TuiDaemonConnection {
    pub sync_ctrl: SyncController,
    pub events_rx: mpsc::UnboundedReceiver<SyncEvent>,
    pub status: DaemonStatus,
}

struct LinearDaemonBackend {
    sync_ctrl: SyncController,
    storage: Storage,
}

impl DaemonBackend<SyncCommand, FocusTarget, SyncEvent> for LinearDaemonBackend {
    fn on_command(&self, cmd: SyncCommand) -> std::result::Result<(), String> {
        if !matches!(cmd, SyncCommand::Shutdown) {
            self.sync_ctrl.request(cmd);
        }
        Ok(())
    }

    fn on_focus(&self, _client_id: Option<u64>, focus: FocusTarget) {
        self.sync_ctrl.set_focus(focus);
    }

    fn apply_event_to_status(&self, ev: &SyncEvent, status: &mut SyncStatusSnapshot) {
        match ev {
            SyncEvent::SyncStateChanged { busy, summary } => {
                status.sync_busy = *busy;
                status.sync_summary = summary.clone();
            }
            SyncEvent::WorkspaceBootstrapped { .. }
            | SyncEvent::IssuesDeltaSynced { .. }
            | SyncEvent::IssueDetailRefreshed { .. } => {
                status.last_sync_at = Some(chrono::Utc::now().to_rfc3339());
                status.last_error = None;
            }
            SyncEvent::SyncError { message } => {
                status.last_error = Some(message.clone());
            }
        }
    }

    fn on_client_attached(&self, _client_id: u64, _status: &DaemonStatus) -> Vec<SyncEvent> {
        self.sync_ctrl.notify_activity();
        Vec::new()
    }

    fn on_client_detached(&self, _client_id: u64, remaining_clients: usize) {
        if remaining_clients == 0 {
            self.sync_ctrl.set_focus(FocusTarget::default());
            let storage = self.storage.clone();
            tokio::task::spawn_blocking(move || {
                let _ = storage.shrink_memory();
            });
        }
    }

    fn on_subscriber_lagged(&self, _skipped: u64) -> Vec<SyncEvent> {
        self.sync_ctrl.request(SyncCommand::Nudge);
        Vec::new()
    }

    fn on_shutdown(&self) {
        self.sync_ctrl.request(SyncCommand::Shutdown);
    }
}

/// Queries live daemon status over IPC (cleaning up stale state files if unreachable).
pub async fn query_daemon_status() -> Result<DaemonStatus> {
    query_daemon_status_at(&current_paths()).await
}

/// Queries live daemon status at an explicit [`DaemonPaths`] directory.
pub async fn query_daemon_status_at(paths: &DaemonPaths) -> Result<DaemonStatus> {
    rt::query_daemon_status_at(paths, &ipc_config()).await
}

/// Ensures the background daemon process is running, spawning `<current_exe> daemon run` if needed.
pub async fn ensure_daemon_started() -> Result<DaemonStatus> {
    start_daemon_in(None).await
}

pub(crate) async fn start_daemon_in(config_dir: Option<&Path>) -> Result<DaemonStatus> {
    let mut start_cfg = DaemonStartConfig::new().with_expected_version(env!("CARGO_PKG_VERSION"));
    if let Some(dir) = config_dir {
        let dir = dir
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("daemon start requires a UTF-8 config directory"))?;
        start_cfg = start_cfg.with_args(["--config-dir", dir, "daemon", "run"]);
    }
    ensure_daemon_started_at(
        &paths_in(&config::resolve_config_dir(config_dir)),
        &ipc_config(),
        &start_cfg,
    )
    .await
}

/// Gracefully stops the running background daemon over IPC, if running.
pub async fn stop_daemon() -> Result<bool> {
    stop_daemon_at(&current_paths(), &ipc_config()).await
}

/// Attempts to attach a TUI session to a running daemon at the default paths.
pub async fn try_connect_tui(expected_scope: Option<&str>) -> Option<TuiDaemonConnection> {
    connect_tui_at(&current_paths(), expected_scope).await
}

/// Attempts to attach a TUI session to a running daemon at explicit `paths`.
pub async fn connect_tui_at(
    paths: &DaemonPaths,
    expected_scope: Option<&str>,
) -> Option<TuiDaemonConnection> {
    let opts = TuiConnectOptions::new()
        .with_version(env!("CARGO_PKG_VERSION"))
        .with_scope(expected_scope);
    let client =
        try_connect_tui_at::<SyncCommand, FocusTarget, SyncEvent>(paths, &ipc_config(), &opts)
            .await?;
    let channels = client.into_channels(FocusTarget::default(), |cmd| {
        !matches!(cmd, SyncCommand::Shutdown)
    });
    Some(TuiDaemonConnection {
        sync_ctrl: SyncController::from_channels(channels.focus_tx, channels.cmd_tx),
        events_rx: channels.events_rx,
        status: channels.status,
    })
}

/// Runs the background Linear sync daemon in the foreground until a `Shutdown` RPC or signal.
pub async fn run_daemon_foreground(cfg: AppConfig) -> Result<()> {
    run_daemon_in(cfg, None).await
}

pub(crate) async fn run_daemon_in(
    cfg: AppConfig,
    config_dir_override: Option<&Path>,
) -> Result<()> {
    let cfg_dir = config::resolve_config_dir(config_dir_override);
    let auth = LinearAuthManager::new_in_dir(&cfg, &cfg_dir);
    let resolved = auth.resolve_credentials().await?;
    let scope = resolved
        .credentials
        .org_name
        .clone()
        .or(resolved.credentials.viewer_id.clone());
    let storage = Storage::open(config::live_db_path(config_dir_override))?;
    let client = LinearClient::new(&cfg, auth)?;
    run_daemon_at(cfg, paths_in(&cfg_dir), client, storage, scope, true, true).await
}

/// Runs a daemon host at explicit `paths` (shared between production foreground execution and
/// integration tests).
pub async fn run_daemon_at(
    cfg: AppConfig,
    paths: DaemonPaths,
    client: LinearClient,
    storage: Storage,
    scope: Option<String>,
    run_bootstrap: bool,
    enable_signals: bool,
) -> Result<()> {
    let (event_tx, event_rx) = mpsc::unbounded_channel::<SyncEvent>();
    let backend_storage = storage.clone();
    let sync_ctrl = sync::spawn_sync_engine(cfg, client, storage, event_tx);
    if run_bootstrap {
        sync_ctrl.request(SyncCommand::BootstrapWorkspace);
        sync_ctrl.request(SyncCommand::DeltaSync);
    }

    let host_cfg = DaemonHostConfig::new(paths, ipc_config(), env!("CARGO_PKG_VERSION"))
        .with_scope(scope)
        .with_signals(enable_signals);
    let backend = LinearDaemonBackend {
        sync_ctrl: sync_ctrl.clone(),
        storage: backend_storage,
    };
    match DaemonHost::try_bind(host_cfg, backend).await? {
        DaemonBindOutcome::AlreadyRunning(_) => {
            sync_ctrl.request(SyncCommand::Shutdown);
            Ok(())
        }
        DaemonBindOutcome::Bound(host) => host.serve_with_events(event_rx).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn last_client_detach_closes_idle_readers() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path().join("linear.db")).unwrap();
        storage.count_issues().unwrap();
        assert_eq!(storage.pool.idle_reader_count(), 1);

        let (focus_tx, _focus_rx) = tokio::sync::watch::channel(FocusTarget::default());
        let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel();
        let backend = LinearDaemonBackend {
            sync_ctrl: SyncController::from_channels(focus_tx, cmd_tx),
            storage: storage.clone(),
        };
        backend.on_client_detached(1, 0);
        for _ in 0..200 {
            if storage.pool.idle_reader_count() == 0 {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("idle readers were not closed after the last client detached");
    }
}
