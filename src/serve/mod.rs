//! Hardened local HTTP JSON API server (`linear serve`, default `127.0.0.1:8794`)
//! powered by `axum` and [`bitefoundry_serve`].
//!
//! Endpoints:
//! - `GET  /health` (unauthenticated)
//! - `GET  /api/v1/whoami`
//! - `GET  /api/v1/teams`
//! - `GET  /api/v1/states`
//! - `GET  /api/v1/cycles`
//! - `GET  /api/v1/labels`
//! - `GET  /api/v1/rate-limit`
//! - `GET  /api/v1/issues`, `POST /api/v1/issues`, `POST /api/v1/issues/batch`
//! - `GET  /api/v1/issues/{id}`, `PATCH /api/v1/issues/{id}`
//! - `POST /api/v1/issues/{id}/comments`, `/archive`, `/unarchive`, `/reactions`
//! - `GET`/`POST /api/v1/issues/{id}/relations`, `DELETE .../relations/{relation_id}`
//! - `GET`/`POST /api/v1/issues/{id}/attachments`, `DELETE .../attachments/{attachment_id}`
//! - `GET  /api/v1/inbox`, `PATCH /api/v1/inbox/{id}`, `POST /api/v1/inbox/{id}/archive`
//! - `GET`/`POST /api/v1/projects`, `GET`/`PATCH /api/v1/projects/{id}`
//! - `GET`/`POST /api/v1/projects/{id}/updates`
//! - `GET`/`POST /api/v1/documents`, `GET`/`PATCH /api/v1/documents/{id}`
//! - `GET  /api/v1/initiatives`, `GET /api/v1/initiatives/{id}`
//! - `GET  /api/v1/views`, `GET /api/v1/views/{id}/issues`
//! - `POST /api/v1/sync`
//! - `POST /mcp` (Streamable HTTP MCP; read-only tools unless `--mcp-allow-write`)

pub mod routes_inbox;
pub mod routes_issue_extras;
pub mod routes_knowledge;
pub mod routes_projects;
pub mod routes_read;
pub mod routes_write;
pub mod types;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_v02;

use std::sync::Arc;

use anyhow::{bail, Context, Result};
use axum::{
    http::StatusCode,
    routing::{delete, get, patch, post},
    Router,
};
pub use bitefoundry_serve::{generate_session_token, ApiError, ServeAuth};
use bitefoundry_serve::{
    harden_router, mcp_router, shutdown_signal, validate_bind_and_auth, AuthConfig,
    HardenedServeConfig, RequestGuardConfig, ServeOptions as SharedServeOptions,
};
use tokio::net::TcpListener;

use crate::{
    config::DEFAULT_HTTP_PORT,
    mcp::{self, LinearMcpHandler, McpRunOptions, DEFAULT_MAX_OUTPUT_CHARS},
    service::LinearService,
};

/// Default loopback bind address for `linear serve`.
pub const DEFAULT_SERVE_HOST: &str = "127.0.0.1";
/// Default TCP port for `linear serve` (`8794`).
pub const DEFAULT_SERVE_PORT: u16 = DEFAULT_HTTP_PORT;
/// Environment variable consulted when `--token` is omitted.
pub const SERVE_TOKEN_ENV: &str = "LINEAR_SERVE_TOKEN";

/// Shared application state injected into Axum handlers.
pub struct ApiState {
    pub service: LinearService,
    pub token: Option<String>,
}

/// Request-guard policy options for [`build_router_with`].
#[derive(Debug, Clone)]
pub struct ServePolicy {
    pub allowed_hosts: Vec<String>,
    pub allow_origins: Vec<String>,
    pub enforce_host: bool,
    /// Lists and runs MCP write tools on `POST /mcp` (`--mcp-allow-write`).
    pub mcp_allow_write: bool,
    /// Character budget for `POST /mcp` tool output (`--mcp-max-output-chars`).
    pub mcp_max_output_chars: usize,
}

impl Default for ServePolicy {
    fn default() -> Self {
        Self {
            allowed_hosts: Vec::new(),
            allow_origins: Vec::new(),
            enforce_host: true,
            mcp_allow_write: false,
            mcp_max_output_chars: DEFAULT_MAX_OUTPUT_CHARS,
        }
    }
}

/// CLI launch parameters for `linear serve`.
#[derive(Debug, Clone)]
pub struct ServeRunArgs {
    pub host: String,
    pub port: u16,
    pub token: Option<String>,
    pub allow_keyless: bool,
    pub allow_origins: Vec<String>,
    pub allowed_hosts: Vec<String>,
    pub mcp_allow_write: bool,
    pub mcp_max_output_chars: usize,
}

