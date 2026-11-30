//! CLI handlers for `login`, `logout`, `whoami`, `doctor`, `daemon`, and `update`.

use std::{
    io::{self, BufRead, Write},
    path::Path,
    time::Duration,
};

use anyhow::{Context, Result};
use bitefoundry_runtime::tls::{client_builder, inspect_extra_cas};
use serde_json::json;

use super::{
    args::{DaemonAction, LoginArgs},
    format::{print_json, print_whoami, OutputOptions},
};
use crate::{
    auth::{
        guard_interactive_login, is_interactive_terminal, oauth::run_pkce_oauth_login,
        LinearAuthManager, LinearCredentials,
    },
    config::{self, AppConfig},
    daemon,
    linear::LinearClient,
    models::CodedError,
    service::LinearService,
    updater,
};

const OAUTH_TIMEOUT: Duration = Duration::from_secs(180);

pub async fn handle_login(
    cfg: &AppConfig,
    config_dir: &Path,
    args: LoginArgs,
    out: OutputOptions,
) -> Result<()> {
    let auth = LinearAuthManager::new_in_dir(cfg, config_dir);
    let is_tty = is_interactive_terminal();

    let mut creds = if args.oauth {
        guard_interactive_login(is_tty, false, out.json)?;
        let client_id = args
            .client_id
            .or_else(|| cfg.resolved_oauth_client_id())
            .ok_or_else(|| {
                CodedError::invalid_argument(
                    "OAuth login requires --client-id or LINEAR_OAUTH_CLIENT_ID.",
                )
            })?;
        let http = client_builder(&cfg.tls_extra_ca_config())?
            .timeout(Duration::from_secs(30))
            .build()
            .context("Failed to construct OAuth HTTP client")?;
        run_pkce_oauth_login(&http, &client_id, None, OAUTH_TIMEOUT, is_tty, out.json).await?
    } else if let Some(key) = args.api_key {
        if key.trim().is_empty() {
            return Err(CodedError::invalid_argument("--api-key must not be empty").into());
        }
        LinearCredentials::personal_api_key(key)
    } else if args.api_key_stdin {
        let mut line = String::new();
        io::stdin()
            .lock()
            .read_line(&mut line)
            .context("Failed to read Linear API key from stdin")?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Err(CodedError::invalid_argument(
                "Received empty API key on stdin (--api-key-stdin)",
            )
            .into());
        }
        LinearCredentials::personal_api_key(trimmed)
    } else {
        guard_interactive_login(is_tty, false, out.json)?;
        eprint!("Paste your Linear Personal API Key (lin_api_...): ");
        io::stderr().flush().ok();
        let mut line = String::new();
        io::stdin()
            .lock()
            .read_line(&mut line)
            .context("Failed to read API key from terminal")?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Err(CodedError::not_authenticated("No API key provided.").into());
        }
        LinearCredentials::personal_api_key(trimmed)
    };

    let verify_auth = auth.clone().with_api_key_override(match creds.kind {
        crate::auth::LinearAuthKind::PersonalApiKey => Some(creds.token.clone()),
        crate::auth::LinearAuthKind::OAuthBearer => None,
    });
    if creds.kind == crate::auth::LinearAuthKind::OAuthBearer {
        auth.save_credentials(&creds)?;
    }
    let client = LinearClient::new(cfg, verify_auth)?;
    let viewer_ctx = client.viewer_and_org().await?;

    creds.viewer_id = Some(viewer_ctx.viewer.id.clone());
    creds.viewer_email = viewer_ctx.viewer.email.clone();
    creds.org_name = Some(viewer_ctx.organization.name.clone());
    auth.save_credentials(&creds)?;

    if out.json {
        print_json(&json!({
            "ok": true,
            "authenticated": true,
            "auth_kind": creds.kind,
            "viewer": viewer_ctx.viewer,
            "organization": viewer_ctx.organization,
        }))?;
    } else {
        println!(
            "Signed in to Linear as {} ({}) — {} [{}]",
            viewer_ctx.viewer.display_name,
            viewer_ctx.viewer.email.as_deref().unwrap_or("no email"),
            viewer_ctx.organization.name,
            viewer_ctx.organization.url_key,
        );
    }
    Ok(())
}

pub fn handle_logout(cfg: &AppConfig, config_dir: &Path, out: OutputOptions) -> Result<()> {
    let auth = LinearAuthManager::new_in_dir(cfg, config_dir);
    auth.clear_credentials()?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "logged_out": true,
        }))?;
    } else {
        println!("Cleared stored Linear credentials.");
    }
    Ok(())
}

