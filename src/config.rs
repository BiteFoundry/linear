//! Application configuration, XDG/OS paths, TLS extra-CA wiring, and atomic `0600` persistence.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bitefoundry_runtime::tls::{self, ExtraCaConfig};
use bitefoundry_runtime::write_atomic_config;
use serde::{Deserialize, Serialize};

/// Default Linear GraphQL endpoint.
pub const DEFAULT_API_BASE_URL: &str = "https://api.linear.app/graphql";
/// Default local HTTP API port for `linear serve`.
pub const DEFAULT_HTTP_PORT: u16 = 8794;
/// Default background delta sync interval in seconds.
pub const DEFAULT_SYNC_INTERVAL_SECS: u64 = 60;
/// Client ID of the public BiteFoundry OAuth app registered with Linear. PKCE needs no secret,
/// so this ships in the binary; `LINEAR_OAUTH_CLIENT_ID` / `config.toml` can point at another app.
pub const DEFAULT_OAUTH_CLIENT_ID: &str = "86846a3c4bef82064c6dd5ab7dea0cfc";
/// App-specific extra PEM CA environment variable name.
pub const EXTRA_CA_ENV_VAR: &str = "LINEAR_EXTRA_CA_PEM";

/// Persisted user configuration stored at `<config_dir>/config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_api_base_url")]
    pub api_base_url: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default)]
    pub default_team_key: Option<String>,
    #[serde(default)]
    pub oauth_client_id: Option<String>,
    #[serde(default)]
    pub extra_ca_pem: Option<String>,
    #[serde(default)]
    pub token_file: Option<PathBuf>,
    #[serde(default)]
    pub token_refresh_cmd: Option<String>,
    #[serde(default = "default_sync_interval_secs")]
    pub sync_interval_secs: u64,
}

fn default_api_base_url() -> String {
    DEFAULT_API_BASE_URL.to_string()
}

fn default_theme() -> String {
    "linear-dark".to_string()
}

const fn default_sync_interval_secs() -> u64 {
    DEFAULT_SYNC_INTERVAL_SECS
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            api_base_url: default_api_base_url(),
            theme: default_theme(),
            default_team_key: None,
            oauth_client_id: None,
            extra_ca_pem: None,
            token_file: None,
            token_refresh_cmd: None,
            sync_interval_secs: default_sync_interval_secs(),
        }
    }
}

impl AppConfig {
    /// Loads configuration from the default `config.toml` path, returning defaults when absent.
    pub fn load() -> Result<Self> {
        Self::load_from(&config_path())
    }

    /// Loads configuration from `<dir>/config.toml`, returning defaults when absent.
    pub fn load_from_dir(dir: &Path) -> Result<Self> {
        Self::load_from(&config_path_in(dir))
    }

    /// Loads configuration from an explicit TOML file path, returning defaults when absent.
    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file: {}", path.display()))?;
        let mut cfg: Self = toml::from_str(&raw)
            .with_context(|| format!("Failed to parse config file: {}", path.display()))?;
        if cfg.api_base_url.trim().is_empty() {
            cfg.api_base_url = default_api_base_url();
        }
        if cfg.sync_interval_secs == 0 {
            cfg.sync_interval_secs = default_sync_interval_secs();
        }
        Ok(cfg)
    }

    /// Saves configuration atomically with `0600` permissions to the default `config.toml` path.
    pub fn save(&self) -> Result<()> {
        self.save_to(&config_path())
    }

    /// Saves configuration atomically with `0600` permissions to `path`.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        let serialized = toml::to_string_pretty(self).context("Failed to serialize AppConfig")?;
        write_atomic_config(path, serialized.as_bytes())
            .with_context(|| format!("Failed to write config file: {}", path.display()))
    }

    /// Resolves the active GraphQL endpoint (`LINEAR_API_URL` env override > `config.toml`).
    pub fn resolved_api_base_url(&self) -> String {
        if let Ok(env_url) = std::env::var("LINEAR_API_URL") {
            let trimmed = env_url.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        self.api_base_url.clone()
    }

    /// Resolves the OAuth client ID (`LINEAR_OAUTH_CLIENT_ID` env override > `config.toml` >
    /// the built-in BiteFoundry app).
    pub fn resolved_oauth_client_id(&self) -> String {
        if let Ok(val) = std::env::var("LINEAR_OAUTH_CLIENT_ID") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        self.oauth_client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_OAUTH_CLIENT_ID)
            .to_string()
    }

    /// TLS sources for Linear clients and doctor, including the configured PEM file or bundle.
    pub fn tls_extra_ca_config(&self) -> LinearTlsConfig {
        LinearTlsConfig {
            environment: ExtraCaConfig::new(EXTRA_CA_ENV_VAR)
                .with_user_agent(format!("bitefoundry-linear/{}", env!("CARGO_PKG_VERSION"))),
            pem: self.extra_ca_pem.clone(),
        }
    }
}

const CONFIG_CA_SOURCE: &str = "config.toml extra_ca_pem";

#[derive(Clone)]
pub struct LinearTlsConfig {
    environment: ExtraCaConfig,
    pem: Option<String>,
}