impl Default for ServeRunArgs {
    fn default() -> Self {
        Self {
            host: DEFAULT_SERVE_HOST.to_string(),
            port: DEFAULT_SERVE_PORT,
            token: None,
            allow_keyless: false,
            allow_origins: Vec::new(),
            allowed_hosts: Vec::new(),
            mcp_allow_write: false,
            mcp_max_output_chars: DEFAULT_MAX_OUTPUT_CHARS,
        }
    }
}

/// Validates bind address, origin rules, and Bearer auth policy using `bitefoundry_serve`.
pub fn resolve_serve_config(
    host: &str,
    port: u16,
    token_flag: Option<&str>,
    token_env: Option<&str>,
    allow_keyless: bool,
    allow_origins: &[String],
) -> Result<(std::net::SocketAddr, ServeAuth)> {
    let given = [token_flag, token_env]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|t| !t.is_empty())
        .map(str::to_string);

    let shared_opts = SharedServeOptions {
        bind: host.to_string(),
        port,
        token: given,
        allow_keyless,
        allowed_origins: allow_origins.to_vec(),
        accept_x_api_key: false,
        foreign_host_status: StatusCode::FORBIDDEN,
    };
    let (addr, auth) =
        validate_bind_and_auth(&shared_opts).map_err(|err| anyhow::anyhow!("{err}"))?;
    Ok((addr, auth))
}

fn is_valid_allowed_host(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.ends_with(':')
        || trimmed.contains(['/', '@', '?', '#', '\\', ' '])
        || trimmed.bytes().any(|b| b.is_ascii_control())
    {
        return false;
    }
    if trimmed.parse::<std::net::Ipv6Addr>().is_ok() {
        return true;
    }
    url::Url::parse(&format!("http://{trimmed}")).is_ok_and(|parsed| {
        parsed.host().is_some()
            && parsed.path() == "/"
            && parsed.query().is_none()
            && parsed.fragment().is_none()
            && parsed.username().is_empty()
            && parsed.password().is_none()
    })
}

fn build_inner_router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/health", get(routes_read::health_handler))
        .route("/api/v1/whoami", get(routes_read::whoami_handler))
        .route("/api/v1/teams", get(routes_read::teams_handler))
        .route("/api/v1/states", get(routes_read::states_handler))
        .route("/api/v1/cycles", get(routes_read::cycles_handler))
        .route("/api/v1/labels", get(routes_read::labels_handler))
        .route("/api/v1/rate-limit", get(routes_read::rate_limit_handler))
        .route(
            "/api/v1/issues",
            get(routes_read::list_issues_handler).post(routes_write::create_issue_handler),
        )
        .route(
            "/api/v1/issues/{id}",
            get(routes_read::get_issue_handler).patch(routes_write::patch_issue_handler),
        )
        .route(
            "/api/v1/issues/{id}/comments",
            post(routes_write::add_comment_handler),
        )
        .route(
            "/api/v1/issues/{id}/archive",
            post(routes_write::archive_issue_handler),
        )
        .route("/api/v1/sync", post(routes_write::sync_handler))
        .merge(issue_extra_routes())
        .merge(workspace_routes())
        .with_state(state)
}

/// Relations, attachments, reactions, batch update, and unarchive under `/api/v1/issues`.
fn issue_extra_routes() -> Router<Arc<ApiState>> {
    use routes_issue_extras as extras;
    Router::new()
        .route("/api/v1/issues/batch", post(extras::batch_update_handler))
        .route(
            "/api/v1/issues/{id}/unarchive",
            post(extras::unarchive_issue_handler),
        )
        .route(
            "/api/v1/issues/{id}/relations",
            get(extras::list_relations_handler).post(extras::link_handler),
        )
        .route(
            "/api/v1/issues/{id}/relations/{relation_id}",
            delete(extras::unlink_handler),
        )
        .route(
            "/api/v1/issues/{id}/attachments",
            get(extras::list_attachments_handler).post(extras::attach_handler),
        )
        .route(
            "/api/v1/issues/{id}/attachments/{attachment_id}",
            delete(extras::remove_attachment_handler),
        )
        .route("/api/v1/issues/{id}/reactions", post(extras::react_handler))
}

