use std::sync::Arc;

use bitefoundry_auth::{
    ExternalTokenBroker, ExternalTokenConfig, MemoryTokenStore, PkceChallenge, TokenStore,
};

use super::{
    guard_interactive_login, oauth::build_authorize_url, CredentialSource, LinearAuthKind,
    LinearAuthManager, LinearCredentials,
};
use crate::{
    config::AppConfig,
    models::{is_unauthenticated_error, CodedError},
};

#[test]
fn personal_api_key_header_never_prepends_bearer() {
    let creds = LinearCredentials::personal_api_key("lin_api_secret_12345");
    assert_eq!(creds.kind, LinearAuthKind::PersonalApiKey);
    assert_eq!(creds.authorization_header(), "lin_api_secret_12345");

    // Even if an OAuth constructor receives a `lin_api_` key, it MUST NOT prepend `Bearer `.
    let auto = LinearCredentials::oauth_bearer("lin_api_accidental_999", None, None);
    assert_eq!(auto.kind, LinearAuthKind::PersonalApiKey);
    assert_eq!(auto.authorization_header(), "lin_api_accidental_999");

    // Even if a user pasted `"Bearer lin_api_..."`, strip the prefix and emit raw key.
    let pasted = LinearCredentials::personal_api_key("Bearer lin_api_pasted_777");
    assert_eq!(pasted.authorization_header(), "lin_api_pasted_777");
}

#[test]
fn oauth_bearer_header_prepends_bearer_prefix() {
    let creds =
        LinearCredentials::oauth_bearer("oauth_access_token_xyz", None, Some(1_900_000_000));
    assert_eq!(creds.kind, LinearAuthKind::OAuthBearer);
    assert_eq!(
        creds.authorization_header(),
        "Bearer oauth_access_token_xyz"
    );
}

#[test]
fn credentials_debug_redacts_secrets() {
    let creds = LinearCredentials::oauth_bearer(
        "super_secret_access_token",
        Some("super_secret_refresh_token".to_string()),
        None,
    );
    let rendered = format!("{creds:?}");
    assert!(!rendered.contains("super_secret_access_token"));
    assert!(!rendered.contains("super_secret_refresh_token"));
    assert!(rendered.contains("[REDACTED]"));
}

#[tokio::test]
async fn missing_credentials_returns_not_authenticated_coded_error() {
    let store = Arc::new(MemoryTokenStore::<LinearCredentials>::new());
    let broker = ExternalTokenBroker::new(ExternalTokenConfig::from_prefix("LINEAR_TEST_UNUSED"));
    let auth = LinearAuthManager::with_store(store, broker, false);

    let err = auth
        .resolve_credentials()
        .await
        .expect_err("expected missing credentials error");
    assert!(is_unauthenticated_error(&err));
    let coded = err
        .downcast_ref::<CodedError>()
        .expect("should downcast to CodedError");
    assert_eq!(coded.code(), "not_authenticated");
    assert_eq!(coded.http_status(), Some(401));
}

#[tokio::test]
async fn credential_precedence_override_beats_token_file_beats_store() {
    let dir = tempfile::tempdir().expect("tempdir");
    let token_file = dir.path().join("token.txt");
    std::fs::write(&token_file, "oauth_from_file_123").expect("write token file");

    let store: Arc<dyn TokenStore<LinearCredentials>> =
        Arc::new(MemoryTokenStore::<LinearCredentials>::with_value(
            LinearCredentials::personal_api_key("lin_api_from_store"),
        ));

    // 1. Store only -> TokenStore without a reported backend
    let broker_empty = ExternalTokenBroker::new(ExternalTokenConfig::from_prefix("LINEAR_TEST_A"));
    let auth_store = LinearAuthManager::with_store(Arc::clone(&store), broker_empty, false);
    let r1 = auth_store.resolve_credentials().await.expect("store creds");
    assert_eq!(r1.source, CredentialSource::TokenStore { backend: None });
    assert_eq!(r1.credentials.authorization_header(), "lin_api_from_store");

    // 2. External token file -> beats store
    let broker_file = ExternalTokenBroker::new(ExternalTokenConfig::from_prefix("LINEAR_TEST_B"))
        .with_token_file_override(Some(token_file));
    let auth_file = LinearAuthManager::with_store(Arc::clone(&store), broker_file.clone(), false);
    let r2 = auth_file.resolve_credentials().await.expect("file creds");
    assert_eq!(r2.source, CredentialSource::ExternalBroker);
    assert_eq!(
        r2.credentials.authorization_header(),
        "Bearer oauth_from_file_123"
    );

    // 3. Explicit API key override -> beats external file & store
    let auth_override = LinearAuthManager::with_store(store, broker_file, false)
        .with_api_key_override(Some("lin_api_override_top".to_string()));
    let r3 = auth_override
        .resolve_credentials()
        .await
        .expect("override creds");
    assert_eq!(r3.source, CredentialSource::EnvApiKey);
    assert_eq!(
        r3.credentials.authorization_header(),
        "lin_api_override_top"
    );
}

#[tokio::test]
async fn login_candidate_resolves_to_itself_with_its_own_header_format() {
    let dir = tempfile::tempdir().expect("tempdir");
    let token_file = dir.path().join("token.txt");
    std::fs::write(&token_file, "oauth_from_file_123").expect("write token file");
    let cfg = AppConfig {
        token_file: Some(token_file),
        ..AppConfig::default()
    };

    let candidate = LinearCredentials::oauth_bearer("oauth_candidate", None, None);
    let resolved = LinearAuthManager::candidate(&cfg, candidate)
        .resolve_credentials()
        .await
        .expect("candidate creds");
    assert_eq!(
        resolved.source,
        CredentialSource::TokenStore { backend: None }
    );
    assert_eq!(
        resolved.credentials.authorization_header(),
        "Bearer oauth_candidate"
    );
}

#[test]
fn non_tty_guard_blocks_interactive_login_without_explicit_key() {
    let err = guard_interactive_login(false, false, false).expect_err("non-tty must fail");
    assert!(is_unauthenticated_error(&err));

    let err_json = guard_interactive_login(true, false, true).expect_err("json must fail");
    assert!(is_unauthenticated_error(&err_json));

    assert!(guard_interactive_login(false, true, true).is_ok());
    assert!(guard_interactive_login(true, false, false).is_ok());
}

#[test]
fn oauth_authorize_url_includes_pkce_s256_and_state() {
    let pkce = PkceChallenge::from_verifier("deterministic-verifier-for-linear-tests");
    let url = build_authorize_url(
        "client-abc",
        "http://127.0.0.1:43210/callback",
        "read,write",
        "state-xyz",
        &pkce,
    )
    .expect("build url");

    assert!(url.starts_with("https://linear.app/oauth/authorize?"));
    assert!(url.contains("client_id=client-abc"));
    assert!(url.contains("code_challenge_method=S256"));
    assert!(url.contains(&format!("code_challenge={}", pkce.challenge)));
    assert!(url.contains("state=state-xyz"));
}