impl LinearTlsConfig {
    pub(crate) fn sources(&self) -> ExtraCaConfig {
        let mut sources = self.environment.clone();
        sources.app_env_vars.push(CONFIG_CA_SOURCE.into());
        sources
    }

    pub(crate) fn lookup(&self, name: &str) -> Option<String> {
        if name == CONFIG_CA_SOURCE {
            self.pem.clone()
        } else {
            std::env::var(name).ok()
        }
    }

    pub fn client_builder(&self) -> Result<reqwest::ClientBuilder> {
        let builder = tls::client_builder(&self.environment)?;
        let Some(pem) = &self.pem else {
            return Ok(builder);
        };
        let configured =
            ExtraCaConfig::new(CONFIG_CA_SOURCE).with_shared_env_vars(std::iter::empty::<String>());
        tls::load_extra_cas_with(&configured, |_| Some(pem.clone()))?.apply_to_builder(builder)
    }
}

/// Returns the Linear configuration directory (`LINEAR_CONFIG_DIR` or OS config dir + `/linear`).
pub fn config_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("LINEAR_CONFIG_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("linear")
}

/// Returns the Linear data/cache directory (`LINEAR_DATA_DIR` or OS local data dir + `/linear`).
pub fn data_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("LINEAR_DATA_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::data_local_dir()
        .or_else(dirs::data_dir)
        .unwrap_or_else(config_dir)
        .join("linear")
}

/// Resolves the active configuration directory, honoring an explicit CLI `--config-dir` override.
pub fn resolve_config_dir(override_dir: Option<&Path>) -> PathBuf {
    match override_dir {
        Some(dir) => dir.to_path_buf(),
        None => config_dir(),
    }
}

/// Resolves the active data/cache directory, keeping explicit `--config-dir` runs isolated.
pub fn resolve_data_dir(override_config_dir: Option<&Path>) -> PathBuf {
    match override_config_dir {
        Some(dir) => dir.join("data"),
        None => data_dir(),
    }
}

/// Path to `<dir>/config.toml`.
pub fn config_path_in(dir: &Path) -> PathBuf {
    dir.join("config.toml")
}

/// Path to `<config_dir>/config.toml`.
pub fn config_path() -> PathBuf {
    config_path_in(&config_dir())
}

/// Path to `<dir>/credentials.json` (fallback file for `KeyringTokenStore`).
pub fn credentials_path_in(dir: &Path) -> PathBuf {
    dir.join("credentials.json")
}

/// Path to `<config_dir>/credentials.json` (fallback file for `KeyringTokenStore`).
pub fn credentials_path() -> PathBuf {
    credentials_path_in(&config_dir())
}

/// Path to the local SQLite WAL cache file inside `base_data_dir`.
pub fn db_path_in(base_data_dir: &Path, workspace: Option<&str>) -> PathBuf {
    let sanitized = workspace
        .map(sanitize_workspace_slug)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "default".to_string());
    base_data_dir.join(format!("linear-{sanitized}.db"))
}

/// Shared live cache used by foreground clients and the sync daemon.
pub fn live_db_path(config_dir_override: Option<&Path>) -> PathBuf {
    db_path_in(&resolve_data_dir(config_dir_override), None)
}

/// Path to the local SQLite WAL cache file for a workspace slug (or `"default"`).
pub fn db_path(workspace: Option<&str>) -> PathBuf {
    db_path_in(&data_dir(), workspace)
}

fn sanitize_workspace_slug(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");

        let cfg = AppConfig {
            api_base_url: "https://api.linear.app/graphql".to_string(),
            theme: "linear-light".to_string(),
            default_team_key: Some("ENG".to_string()),
            oauth_client_id: Some("client-123".to_string()),
            extra_ca_pem: Some("/etc/ssl/corp.pem".to_string()),
            token_file: None,
            token_refresh_cmd: None,
            sync_interval_secs: 45,
        };
        cfg.save_to(&path).expect("save config");
        let loaded = AppConfig::load_from(&path).expect("load config");
        assert_eq!(loaded, cfg);
        let tls = loaded.tls_extra_ca_config();
        assert!(tls
            .sources()
            .app_env_vars
            .iter()
            .any(|source| tls.lookup(source) == cfg.extra_ca_pem));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn config_write_preserves_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("shared.toml");
        let link = dir.path().join("config.toml");
        AppConfig::default().save_to(&target).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("shared.toml", &link).unwrap();
        #[cfg(windows)]
        if let Err(error) = std::os::windows::fs::symlink_file("shared.toml", &link) {
            if error.raw_os_error() == Some(1314) {
                return;
            }
            panic!("{error}");
        }

        let config = AppConfig {
            theme: "linear-light".into(),
            ..Default::default()
        };
        config.save_to(&link).unwrap();
        assert!(link.is_symlink());
        assert_eq!(AppConfig::load_from(&target).unwrap(), config);
    }

    #[test]
    fn missing_config_file_returns_defaults() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("does-not-exist.toml");
        let loaded = AppConfig::load_from(&path).expect("load default");
        assert_eq!(loaded, AppConfig::default());
        assert_eq!(loaded.api_base_url, DEFAULT_API_BASE_URL);
    }
}
