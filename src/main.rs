//! `linear` CLI entrypoint (Wave L-1 foundation).

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

use std::process::ExitCode;

use anyhow::Result;
use bitefoundry_runtime::{
    cli::{
        has_help_or_version_flag, needs_multi_thread_runtime, run_with_adaptive_runtime,
        try_fast_help_or_version, DEFAULT_MULTI_THREAD_CMDS,
    },
    tls::inspect_extra_cas,
};
use clap::{Parser, Subcommand};
use serde_json::json;
use tracing_subscriber::EnvFilter;

use linear_cli::{
    auth::LinearAuthManager,
    config::{self, AppConfig},
    daemon, demo,
    linear::LinearClient,
    models::classify_anyhow,
};

#[derive(Debug, Parser)]
#[command(
    name = "linear",
    version,
    about = "Fast Linear terminal client & AI agent toolkit (CLI, TUI, HTTP API, MCP)"
)]
struct Cli {
    /// Emit machine-readable JSON output (errors emit JsonErrorEnvelope on stdout + exit 1).
    #[arg(short = 'j', long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Check local configuration, TLS extra CA trust store, credentials, and daemon status.
    Doctor,
    /// Show the authenticated Linear viewer and workspace organization.
    Whoami,
    /// Load the zero-login 20-issue offline demo workspace and run a quick smoke-check.
    Demo {
        /// Optional offline FTS5 search query to test against the demo workspace.
        #[arg(short = 'q', long)]
        query: Option<String>,
    },
    /// Manage the background Linear sync daemon.
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
}

#[derive(Debug, Subcommand)]
enum DaemonAction {
    /// Start the background sync daemon if not already running.
    Start,
    /// Stop the running background sync daemon.
    Stop,
    /// Show live daemon status.
    Status,
    /// Run the background sync daemon in the foreground.
    Run,
}

fn init_tracing() {
    if std::env::var("RUST_LOG").is_ok() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(EnvFilter::from_default_env())
            .with_writer(std::io::stderr)
            .try_init();
    }
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().collect();
    if let Some(version_line) =
        try_fast_help_or_version(&raw_args, "linear", env!("CARGO_PKG_VERSION"))
    {
        println!("{version_line}");
        return ExitCode::SUCCESS;
    }

    if has_help_or_version_flag(&raw_args) {
        let _ = Cli::parse();
        return ExitCode::SUCCESS;
    }

    let cli = Cli::parse();
    init_tracing();

    let multi_thread =
        needs_multi_thread_runtime(&raw_args, &["--query", "-q"], DEFAULT_MULTI_THREAD_CMDS);
    let json_mode = cli.json;

    match run_with_adaptive_runtime(multi_thread, move || run_cli(cli)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if json_mode {
                let envelope = classify_anyhow(&err);
                println!("{}", envelope.to_json_string());
            } else {
                eprintln!("error: {err:#}");
            }
            ExitCode::from(1)
        }
    }
}

async fn run_cli(cli: Cli) -> Result<()> {
    let cfg = AppConfig::load()?;
    match cli.command {
        Some(Command::Doctor) => cmd_doctor(&cfg, cli.json).await,
        Some(Command::Whoami) => cmd_whoami(&cfg, cli.json).await,
        Some(Command::Demo { query }) => cmd_demo(query.as_deref(), cli.json),
        Some(Command::Daemon { action }) => cmd_daemon(cfg, action, cli.json).await,
        None => {
            if cli.json {
                println!(
                    "{}",
                    json!({
                        "ok": true,
                        "name": "linear",
                        "version": env!("CARGO_PKG_VERSION"),
                        "hint": "Run `linear --help`, `linear doctor`, `linear whoami`, or `linear demo`."
                    })
                );
            } else {
                println!(
                    "linear {} — run `linear --help`, `linear doctor`, `linear whoami`, or `linear demo`.",
                    env!("CARGO_PKG_VERSION")
                );
            }
            Ok(())
        }
    }
}

