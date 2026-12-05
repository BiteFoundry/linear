//! Linear authentication manager backed by `bitefoundry-auth`.
//!
//! Enforces Linear's critical header rule:
//! - Personal API keys (`lin_api_...` or `LinearAuthKind::PersonalApiKey`) are sent as raw
//!   `Authorization: lin_api_...` (NEVER with a `"Bearer "` prefix, which Linear rejects with 401).
//! - OAuth 2.0 access tokens (`LinearAuthKind::OAuthBearer`) are sent as
//!   `Authorization: Bearer <token>`.

pub mod oauth;
#[cfg(test)]
mod tests;

use std::{fmt, io::IsTerminal, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use bitefoundry_auth::{
    ExternalTokenBroker, ExternalTokenConfig, KeyringStoreConfig, KeyringTokenStore,
    MemoryTokenStore, TokenBackend, TokenStore,
};
use serde::{Deserialize, Serialize};

use crate::{
    config::{AppConfig, LinearTlsConfig},
    models::CodedError,
};

/// OS keyring service name for BiteFoundry Linear credentials.
pub const KEYRING_SERVICE: &str = "bitefoundry-linear";
/// Environment variable that disables OS keyring access and uses the `0600` file fallback.
pub const DISABLE_KEYRING_ENV: &str = "LINEAR_DISABLE_KEYRING";
/// Standard Linear Personal API key environment variable.
pub const API_KEY_ENV: &str = "LINEAR_API_KEY";
/// Linear Personal API key prefix.
pub const PERSONAL_API_KEY_PREFIX: &str = "lin_api_";
/// Stored OAuth access tokens are renewed once they are this close to expiring.
const OAUTH_REFRESH_LEEWAY_SECS: i64 = 300;

/// Authentication credential kind determining how the `Authorization` header is formatted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinearAuthKind {
    PersonalApiKey,
    OAuthBearer,
}

/// Stored Linear credentials with redacted `Debug` formatting.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearCredentials {
    pub token: String,
    pub kind: LinearAuthKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// OAuth client the token pair was issued to; required to refresh it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer_email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org_name: Option<String>,
}

impl fmt::Debug for LinearCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinearCredentials")
            .field("token", &"[REDACTED]")
            .field("kind", &self.kind)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at", &self.expires_at)
            .field("oauth_client_id", &self.oauth_client_id)
            .field("viewer_id", &self.viewer_id)
            .field("viewer_email", &self.viewer_email)
            .field("org_name", &self.org_name)
            .finish()
    }
}

impl LinearCredentials {
    /// Creates credentials for a Linear Personal API key (`lin_api_...`).
    pub fn personal_api_key(token: impl Into<String>) -> Self {
        Self {
            token: normalize_raw_token(&token.into()),
            kind: LinearAuthKind::PersonalApiKey,
            refresh_token: None,
            expires_at: None,
            oauth_client_id: None,
            viewer_id: None,
            viewer_email: None,
            org_name: None,
        }
    }

    /// Creates credentials for an OAuth 2.0 Bearer token.
    pub fn oauth_bearer(
        token: impl Into<String>,
        refresh_token: Option<String>,
        expires_at: Option<i64>,
    ) -> Self {
        let normalized = normalize_raw_token(&token.into());
        let kind = classify_token_kind(&normalized, LinearAuthKind::OAuthBearer);
        Self {
            token: normalized,
            kind,
            refresh_token,
            expires_at,
            oauth_client_id: None,
            viewer_id: None,
            viewer_email: None,
            org_name: None,
        }
    }

    /// Records the OAuth client the token pair was issued to, enabling automatic refresh.
    pub fn with_oauth_client_id(mut self, client_id: impl Into<String>) -> Self {
        self.oauth_client_id = Some(client_id.into());
        self
    }

    /// Returns `(client_id, refresh_token)` when these OAuth credentials should be renewed now.
    fn due_refresh_grant(&self, now_unix: i64) -> Option<(&str, &str)> {
        if self.kind != LinearAuthKind::OAuthBearer
            || self.expires_at? > now_unix.saturating_add(OAUTH_REFRESH_LEEWAY_SECS)
        {
            return None;
        }
        Some((
            self.oauth_client_id.as_deref()?,
            self.refresh_token.as_deref()?,
        ))
    }

