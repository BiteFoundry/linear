//! Interactive 60fps Linear TUI entrypoint and resilient event-loop orchestration.
//!
//! Guarantees:
//! - **QA #4**: `open_resilient_terminal` (`SafeCursorBackend`) never crashes on DSR-silent PTYs.
//! - **QA #5**: Non-TTY unauthenticated `linear` fails fast with `"not_authenticated"`.
//! - **QA #6**: Unauthenticated or idle TUI has `has_active_spinner == false` and
//!   `next_loop_deadline == None` (0.0% idle CPU, 0 bytes rendered).

pub mod effects;
mod effects_v03;
mod effects_v04;
pub mod input;
mod login;
pub mod runner;
mod spawn;
mod spawn_v03;
mod spawn_v04;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use serde_json::json;

use crate::{
    auth::{is_interactive_terminal, LinearAuthManager},
    config::{self, AppConfig},
    models::CodedError,
    service::LinearService,
    ui::TuiState,
};

/// Launch configuration passed from CLI dispatch into [`run_tui`].
#[derive(Debug, Clone)]
pub struct TuiLaunchOptions {
    pub config: AppConfig,
    pub config_dir_override: Option<PathBuf>,
    pub demo: bool,
    pub json_mode: bool,
    pub no_color: bool,
    pub no_nerd_fonts: bool,
    pub theme_override: Option<String>,
}

/// Launches the Linear TUI (or fails fast in non-TTY / `--json` unauthenticated invocations).
pub async fn run_tui(opts: TuiLaunchOptions) -> Result<()> {
    let is_tty = is_interactive_terminal();
    let cfg_dir = config::resolve_config_dir(opts.config_dir_override.as_deref());

    if opts.json_mode {
        if opts.demo {
            let svc = LinearService::demo()?;
            let summary = crate::demo::demo_summary(svc.storage())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "ok": true,
                    "name": "linear",
                    "version": env!("CARGO_PKG_VERSION"),
                    "demo": true,
                    "tui": "ready",
                    "issues": summary.issues,
                    "teams": summary.teams,
                }))?
            );
            return Ok(());
        }
        let auth = LinearAuthManager::new_in_dir(&opts.config, &cfg_dir);
        let _ = auth.resolve_credentials().await?;
        return Err(CodedError::invalid_argument(
            "Interactive TUI cannot run in --json mode. Use a subcommand like `linear issues list --json`.",
        )
        .into());
    }

    if !is_tty {
        if !opts.demo {
            let auth = LinearAuthManager::new_in_dir(&opts.config, &cfg_dir);
            let _ = auth.resolve_credentials().await?;
        }
        return Err(CodedError::invalid_argument(
            "Interactive TUI requires an interactive TTY. Run a subcommand such as `linear issues list` or `linear --help`.",
        )
        .into());
    }

    let theme_id = opts.theme_override.as_deref().unwrap_or(&opts.config.theme);

    let (service, state) = bootstrap_tui(&opts, &cfg_dir, theme_id).await?;
    runner::run_event_loop(
        state,
        service,
        opts.config,
        cfg_dir,
        opts.config_dir_override,
    )
    .await
}

async fn bootstrap_tui(
    opts: &TuiLaunchOptions,
    cfg_dir: &std::path::Path,
    theme_id: &str,
) -> Result<(Option<Arc<LinearService>>, TuiState)> {
    if opts.demo {
        let svc = Arc::new(LinearService::demo()?);
        let mut state = TuiState::new_demo(theme_id, opts.no_color, opts.no_nerd_fonts);
        state.view_pref_storage = Some(svc.storage().clone());
        state.push_effect(crate::ui::UiEffect::CurrentBranchIssue { quiet: true });
        return Ok((Some(svc), state));
    }

    let auth = LinearAuthManager::new_in_dir(&opts.config, cfg_dir);
    let has_creds = auth.current_credentials().await.is_some();
    if !has_creds {
        let state =
            TuiState::new_unauthenticated(theme_id, opts.no_color, opts.no_nerd_fonts, false);
        return Ok((None, state));
    }

    let svc = Arc::new(LinearService::live(
        opts.config.clone(),
        opts.config_dir_override.as_deref(),
    )?);
    let mut state =
        TuiState::new_unauthenticated(theme_id, opts.no_color, opts.no_nerd_fonts, false);
    let viewer = svc.whoami().await.ok();
    state.load_from_storage(&svc, viewer);
    let issue_cursor = svc
        .storage()
        .get_sync_cursor(crate::sync::ISSUES_UPDATED_AT_CURSOR_KEY)?;
    if issue_cursor.is_none()
        || state.issues.is_empty()
        || state.users.iter().all(|u| u.url.is_none())
    {
        state.syncing = true;
        state.push_effect(crate::ui::UiEffect::SyncWorkspace { open_branch: true });
    } else {
        state.push_effect(crate::ui::UiEffect::CurrentBranchIssue { quiet: true });
    }
    Ok((Some(svc), state))
}
