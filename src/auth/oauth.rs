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
    let expires_at = payload
        .expires_in
        .map(|secs| chrono::Utc::now().timestamp().saturating_add(secs));

    Ok(LinearCredentials::oauth_bearer(
        payload.access_token,
        payload.refresh_token,
        expires_at,
    ))
}

/// Executes an interactive OAuth 2.0 PKCE loopback login flow.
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

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("Failed to bind loopback OAuth callback listener")?;
    let port = listener
        .local_addr()
        .context("Failed to read loopback listener address")?
        .port();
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

    let _opened = open_browser_if_allowed(&authorize_url, Some(NO_BROWSER_ENV));
    let callback = await_loopback_callback(listener, &state, timeout, "Linear CLI").await?;

    exchange_authorization_code(
        http,
        LINEAR_OAUTH_TOKEN_URL,
        client_id,
        &redirect_uri,
        &callback.code,
        &pkce.verifier,
    )
    .await
}