    /// Formats the exact HTTP `Authorization` header value required by Linear.
    ///
    /// - Personal API keys (`lin_api_...` or `LinearAuthKind::PersonalApiKey`) MUST be sent raw
    ///   without a `"Bearer "` prefix (Linear returns 401 if `"Bearer "` is prepended).
    /// - OAuth tokens (`LinearAuthKind::OAuthBearer`) MUST be sent as `"Bearer <token>"`.
    pub fn authorization_header(&self) -> String {
        let clean = normalize_raw_token(&self.token);
        if clean.starts_with(PERSONAL_API_KEY_PREFIX) || self.kind == LinearAuthKind::PersonalApiKey
        {
            clean
        } else {
            format!("Bearer {clean}")
        }
    }
}

/// Origin of a resolved [`LinearCredentials`] record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialSource {
    EnvApiKey,
    ExternalBroker,
    TokenStore { backend: Option<TokenBackend> },
}

impl CredentialSource {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::EnvApiKey => "EnvApiKey",
            Self::ExternalBroker => "ExternalBroker",
            Self::TokenStore {
                backend: Some(TokenBackend::Keyring),
            } => "OsKeyring",
            Self::TokenStore {
                backend: Some(TokenBackend::FileFallback),
            } => "CredentialsFile",
            Self::TokenStore { backend: None } => "TokenStore",
        }
    }
}

/// Resolved credentials paired with the source that supplied them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedCredentials {
    pub credentials: LinearCredentials,
    pub source: CredentialSource,
}

/// Linear authentication coordinator combining `LINEAR_API_KEY`, `ExternalTokenBroker`, and
/// `KeyringTokenStore`.
#[derive(Clone)]
pub struct LinearAuthManager {
    store: Arc<dyn TokenStore<LinearCredentials>>,
    broker: ExternalTokenBroker,
    api_key_override: Option<String>,
    use_process_env: bool,
    tls: LinearTlsConfig,
    oauth_token_url: String,
    refresh_lock: Arc<tokio::sync::Mutex<()>>,
}

impl LinearAuthManager {
    /// Creates an auth manager backed by the OS keyring (`bitefoundry-linear`) with `0600`
    /// fallback and the standard `LINEAR_*` external token broker.
    pub fn new(cfg: &AppConfig) -> Self {
        Self::new_in_dir(cfg, &crate::config::config_dir())
    }

    /// Creates an auth manager storing fallback credentials inside an explicit `config_dir`.
    pub fn new_in_dir(cfg: &AppConfig, config_dir: &std::path::Path) -> Self {
        let store_cfg = KeyringStoreConfig::new(
            KEYRING_SERVICE,
            crate::config::credentials_path_in(config_dir),
        )
        .with_disable_keyring_env(DISABLE_KEYRING_ENV);
        let store: Arc<dyn TokenStore<LinearCredentials>> =
            Arc::new(KeyringTokenStore::<LinearCredentials>::new(store_cfg));
        let broker = ExternalTokenBroker::new(ExternalTokenConfig::from_prefix("LINEAR"))
            .with_token_file_override(cfg.token_file.clone())
            .with_refresh_cmd_override(cfg.token_refresh_cmd.clone());
        Self {
            tls: cfg.tls_extra_ca_config(),
            ..Self::with_store(store, broker, true)
        }
    }

