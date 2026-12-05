//! CLI handlers for `login`, `logout`, `whoami`, `doctor`, `daemon`, and `update`.

use std::{
    fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result};
use bitefoundry_auth::TokenBackend;
use bitefoundry_runtime::tls::load_extra_cas_with;
use serde_json::json;

use super::{
    args::{DaemonAction, LoginArgs},
    format::{print_json, print_whoami, OutputOptions},
};
use crate::{
    auth::{
        guard_interactive_login, is_interactive_terminal, oauth::run_pkce_oauth_login,
        CredentialSource, LinearAuthManager, LinearCredentials,
    },
    config::{self, AppConfig},
    daemon,
    linear::LinearClient,
    models::{is_unauthenticated_error, CodedError},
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
            .unwrap_or_else(|| cfg.resolved_oauth_client_id());
        let http = cfg
            .tls_extra_ca_config()
            .client_builder()?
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

    // Verify the new credentials on their own, then save them once.
    let client = LinearClient::new(cfg, LinearAuthManager::candidate(cfg, creds.clone()))?;
    let viewer_ctx = client.viewer_and_org().await?;

    creds.viewer_id = Some(viewer_ctx.viewer.id.clone());
    creds.viewer_email = viewer_ctx.viewer.email.clone();
    creds.org_name = Some(viewer_ctx.organization.name.clone());
    let credential_store = match auth.save_credentials(&creds)? {
        Some(TokenBackend::Keyring) => Some("keyring"),
        Some(TokenBackend::FileFallback) => {
            let path = config::credentials_path_in(config_dir);
            eprintln!(
                "OS keyring unavailable; saved credentials to {} (mode 0600).",
                path.display()
            );
            Some("file")
        }
        None => None,
    };

    if out.json {
        print_json(&json!({
            "ok": true,
            "authenticated": true,
            "auth_kind": creds.kind,
            "credential_store": credential_store,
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

pub async fn handle_logout(
    cfg: &AppConfig,
    config_dir: &Path,
    data_dir: &Path,
    out: OutputOptions,
) -> Result<()> {
    let auth = LinearAuthManager::new_in_dir(cfg, config_dir);
    auth.clear_credentials()?;
    daemon::stop_daemon_at(&daemon::paths_in(config_dir), &daemon::ipc_config()).await?;
    let mut removed = Vec::new();
    for path in cache_files(data_dir)? {
        match fs::remove_file(&path) {
            Ok(()) => removed.push(path),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("Failed to remove cache {}", path.display()))
            }
        }
    }
    if out.json {
        print_json(&json!({
            "ok": true,
            "logged_out": true,
            "cache_removed": removed,
        }))?;
    } else {
        println!("Cleared stored Linear credentials.");
        for path in removed {
            println!("Removed cache {}", path.display());
        }
    }
    Ok(())
}

fn cache_files(data_dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(data_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(err).with_context(|| format!("Failed to read {}", data_dir.display()))
        }
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("linear-")
            && [".db", ".db-wal", ".db-shm"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
            && entry.file_type()?.is_file()
        {
            paths.push(entry.path());
        }
    }
    paths.sort_unstable();
    Ok(paths)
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
    let mut warnings = Vec::new();
    let cred = match auth.resolve_credentials().await {
        Ok(cred) => Some(cred),
        Err(err) => {
            if !is_unauthenticated_error(&err) {
                warnings.push(format!("credentials could not be read: {err:#}"));
            }
            None
        }
    };
    let tls = cfg.tls_extra_ca_config();
    let ca_reports = load_extra_cas_with(&tls.sources(), |name| tls.lookup(name))?.reports;
    let daemon_status = match daemon::query_daemon_status_at(&daemon::paths_in(config_dir)).await {
        Ok(status) => Some(status),
        Err(err) => {
            warnings.push(format!("daemon status could not be read: {err:#}"));
            None
        }
    };
    let credentials_path = config::credentials_path_in(config_dir);
    let default_cache = config::db_path_in(data_dir, None);
    let cache_path = if default_cache.is_file() {
        default_cache
    } else {
        cache_files(data_dir)?
            .into_iter()
            .find(|path| path.extension().is_some_and(|ext| ext == "db"))
            .unwrap_or(default_cache)
    };
    let auth_source = if demo {
        Some("Demo")
    } else {
        cred.as_ref().map(|c| c.source.label())
    };
    let db_on_network_fs = bitefoundry_sqlite::is_network_filesystem(&cache_path);
    let db_exists = cache_path.is_file();
    let cache_probe = rusqlite::Connection::open_with_flags(
        &cache_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .and_then(|conn| conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(())));

    let mut payload = json!({
        "ok": !db_exists || cache_probe.is_ok(),
        "version": env!("CARGO_PKG_VERSION"),
        "demo": demo,
        "config_dir": config_dir,
        "data_dir": data_dir,
        "cache_path": cache_path,
        "db_exists": db_exists,
        "db_on_network_fs": db_on_network_fs,
        "db_readable": cache_probe.is_ok(),
        "db_error": cache_probe.as_ref().err().filter(|_| db_exists).map(ToString::to_string),
        "api_base_url": cfg.resolved_api_base_url(),
        "default_http_port": config::DEFAULT_HTTP_PORT,
        "authenticated": demo || cred.is_some(),
        "auth_source": auth_source,
        "auth_kind": cred.as_ref().map(|c| format!("{:?}", c.credentials.kind)),
        "extra_ca_reports": ca_reports,
        "daemon_running": daemon_status.as_ref().is_some_and(|s| s.running),
    });
    if auth_source == Some("CredentialsFile") {
        payload["credentials_path"] = json!(credentials_path);
    }
    if !warnings.is_empty() {
        payload["warnings"] = json!(warnings);
    }

    if out.json {
        print_json(&payload)?;
    } else {
        println!("linear doctor (v{})", env!("CARGO_PKG_VERSION"));
        println!("  config_dir   : {}", config_dir.display());
        println!("  data_dir     : {}", data_dir.display());
        let cache_status = match cache_probe {
            Ok(()) => "readable".to_string(),
            Err(err) => format!("unreadable: {err}"),
        };
        let metadata = fs::metadata(&cache_path);
        if let Ok(metadata) = metadata {
            let bytes = metadata.len();
            let size = if bytes < 1024 {
                format!("{bytes} B")
            } else if bytes < 1024 * 1024 {
                format!("{:.1} KiB", bytes as f64 / 1024.0)
            } else {
                format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
            };
            println!(
                "  cache        : {} ({size}, {cache_status})",
                cache_path.display()
            );
        } else if metadata.is_err_and(|err| err.kind() == io::ErrorKind::NotFound) {
            println!("  cache        : not created yet");
        } else {
            println!("  cache        : {} ({cache_status})", cache_path.display());
        }
        println!("  db_on_network_fs: {db_on_network_fs}");
        if db_on_network_fs {
            println!("  journal mode : DELETE for safe SQLite access on network filesystems");
        }
        println!("  api_base_url : {}", cfg.resolved_api_base_url());
        println!("  http_port    : {}", config::DEFAULT_HTTP_PORT);
        println!(
            "  auth         : {}",
            if demo {
                "demo mode (offline fixture)".to_string()
            } else {
                match cred {
                    Some(c) => {
                        let source = match c.source {
                            CredentialSource::TokenStore {
                                backend: Some(TokenBackend::Keyring),
                            } => "OS keyring".to_string(),
                            CredentialSource::TokenStore {
                                backend: Some(TokenBackend::FileFallback),
                            } => {
                                format!("credentials file {}, 0600", credentials_path.display())
                            }
                            _ => c.source.label().to_string(),
                        };
                        format!("configured ({source} / {:?})", c.credentials.kind)
                    }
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
        for warning in &warnings {
            println!("  warning      : {warning}");
        }
    }
    Ok(())
}

pub async fn handle_daemon(
    cfg: AppConfig,
    action: DaemonAction,
    config_dir: Option<&Path>,
    out: OutputOptions,
) -> Result<()> {
    let paths = daemon::paths_in(&config::resolve_config_dir(config_dir));
    match action {
        DaemonAction::Start => {
            let status = daemon::start_daemon_in(config_dir).await?;
            print_daemon_status(&status, out)?;
        }
        DaemonAction::Stop => {
            let stopped = daemon::stop_daemon_at(&paths, &daemon::ipc_config()).await?;
            if out.json {
                print_json(&json!({ "ok": true, "stopped": stopped }))?;
            } else if stopped {
                println!("Linear daemon stopped.");
            } else {
                println!("Linear daemon was not running.");
            }
        }
        DaemonAction::Status => {
            let status = daemon::query_daemon_status_at(&paths).await?;
            print_daemon_status(&status, out)?;
        }
        DaemonAction::Run => {
            daemon::run_daemon_in(cfg, config_dir).await?;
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
