//! Linear OAuth 2.0 PKCE loopback login built on `bitefoundry-auth`.

use std::time::Duration;

use anyhow::{Context, Result};
use bitefoundry_auth::{
    await_loopback_callback, generate_oauth_state, open_browser_if_allowed, PkceChallenge,
};
use serde::Deserialize;
use tokio::net::TcpListener;
use url::Url;

use super::{guard_interactive_login, LinearCredentials};
use crate::models::CodedError;

/// Linear OAuth 2.0 authorization endpoint.
pub const LINEAR_OAUTH_AUTHORIZE_URL: &str = "https://linear.app/oauth/authorize";
/// Linear OAuth 2.0 token exchange endpoint.
pub const LINEAR_OAUTH_TOKEN_URL: &str = "https://api.linear.app/oauth/token";
/// Default OAuth scopes requested by `linear login --oauth`.
pub const DEFAULT_OAUTH_SCOPES: &str = "read,write,issues:create,comments:create";
/// Environment variable that suppresses automatic browser opening.
pub const NO_BROWSER_ENV: &str = "LINEAR_NO_BROWSER";

/// OAuth 2.0 token exchange response from Linear.
#[derive(Debug, Clone, Deserialize)]
pub struct OAuthTokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
}

/// Builds the Linear OAuth 2.0 PKCE authorization URL.
pub fn build_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    scopes: &str,
    state: &str,
    pkce: &PkceChallenge,
) -> Result<String> {
    if client_id.trim().is_empty() {
        return Err(CodedError::invalid_argument(
            "OAuth client ID is required (set LINEAR_OAUTH_CLIENT_ID).",
        )
        .into());
    }
    let mut url = Url::parse(LINEAR_OAUTH_AUTHORIZE_URL)
        .context("Failed to parse Linear OAuth authorize URL")?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id.trim())
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("scope", scopes)
        .append_pair("state", state)
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("code_challenge_method", pkce.method());
    Ok(url.to_string())
}

/// Exchanges an OAuth 2.0 authorization code + PKCE verifier for Linear OAuth credentials.
pub async fn exchange_authorization_code(
    http: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> Result<LinearCredentials> {
    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("code", code),
        ("code_verifier", code_verifier),
    ];

    let resp = http
        .post(token_url)
        .form(&form)
        .send()
        .await
        .context("Failed to contact Linear OAuth token endpoint")?;

    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(CodedError::api_error(
            format!("Linear OAuth token exchange failed ({status}): {body}"),
            Some(status.as_u16()),
        )
        .into());
    }

    let payload: OAuthTokenResponse = resp
        .json()
        .await
        .context("Failed to decode Linear OAuth token response")?;
    Ok(credentials_from_token_response(payload, client_id))
}

/// Exchanges a refresh token for a new access/refresh token pair (`grant_type=refresh_token`).
///
/// Linear access tokens last 24 hours and every refresh rotates the refresh token, so the caller
/// must persist the returned credentials. Tokens issued through PKCE need only the `client_id`.
pub async fn refresh_access_token(
    http: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<LinearCredentials> {
    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", client_id),
        ("refresh_token", refresh_token),
    ];

    let resp = http
        .post(token_url)
        .form(&form)
        .send()
        .await
        .context("Failed to contact Linear OAuth token endpoint")?;

    let status = resp.status();
    if matches!(status.as_u16(), 400 | 401) {
        return Err(CodedError::not_authenticated(
            "Linear OAuth session expired or was revoked. Run `linear login --oauth` to sign in again.",
        )
        .into());
    }
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(CodedError::api_error(
            format!("Linear OAuth token refresh failed ({status}): {body}"),
            Some(status.as_u16()),
        )
        .into());
    }

    let payload: OAuthTokenResponse = resp
        .json()
        .await
        .context("Failed to decode Linear OAuth token response")?;
    Ok(credentials_from_token_response(payload, client_id))
}

fn credentials_from_token_response(
    payload: OAuthTokenResponse,
    client_id: &str,
) -> LinearCredentials {
    let expires_at = payload
        .expires_in
        .map(|secs| chrono::Utc::now().timestamp().saturating_add(secs));
    LinearCredentials::oauth_bearer(payload.access_token, payload.refresh_token, expires_at)
        .with_oauth_client_id(client_id)
}

/// Loopback ports registered as redirect URIs on the Linear OAuth app. Linear matches
/// `redirect_uri` exactly and rejects unregistered ports, so the callback listener must use one
/// of these (a custom `LINEAR_OAUTH_CLIENT_ID` app has to register the same URIs).
pub const OAUTH_LOOPBACK_PORTS: [u16; 3] = [8795, 8796, 8797];

/// A browser sign-in that is waiting for the user to approve access at [`Self::authorize_url`].
pub struct PendingOAuthLogin {
    /// URL the user opens to approve access.
    pub authorize_url: String,
    listener: TcpListener,
    redirect_uri: String,
    client_id: String,
    state: String,
    pkce: PkceChallenge,
}

/// Binds the loopback callback listener and builds the authorization URL to open.
pub async fn start_pkce_oauth_login(
    client_id: &str,
    scopes: Option<&str>,
) -> Result<PendingOAuthLogin> {
    let mut bound = None;
    for port in OAUTH_LOOPBACK_PORTS {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await {
            bound = Some((listener, port));
            break;
        }
    }
    let (listener, port) = bound.context(
        "Could not listen for the browser sign-in callback: ports 8795-8797 on 127.0.0.1 are all in use.",
    )?;
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let pkce = PkceChallenge::generate();
    let state = generate_oauth_state();
    let authorize_url = build_authorize_url(
        client_id,
        &redirect_uri,
        scopes.unwrap_or(DEFAULT_OAUTH_SCOPES),
        &state,
        &pkce,
    )?;
    Ok(PendingOAuthLogin {
        authorize_url,
        listener,
        redirect_uri,
        client_id: client_id.trim().to_string(),
        state,
        pkce,
    })
}

impl PendingOAuthLogin {
    /// Waits for the browser redirect and exchanges the authorization code for credentials.
    pub async fn finish(
        self,
        http: &reqwest::Client,
        timeout: Duration,
    ) -> Result<LinearCredentials> {
        let callback =
            await_loopback_callback(self.listener, &self.state, timeout, "Linear CLI").await?;
        exchange_authorization_code(
            http,
            LINEAR_OAUTH_TOKEN_URL,
            &self.client_id,
            &self.redirect_uri,
            &callback.code,
            &self.pkce.verifier,
        )
        .await
    }
}

/// Executes an interactive OAuth 2.0 PKCE loopback login flow from the shell.
///
/// Enforces the non-TTY guard before opening a browser or waiting for a callback.
pub async fn run_pkce_oauth_login(
    http: &reqwest::Client,
    client_id: &str,
    scopes: Option<&str>,
    timeout: Duration,
    is_tty: bool,
    json_mode: bool,
) -> Result<LinearCredentials> {
    guard_interactive_login(is_tty, false, json_mode)?;

    let pending = start_pkce_oauth_login(client_id, scopes).await?;
    if open_browser_if_allowed(&pending.authorize_url, Some(NO_BROWSER_ENV)) {
        eprintln!("Approve access in the browser window that just opened. Waiting...");
    } else {
        eprintln!(
            "Open this URL in a browser on this machine to sign in:\n{}",
            pending.authorize_url
        );
    }
    pending.finish(http, timeout).await
}
