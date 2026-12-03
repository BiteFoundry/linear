//! One-click GitHub Releases SHA-256 self-updater (`linear update`) via `bitefoundry-runtime`.

use anyhow::Result;
use bitefoundry_runtime::{
    tls::annotate_tls_error,
    updater::{self as rt, UpdateCheckResult, UpdaterConfig},
};

pub use bitefoundry_runtime::updater::cleanup_stale_old_binary;

use crate::config::{AppConfig, EXTRA_CA_ENV_VAR};

/// Canonical GitHub repository for `BiteFoundry/linear` releases.
pub const DEFAULT_UPDATE_REPO: &str = "BiteFoundry/linear";

/// Builds the [`UpdaterConfig`] for `linear`.
pub fn updater_config() -> UpdaterConfig {
    UpdaterConfig::new(
        "linear",
        "linear-cli",
        env!("CARGO_PKG_VERSION"),
        DEFAULT_UPDATE_REPO,
        ["LINEAR_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"],
    )
}

/// Checks GitHub Releases for a newer version of `linear` and optionally replaces the binary.
pub async fn check_or_apply_update(
    cfg: &AppConfig,
    check_only: bool,
    force: bool,
) -> Result<UpdateCheckResult> {
    let updater_cfg = updater_config();
    let client = cfg
        .tls_extra_ca_config()
        .client_builder()?
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    rt::check_or_apply_update_with_client(
        &updater_cfg,
        &client,
        DEFAULT_UPDATE_REPO,
        check_only,
        force,
    )
    .await
    .map_err(|err| annotate_tls_error(err, EXTRA_CA_ENV_VAR))
}