    /// Creates an isolated auth manager with a custom [`TokenStore`] (ideal for tests).
    pub fn with_store(
        store: Arc<dyn TokenStore<LinearCredentials>>,
        broker: ExternalTokenBroker,
        use_process_env: bool,
    ) -> Self {
        Self {
            store,
            broker,
            api_key_override: None,
            use_process_env,
            tls: AppConfig::default().tls_extra_ca_config(),
            oauth_token_url: oauth::LINEAR_OAUTH_TOKEN_URL.to_string(),
            refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    /// An auth manager that only knows `creds`: not `LINEAR_API_KEY`, a token file or refresh
    /// command, or the stored token. `login` verifies new credentials with it before saving them.
    pub fn candidate(cfg: &AppConfig, creds: LinearCredentials) -> Self {
        let store = Arc::new(MemoryTokenStore::with_value(creds));
        // Even without the process environment the broker reads `<PREFIX>_TOKEN_FILE`, so it
        // gets a prefix nothing sets.
        let broker =
            ExternalTokenBroker::new(ExternalTokenConfig::from_prefix("LINEAR_LOGIN_CANDIDATE"));
        Self {
            tls: cfg.tls_extra_ca_config(),
            ..Self::with_store(store, broker, false)
        }
    }

    /// Overrides the OAuth token endpoint used to refresh stored credentials (tests, proxies).
    pub fn with_oauth_token_url(mut self, token_url: impl Into<String>) -> Self {
        self.oauth_token_url = token_url.into();
        self
    }

    /// Sets an explicit API key override (takes highest precedence over env/broker/store).
    pub fn with_api_key_override(mut self, api_key: Option<String>) -> Self {
        self.api_key_override = api_key
            .map(|s| normalize_raw_token(&s))
            .filter(|s| !s.is_empty());
        self
    }

    /// Resolves credentials in strict priority order:
    /// 1. Explicit override / `LINEAR_API_KEY`
    /// 2. `ExternalTokenBroker` (`LINEAR_ACCESS_TOKEN`, `LINEAR_TOKEN_FILE`, `LINEAR_TOKEN_REFRESH_CMD`)
    /// 3. `KeyringTokenStore` (`bitefoundry-linear`); OAuth tokens close to expiry are refreshed
    ///    and the rotated pair is saved back
    ///
    /// Returns [`CodedError::NotAuthenticated`] when no credentials are available.
    pub async fn resolve_credentials(&self) -> Result<ResolvedCredentials> {
        if let Some(ref key) = self.api_key_override {
            return Ok(ResolvedCredentials {
                credentials: LinearCredentials::personal_api_key(key.clone()),
                source: CredentialSource::EnvApiKey,
            });
        }

        if self.use_process_env {
            if let Ok(raw) = std::env::var(API_KEY_ENV) {
                let clean = normalize_raw_token(&raw);
                if !clean.is_empty() {
                    return Ok(ResolvedCredentials {
                        credentials: LinearCredentials::personal_api_key(clean),
                        source: CredentialSource::EnvApiKey,
                    });
                }
            }

            if let Some(ext) = self.resolve_external_broker().await? {
                return Ok(ResolvedCredentials {
                    credentials: ext,
                    source: CredentialSource::ExternalBroker,
                });
            }
        } else if let Some(ext) = self.resolve_external_broker_without_env().await? {
            return Ok(ResolvedCredentials {
                credentials: ext,
                source: CredentialSource::ExternalBroker,
            });
        }

        if let Some(stored) = self
            .store
            .load_with_backend()?
            .filter(|(creds, _)| !creds.token.trim().is_empty())
        {
            let (credentials, backend) = self.refresh_stored_if_due(stored).await?;
            return Ok(ResolvedCredentials {
                credentials,
                source: CredentialSource::TokenStore { backend },
            });
        }

        Err(CodedError::not_authenticated(
            "Not authenticated with Linear. Set LINEAR_API_KEY or run `linear login`.",
        )
        .into())
    }

    /// Returns the resolved credentials if available, or `None` when unauthenticated.
    pub async fn current_credentials(&self) -> Option<ResolvedCredentials> {
        self.resolve_credentials().await.ok()
    }

    /// Persists credentials and reports the backend used, if the store provides one.
    pub fn save_credentials(&self, creds: &LinearCredentials) -> Result<Option<TokenBackend>> {
        if creds.token.trim().is_empty() {
            return Err(CodedError::invalid_argument("Linear token must not be empty").into());
        }
        self.store.save_reporting_backend(creds)
    }

    /// Clears persisted credentials from the token store.
    pub fn clear_credentials(&self) -> Result<()> {
        self.store.clear()
    }

    /// Renews stored OAuth credentials that are about to expire and persists the rotated pair.
    async fn refresh_stored_if_due(
        &self,
        stored: (LinearCredentials, Option<TokenBackend>),
    ) -> Result<(LinearCredentials, Option<TokenBackend>)> {
        let now = chrono::Utc::now().timestamp();
        if stored.0.due_refresh_grant(now).is_none() {
            return Ok(stored);
        }

        let _guard = self.refresh_lock.lock().await;
        // A concurrent request may have refreshed while this one waited for the lock.
        let (current, backend) = self.store.load_with_backend()?.unwrap_or(stored);
        let Some((client_id, refresh_token)) = current.due_refresh_grant(now) else {
            return Ok((current, backend));
        };

        let http = self
            .tls
            .client_builder()?
            .timeout(Duration::from_secs(30))
            .build()
            .context("Failed to construct OAuth HTTP client")?;
        match oauth::refresh_access_token(&http, &self.oauth_token_url, client_id, refresh_token)
            .await
        {
            Ok(mut refreshed) => {
                if refreshed.refresh_token.is_none() {
                    refreshed.refresh_token.clone_from(&current.refresh_token);
                }
                refreshed.viewer_id.clone_from(&current.viewer_id);
                refreshed.viewer_email.clone_from(&current.viewer_email);
                refreshed.org_name.clone_from(&current.org_name);
                let backend = self.store.save_reporting_backend(&refreshed)?;
                Ok((refreshed, backend))
            }
            // The access token still works for a few minutes: keep going and retry next call.
            Err(err) if current.expires_at.is_some_and(|at| at > now) => {
                tracing::warn!(error = %err, "Linear OAuth token refresh failed; using current token");
                Ok((current, backend))
            }
            Err(err) => Err(err),
        }
    }

    async fn resolve_external_broker(&self) -> Result<Option<LinearCredentials>> {
        if let Some(tok) = self.broker.load_configured()? {
            let final_tok = if tok.is_expired_within(Duration::from_secs(60))
                && self.broker.has_refresh_cmd()
            {
                self.broker.refresh_via_command(Some(&tok), true).await?
            } else {
                tok
            };
            return Ok(Some(external_to_linear_creds(&final_tok)));
        }

        if self.broker.has_refresh_cmd() {
            let refreshed = self.broker.refresh_via_command(None, false).await?;
            return Ok(Some(external_to_linear_creds(&refreshed)));
        }

        Ok(None)
    }

    async fn resolve_external_broker_without_env(&self) -> Result<Option<LinearCredentials>> {
        if let Some(path) = self.broker.resolved_token_file() {
            let tok = self.broker.load_token_file(&path)?;
            return Ok(Some(external_to_linear_creds(&tok)));
        }
        Ok(None)
    }
}

/// Guards interactive login flows so non-TTY or `--json` invocations fail fast with
/// `not_authenticated` instead of opening a browser or blocking on stdin prompts.
pub fn guard_interactive_login(
    is_tty: bool,
    has_explicit_key: bool,
    json_mode: bool,
) -> Result<()> {
    if has_explicit_key {
        return Ok(());
    }
    if !is_tty || json_mode {
        return Err(CodedError::not_authenticated(
            "Interactive login is disabled in non-TTY or --json mode. Supply LINEAR_API_KEY, --api-key, or --api-key-stdin.",
        )
        .into());
    }
    Ok(())
}

/// Convenience helper checking live process stdin/stdout TTY status for login flows.
pub fn is_interactive_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

fn external_to_linear_creds(
    resolved: &bitefoundry_auth::ResolvedExternalToken,
) -> LinearCredentials {
    let token = normalize_raw_token(&resolved.access_token);
    let kind = classify_token_kind(&token, LinearAuthKind::OAuthBearer);
    LinearCredentials {
        token,
        kind,
        refresh_token: resolved.refresh_token.clone(),
        expires_at: resolved.expires_at_unix,
        oauth_client_id: None,
        viewer_id: None,
        viewer_email: None,
        org_name: None,
    }
}

fn classify_token_kind(token: &str, default_kind: LinearAuthKind) -> LinearAuthKind {
    if token.starts_with(PERSONAL_API_KEY_PREFIX) {
        LinearAuthKind::PersonalApiKey
    } else {
        default_kind
    }
}

fn normalize_raw_token(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(stripped) = trimmed
        .strip_prefix("Bearer ")
        .or_else(|| trimmed.strip_prefix("bearer "))
    {
        stripped.trim().to_string()
    } else {
        trimmed.to_string()
    }
}