pub async fn handle_whoami(service: &LinearService, out: OutputOptions) -> Result<()> {
    let ctx = service.whoami().await?;
    let rate_limit = service.rate_limit_status();
    if out.json {
        print_json(&json!({
            "ok": true,
            "demo": service.is_demo(),
            "viewer": ctx.viewer,
            "organization": ctx.organization,
            "rate_limit": rate_limit,
        }))?;
    } else {
        print_whoami(&ctx, &rate_limit);
    }
    Ok(())
}

pub async fn handle_doctor(
    cfg: &AppConfig,
    config_dir: &Path,
    data_dir: &Path,
    demo: bool,
    out: OutputOptions,
) -> Result<()> {
    let auth = LinearAuthManager::new_in_dir(cfg, config_dir);
    let cred = auth.current_credentials().await;
    let ca_reports = inspect_extra_cas(&cfg.tls_extra_ca_config()).unwrap_or_default();
    let daemon_status = daemon::query_daemon_status().await.ok();

    let payload = json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "demo": demo,
        "config_dir": config_dir,
        "data_dir": data_dir,
        "api_base_url": cfg.resolved_api_base_url(),
        "default_http_port": config::DEFAULT_HTTP_PORT,
        "authenticated": demo || cred.is_some(),
        "auth_source": if demo { Some("Demo".to_string()) } else { cred.as_ref().map(|c| format!("{:?}", c.source)) },
        "auth_kind": cred.as_ref().map(|c| format!("{:?}", c.credentials.kind)),
        "extra_ca_reports": ca_reports,
        "daemon_running": daemon_status.as_ref().is_some_and(|s| s.running),
    });

    if out.json {
        print_json(&payload)?;
    } else {
        println!("linear doctor (v{})", env!("CARGO_PKG_VERSION"));
        println!("  config_dir   : {}", config_dir.display());
        println!("  data_dir     : {}", data_dir.display());
        println!("  api_base_url : {}", cfg.resolved_api_base_url());
        println!("  http_port    : {}", config::DEFAULT_HTTP_PORT);
        println!(
            "  auth         : {}",
            if demo {
                "demo mode (offline fixture)".to_string()
            } else {
                match cred {
                    Some(c) => format!("configured ({:?} / {:?})", c.source, c.credentials.kind),
                    None => "not configured (set LINEAR_API_KEY or run `linear login`)".to_string(),
                }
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

pub async fn handle_daemon(cfg: AppConfig, action: DaemonAction, out: OutputOptions) -> Result<()> {
    match action {
        DaemonAction::Start => {
            let status = daemon::ensure_daemon_started().await?;
            print_daemon_status(&status, out)?;
        }
        DaemonAction::Stop => {
            let stopped = daemon::stop_daemon().await?;
            if out.json {
                print_json(&json!({ "ok": true, "stopped": stopped }))?;
            } else if stopped {
                println!("Linear daemon stopped.");
            } else {
                println!("Linear daemon was not running.");
            }
        }
        DaemonAction::Status => {
            let status = daemon::query_daemon_status().await?;
            print_daemon_status(&status, out)?;
        }
        DaemonAction::Run => {
            daemon::run_daemon_foreground(cfg).await?;
        }
    }
    Ok(())
}

pub async fn handle_update(
    cfg: &AppConfig,
    check: bool,
    force: bool,
    out: OutputOptions,
) -> Result<()> {
    updater::cleanup_stale_old_binary();
    let res = updater::check_or_apply_update(cfg, check, force).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "current_version": res.current_version,
            "latest_version": res.latest_version,
            "update_available": res.update_available,
            "updated": res.updated,
            "asset_name": res.asset_name,
            "release_url": res.release_url,
        }))?;
    } else if res.updated {
        println!(
            "Updated linear from v{} to v{} ({}).",
            res.current_version,
            res.latest_version,
            res.asset_name.as_deref().unwrap_or("binary")
        );
    } else if res.update_available {
        println!(
            "Update available: v{} -> v{} ({}). Run `linear update` to install.",
            res.current_version, res.latest_version, res.release_url
        );
    } else {
        println!("linear v{} is already up to date.", res.current_version);
    }
    Ok(())
}

fn print_daemon_status(status: &daemon::DaemonStatus, out: OutputOptions) -> Result<()> {
    if out.json {
        print_json(status)?;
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