async fn cmd_doctor(cfg: &AppConfig, json_mode: bool) -> Result<()> {
    let auth = LinearAuthManager::new(cfg);
    let cred = auth.current_credentials().await;
    let ca_reports = inspect_extra_cas(&cfg.tls_extra_ca_config()).unwrap_or_default();
    let daemon_status = daemon::query_daemon_status().await.ok();

    let payload = json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "config_dir": config::config_dir(),
        "data_dir": config::data_dir(),
        "api_base_url": cfg.resolved_api_base_url(),
        "authenticated": cred.is_some(),
        "auth_source": cred.as_ref().map(|c| format!("{:?}", c.source)),
        "auth_kind": cred.as_ref().map(|c| format!("{:?}", c.credentials.kind)),
        "extra_ca_reports": ca_reports,
        "daemon_running": daemon_status.as_ref().is_some_and(|s| s.running),
    });

    if json_mode {
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!("linear doctor (v{})", env!("CARGO_PKG_VERSION"));
        println!("  config_dir   : {}", config::config_dir().display());
        println!("  data_dir     : {}", config::data_dir().display());
        println!("  api_base_url : {}", cfg.resolved_api_base_url());
        println!(
            "  auth         : {}",
            match cred {
                Some(c) => format!("configured ({:?} / {:?})", c.source, c.credentials.kind),
                None => "not configured (set LINEAR_API_KEY)".to_string(),
            }
        );
        println!("  extra_cas    : {} source(s)", ca_reports.len());
        println!(
            "  daemon       : {}",
            if daemon_status.as_ref().is_some_and(|s| s.running) {
                "running"
            } else {
                "stopped"
            }
        );
    }
    Ok(())
}

async fn cmd_whoami(cfg: &AppConfig, json_mode: bool) -> Result<()> {
    let auth = LinearAuthManager::new(cfg);
    let client = LinearClient::new(cfg, auth)?;
    let ctx = client.viewer_and_org().await?;
    let rate_limit = client.rate_limit_snapshot();

    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "viewer": ctx.viewer,
                "organization": ctx.organization,
                "rate_limit": rate_limit,
            }))?
        );
    } else {
        println!(
            "{} ({}) — {} [{}]",
            ctx.viewer.display_name,
            ctx.viewer.email.as_deref().unwrap_or("no email"),
            ctx.organization.name,
            ctx.organization.url_key
        );
    }
    Ok(())
}

fn cmd_demo(query: Option<&str>, json_mode: bool) -> Result<()> {
    let storage = demo::load_demo_storage()?;
    let summary = demo::demo_summary(&storage)?;
    let hits = match query {
        Some(q) if !q.trim().is_empty() => Some(storage.search_issues(q, None, 20)?),
        _ => None,
    };

    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "demo": summary,
                "search_hits": hits,
            }))?
        );
    } else {
        println!(
            "Linear Demo Workspace: {} ({})",
            summary.organization, summary.viewer
        );
        println!(
            "  teams={} states={} cycles={} projects={} issues={}",
            summary.teams,
            summary.workflow_states,
            summary.cycles,
            summary.projects,
            summary.issues
        );
        if let Some(found) = hits {
            println!("  search matches: {}", found.len());
            for hit in found {
                println!(
                    "    {} [{}] {}",
                    hit.issue.identifier, hit.issue.state_name, hit.issue.title
                );
            }
        }
    }
    Ok(())
}

async fn cmd_daemon(cfg: AppConfig, action: DaemonAction, json_mode: bool) -> Result<()> {
    match action {
        DaemonAction::Start => {
            let status = daemon::ensure_daemon_started().await?;
            print_daemon_json_or_text(&status, json_mode)?;
        }
        DaemonAction::Stop => {
            let stopped = daemon::stop_daemon().await?;
            if json_mode {
                println!("{}", json!({ "ok": true, "stopped": stopped }));
            } else if stopped {
                println!("Linear daemon stopped.");
            } else {
                println!("Linear daemon was not running.");
            }
        }
        DaemonAction::Status => {
            let status = daemon::query_daemon_status().await?;
            print_daemon_json_or_text(&status, json_mode)?;
        }
        DaemonAction::Run => {
            daemon::run_daemon_foreground(cfg).await?;
        }
    }
    Ok(())
}

fn print_daemon_json_or_text(status: &daemon::DaemonStatus, json_mode: bool) -> Result<()> {
    if json_mode {
        println!("{}", serde_json::to_string_pretty(status)?);
    } else if status.running {
        println!(
            "Linear daemon running (pid={:?}, clients={}, summary={})",
            status.pid, status.attached_clients, status.sync_summary
        );
    } else {
        println!("Linear daemon stopped.");
    }
    Ok(())
}