/// Inbox, projects, documents, initiatives, and saved views.
fn workspace_routes() -> Router<Arc<ApiState>> {
    use routes_inbox as inbox;
    use routes_knowledge as knowledge;
    use routes_projects as projects;
    Router::new()
        .route("/api/v1/inbox", get(inbox::list_inbox_handler))
        .route(
            "/api/v1/inbox/{id}",
            patch(inbox::patch_notification_handler),
        )
        .route(
            "/api/v1/inbox/{id}/archive",
            post(inbox::archive_notification_handler),
        )
        .route(
            "/api/v1/projects",
            get(routes_read::projects_handler).post(projects::create_project_handler),
        )
        .route(
            "/api/v1/projects/{id}",
            get(projects::get_project_handler).patch(projects::patch_project_handler),
        )
        .route(
            "/api/v1/projects/{id}/updates",
            get(projects::list_project_updates_handler).post(projects::post_project_update_handler),
        )
        .route(
            "/api/v1/documents",
            get(knowledge::list_documents_handler).post(knowledge::create_document_handler),
        )
        .route(
            "/api/v1/documents/{id}",
            get(knowledge::get_document_handler).patch(knowledge::patch_document_handler),
        )
        .route("/api/v1/initiatives", get(projects::initiatives_handler))
        .route(
            "/api/v1/initiatives/{id}",
            get(projects::get_initiative_handler),
        )
        .route("/api/v1/views", get(knowledge::views_handler))
        .route(
            "/api/v1/views/{id}/issues",
            get(knowledge::view_issues_handler),
        )
}

/// Builds the hardened Axum router with default loopback-only DNS-rebinding & CSRF guards.
pub fn build_router(state: Arc<ApiState>) -> Router {
    build_router_with(state, ServePolicy::default())
}

/// Builds the hardened Axum router with explicit Host/Origin policy.
pub fn build_router_with(state: Arc<ApiState>, policy: ServePolicy) -> Router {
    let auth = match state
        .token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
    {
        Some(tok) => ServeAuth::Token(tok),
        None => ServeAuth::Keyless,
    };
    let guard = RequestGuardConfig::new(
        policy.enforce_host,
        &policy.allow_origins,
        StatusCode::FORBIDDEN,
    )
    .with_allowed_hosts(policy.allowed_hosts);
    let auth_cfg = AuthConfig::new(auth);
    let hardened_cfg = HardenedServeConfig::new(guard, auth_cfg);
    let mcp = mcp_router(
        mcp::server_config(McpRunOptions {
            read_only: !policy.mcp_allow_write,
            max_output_chars: policy.mcp_max_output_chars,
            ..McpRunOptions::default()
        }),
        Arc::new(LinearMcpHandler::new(state.service.clone())),
    );
    harden_router(build_inner_router(state).merge(mcp), &hardened_cfg)
}

/// Starts the hardened HTTP JSON API server and runs until graceful shutdown signal.
pub async fn run_http_server(service: LinearService, args: ServeRunArgs) -> Result<()> {
    for allowed in &args.allowed_hosts {
        if !is_valid_allowed_host(allowed) {
            bail!("Invalid --allowed-host {allowed:?}: expected a host name or IP address");
        }
    }

    let env_token = std::env::var(SERVE_TOKEN_ENV).ok();
    let (addr, serve_auth) = resolve_serve_config(
        &args.host,
        args.port,
        args.token.as_deref(),
        env_token.as_deref(),
        args.allow_keyless,
        &args.allow_origins,
    )
    .context("Invalid `linear serve` configuration")?;

    let mut allowed_hosts = args.allowed_hosts.clone();
    if !addr.ip().is_loopback() && !allowed_hosts.is_empty() {
        allowed_hosts.push(args.host.clone());
    }
    let policy = ServePolicy {
        enforce_host: addr.ip().is_loopback() || !args.allowed_hosts.is_empty(),
        allowed_hosts,
        allow_origins: args.allow_origins,
        mcp_allow_write: args.mcp_allow_write,
        mcp_max_output_chars: args.mcp_max_output_chars,
    };

    let mode = if service.is_demo() { "demo" } else { "live" };
    let state = Arc::new(ApiState {
        service,
        token: serve_auth.token().map(str::to_string),
    });
    let app = build_router_with(state, policy);

    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("Failed to bind HTTP API server on {addr}"))?;
    let local_addr = listener.local_addr().unwrap_or(addr);

    match &serve_auth {
        ServeAuth::Token(_) => {}
        ServeAuth::GeneratedToken(tok) => {
            eprintln!("linear HTTP API token (generated for this run): {tok}");
            eprintln!(
                "  Send as `Authorization: Bearer <token>` on /api/v1/* requests. Pass --token or set {SERVE_TOKEN_ENV} to choose your own; --allow-keyless disables auth on loopback only."
            );
        }
        ServeAuth::Keyless => {
            eprintln!(
                "Warning: --allow-keyless is enabled; any local process can call this API without a token."
            );
        }
    }
    eprintln!("linear HTTP API ({mode}) listening on http://{local_addr}");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("HTTP API server error")
}
