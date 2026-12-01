//! Onboarding sign-in tasks: Personal API Key and one-click browser (OAuth PKCE) login.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bitefoundry_auth::open_browser_if_allowed;
use bitefoundry_runtime::tls::client_builder;
use tokio::sync::mpsc::UnboundedSender;

use super::effects::AsyncResult;
use crate::{
    auth::{
        oauth::{start_pkce_oauth_login, NO_BROWSER_ENV},
        LinearAuthManager, LinearCredentials,
    },
    config::AppConfig,
    linear::LinearClient,
    models::ViewerContext,
    service::LinearService,
};

/// How long the onboarding screen waits for the user to approve access in the browser.
const BROWSER_LOGIN_TIMEOUT: Duration = Duration::from_secs(180);

pub(super) fn spawn_api_key_login(
    api_key: String,
    cfg: AppConfig,
    cfg_dir: PathBuf,
    config_dir_override: Option<PathBuf>,
    tx: &UnboundedSender<AsyncResult>,
) {
    let tx = tx.clone();
    tokio::spawn(async move {
        let auth = LinearAuthManager::new_in_dir(&cfg, &cfg_dir);
        let verify_auth = auth.clone().with_api_key_override(Some(api_key.clone()));
        let creds = LinearCredentials::personal_api_key(api_key);
        let res = complete_login(
            &cfg,
            config_dir_override.as_deref(),
            &auth,
            verify_auth,
            creds,
        )
        .await
        .map_err(|e| sanitize_login_error(&e));
        let _ = tx.send(AsyncResult::LoginCompleted(res));
    });
}

/// Runs the one-click browser (OAuth PKCE) sign-in; the returned handle cancels the wait.
pub(super) fn spawn_browser_login(
    cfg: AppConfig,
    cfg_dir: PathBuf,
    config_dir_override: Option<PathBuf>,
    tx: &UnboundedSender<AsyncResult>,
) -> tokio::task::AbortHandle {
    let tx = tx.clone();
    tokio::spawn(async move {
        let res = async {
            let http = client_builder(&cfg.tls_extra_ca_config())?
                .timeout(Duration::from_secs(30))
                .build()?;
            let pending = start_pkce_oauth_login(&cfg.resolved_oauth_client_id(), None).await?;
            if !open_browser_if_allowed(&pending.authorize_url, Some(NO_BROWSER_ENV)) {
                anyhow::bail!(
                    "Could not open a browser here. Run `linear login --oauth` in your shell, or paste an API key."
                );
            }
            let creds = pending.finish(&http, BROWSER_LOGIN_TIMEOUT).await?;

            // The verification request reads the OAuth token back from the store.
            let auth = LinearAuthManager::new_in_dir(&cfg, &cfg_dir);
            auth.save_credentials(&creds)?;
            let done = complete_login(
                &cfg,
                config_dir_override.as_deref(),
                &auth,
                auth.clone(),
                creds,
            )
            .await;
            if done.is_err() {
                let _ = auth.clear_credentials();
            }
            done
        }
        .await
        .map_err(|e| sanitize_login_error(&e));
        let _ = tx.send(AsyncResult::LoginCompleted(res));
    })
    .abort_handle()
}

/// Verifies `creds` with Linear's `viewer` query, stores them with the viewer identity, and
/// opens the live service.
async fn complete_login(
    cfg: &AppConfig,
    config_dir_override: Option<&Path>,
    auth: &LinearAuthManager,
    verify_auth: LinearAuthManager,
    mut creds: LinearCredentials,
) -> anyhow::Result<(Arc<LinearService>, ViewerContext)> {
    let viewer = LinearClient::new(cfg, verify_auth)?
        .viewer_and_org()
        .await?;
    creds.viewer_id = Some(viewer.viewer.id.clone());
    creds.viewer_email = viewer.viewer.email.clone();
    creds.org_name = Some(viewer.organization.name.clone());
    auth.save_credentials(&creds)?;

    let live_svc = Arc::new(LinearService::live(cfg.clone(), config_dir_override)?);
    Ok((live_svc, viewer))
}

fn sanitize_login_error(err: &anyhow::Error) -> String {
    let msg = format!("{err:#}");
    if msg.contains("lin_api_") {
        "Authentication failed. Check your Linear Personal API Key and try again.".to_string()
    } else {
        msg
    }
}
