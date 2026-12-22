//! Unified Linear domain service shared across CLI, Local HTTP API (`:8798`), and MCP tools.
//!
//! Seamlessly supports both live Linear GraphQL + SQLite WAL/FTS5 sync and the deterministic
//! zero-login `--demo` workspace fixture.

pub mod batch;
pub mod branch;
pub mod documents;
mod favorites;
pub mod inbox;
pub mod initiatives;
pub mod issue_extras;
pub mod issue_ops;
pub mod issue_stage3;
pub mod projects;
mod projects_extra;
pub mod reads;
mod reorder;
pub mod resolve;
pub mod search;
pub mod triage;
pub mod v04_reads;
pub mod views;
pub mod writes;

use std::{
    path::Path,
    sync::{atomic::AtomicU64, Arc},
};

use anyhow::Result;
use chrono::DateTime;
use serde::{Deserialize, Serialize};

pub use self::{
    documents::{CreateDocumentRequest, UpdateDocumentRequest},
    projects::{CreateProjectRequest, UpdateProjectRequest},
};

use crate::{
    auth::LinearAuthManager,
    config::{self, AppConfig},
    demo,
    linear::LinearClient,
    models::{CodedError, RateLimitSnapshot, ViewerContext},
    storage::Storage,
    sync::{self, ISSUES_UPDATED_AT_CURSOR_KEY},
};

/// Filter parameters for [`LinearService::list_issues`].
#[derive(Debug, Clone, Default)]
pub struct IssueListQuery {
    pub team: Option<String>,
    pub state: Option<String>,
    pub assignee: Option<String>,
    pub priority: Option<i32>,
    pub cycle: Option<String>,
    pub project: Option<String>,
    pub label: Option<String>,
    pub mine: bool,
    pub created_by_me: bool,
    pub subscribed: bool,
    pub triage: bool,
    pub include_archived: bool,
    pub limit: usize,
}

/// High-level issue creation input accepting team keys, state names, assignee names, etc.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateIssueRequest {
    pub template_id: Option<String>,
    #[serde(rename = "teamId")]
    pub team: String,
    pub title: String,
    pub description: Option<String>,
    pub priority: Option<i32>,
    #[serde(rename = "stateId")]
    pub state: Option<String>,
    #[serde(rename = "assigneeId")]
    pub assignee: Option<String>,
    #[serde(rename = "cycleId")]
    pub cycle: Option<String>,
    #[serde(rename = "projectId")]
    pub project: Option<String>,
    #[serde(rename = "parentId")]
    pub parent: Option<String>,
    #[serde(rename = "labelIds")]
    pub labels: Option<Vec<String>>,
    pub estimate: Option<f64>,
    /// Due date as `YYYY-MM-DD`.
    pub due_date: Option<String>,
}

/// High-level issue update input accepting human-friendly names or UUIDs.
#[derive(Debug, Clone, Default)]
pub struct UpdateIssueRequest {
    pub sort_order: Option<f64>,
    pub sub_issue_sort_order: Option<f64>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub state: Option<String>,
    pub priority: Option<i32>,
    pub assignee: Option<String>,
    pub cycle: Option<String>,
    pub project: Option<String>,
    pub parent: Option<String>,
    pub labels: Option<Vec<String>>,
    pub estimate: Option<f64>,
    /// Due date as `YYYY-MM-DD`, or `none` to clear it.
    pub due_date: Option<String>,
    pub milestone: Option<String>,
    pub team: Option<String>,
    pub clear_estimate: bool,
    pub snoozed_until_at: Option<String>,
    /// `updatedAt` the caller read; a different current value fails with `conflict`.
    pub expected_updated_at: Option<String>,
}

impl UpdateIssueRequest {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.description.is_none()
            && self.state.is_none()
            && self.priority.is_none()
            && self.assignee.is_none()
            && self.cycle.is_none()
            && self.project.is_none()
            && self.parent.is_none()
            && self.labels.is_none()
            && self.estimate.is_none()
            && self.due_date.is_none()
            && self.milestone.is_none()
            && self.team.is_none()
            && self.snoozed_until_at.is_none()
            && self.sort_order.is_none()
            && self.sub_issue_sort_order.is_none()
            && !self.clear_estimate
    }
}

/// Outcome returned by [`LinearService::archive_issue`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveOutcome {
    pub id: String,
    pub identifier: String,
    pub archived: bool,
}

/// Combined bootstrap + delta sync report returned by [`LinearService::sync_now`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncSummary {
    pub demo: bool,
    pub teams: usize,
    pub workflow_states: usize,
    pub cycles: usize,
    pub projects: usize,
    pub labels: usize,
    pub users: usize,
    pub pages_fetched: usize,
    pub issues_upserted: usize,
    /// Inbox notifications mirrored into the cache.
    #[serde(default)]
    pub notifications: usize,
    /// Documents, initiatives, and custom views in the cache.
    #[serde(default)]
    pub documents: usize,
    #[serde(default)]
    pub initiatives: usize,
    #[serde(default)]
    pub custom_views: usize,
    pub previous_cursor: Option<String>,
    pub new_cursor: Option<String>,
    pub rate_limit: RateLimitSnapshot,
}

#[derive(Clone)]
pub(super) enum ServiceBackend {
    Demo {
        seq: Arc<AtomicU64>,
        archived_inbox: demo::inbox::ArchivedInbox,
    },
    Live {
        client: Box<LinearClient>,
    },
}

/// Cohesive async service backing CLI commands, local HTTP endpoints, and MCP tools.
#[derive(Clone)]
pub struct LinearService {
    pub(super) backend: ServiceBackend,
    pub(super) storage: Storage,
    demo_history: Arc<demo::v03::DemoHistory>,
}

#[derive(Debug, thiserror::Error)]
#[error("Saved remotely; local sync failed")]
pub(crate) struct SavedRemotely;

impl LinearService {
    pub(crate) fn after_write<T>(&self, result: Result<T>) -> Result<T> {
        match self.backend {
            ServiceBackend::Demo { .. } => result,
            ServiceBackend::Live { .. } => result.map_err(|e| e.context(SavedRemotely)),
        }
    }

    /// Creates an offline in-memory `--demo` service seeded with the 20-issue fixture.
    pub fn demo() -> Result<Self> {
        let storage = demo::load_demo_storage()?;
        Ok(Self {
            backend: ServiceBackend::Demo {
                seq: Arc::new(AtomicU64::new(100)),
                archived_inbox: demo::inbox::archived_inbox(),
            },
            demo_history: Default::default(),
            storage,
        })
    }

    /// Creates a live service backed by `AppConfig`, OS keyring/env auth, GraphQL, and SQLite.
    pub fn live(cfg: AppConfig, config_dir_override: Option<&Path>) -> Result<Self> {
        let cfg_dir = config::resolve_config_dir(config_dir_override);
        let auth = LinearAuthManager::new_in_dir(&cfg, &cfg_dir);
        let client = LinearClient::new(&cfg, auth)?;
        let storage = Storage::open(config::live_db_path(config_dir_override))?;
        Ok(Self {
            backend: ServiceBackend::Live {
                client: Box::new(client),
            },
            demo_history: Default::default(),
            storage,
        })
    }

    /// Creates a live service with explicit client and storage (ideal for mock GraphQL tests).
    pub fn live_with(client: LinearClient, storage: Storage) -> Self {
        Self {
            backend: ServiceBackend::Live {
                client: Box::new(client),
            },
            demo_history: Default::default(),
            storage,
        }
    }

    /// Returns `true` when operating against the deterministic in-memory `--demo` workspace.
    pub fn is_demo(&self) -> bool {
        matches!(self.backend, ServiceBackend::Demo { .. })
    }

    /// Returns a reference to the underlying SQLite cache handle.
    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    pub(crate) fn realtime_client(&self) -> Option<&LinearClient> {
        match &self.backend {
            ServiceBackend::Demo { .. } => None,
            ServiceBackend::Live { client } => Some(client),
        }
    }

    pub(super) async fn ensure_metadata_ready(&self) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            if !self.storage.has_teams()? {
                sync::bootstrap_workspace(client, &self.storage).await?;
            }
        }
        Ok(())
    }

    /// Fails with `conflict` before anything is written when `expected`, an `updatedAt` the
    /// caller read, is not the record's current one. Linear mutations take no such precondition,
    /// so this reads the value from Linear first and a write landing in between goes unnoticed;
    /// the demo workspace compares its `stored` value.
    pub(super) async fn check_updated_at(
        &self,
        expected: Option<&str>,
        entity: &'static str,
        id: &str,
        stored: Option<&str>,
    ) -> Result<()> {
        let Some(expected) = expected else {
            return Ok(());
        };
        let current = match &self.backend {
            ServiceBackend::Live { client } => Some(client.updated_at(entity, id).await?),
            ServiceBackend::Demo { .. } => stored.map(str::to_string),
        };
        if current
            .as_deref()
            .is_some_and(|now| same_instant(now, expected))
        {
            return Ok(());
        }
        let current = current.as_deref().unwrap_or("unknown");
        Err(CodedError::conflict(format!(
            "{entity} {id} changed since it was read: updatedAt is {current}, expected {expected}"
        ))
        .into())
    }

    /// Syncs documents, initiatives, and custom views once if they never were.
    pub(super) async fn ensure_knowledge_ready(&self) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            if self
                .storage
                .get_sync_cursor(sync::KNOWLEDGE_SYNCED_AT_CURSOR_KEY)?
                .is_none()
            {
                sync::sync_knowledge(client, &self.storage).await?;
            }
        }
        Ok(())
    }

    pub(super) async fn ensure_issues_ready(&self) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            self.ensure_metadata_ready().await?;
            let has_cursor = self
                .storage
                .get_sync_cursor(ISSUES_UPDATED_AT_CURSOR_KEY)?
                .is_some();
            if !has_cursor && self.storage.count_issues()? == 0 {
                sync::delta_sync_issues(client, &self.storage).await?;
            }
        }
        Ok(())
    }

    /// Returns the authenticated viewer and workspace organization.
    pub async fn whoami(&self) -> Result<ViewerContext> {
        match &self.backend {
            ServiceBackend::Demo { .. } => Ok(demo::demo_viewer_context()),
            ServiceBackend::Live { client } => client.viewer_and_org().await,
        }
    }

    /// Returns the latest observed Linear API rate-limit & complexity budget snapshot.
    pub fn rate_limit_status(&self) -> RateLimitSnapshot {
        match &self.backend {
            ServiceBackend::Demo { .. } => RateLimitSnapshot {
                requests_limit: Some(2500),
                requests_remaining: Some(2500),
                requests_reset_ms: None,
                complexity_limit: Some(250_000),
                complexity_remaining: Some(250_000),
            },
            ServiceBackend::Live { client } => client.rate_limit_snapshot(),
        }
    }

    /// Runs workspace metadata bootstrap + incremental delta issue sync into SQLite.
    pub async fn sync_now(&self) -> Result<SyncSummary> {
        match &self.backend {
            ServiceBackend::Demo { .. } => {
                let s = demo::demo_summary(&self.storage)?;
                let cursor = self.storage.get_sync_cursor(ISSUES_UPDATED_AT_CURSOR_KEY)?;
                Ok(SyncSummary {
                    demo: true,
                    teams: s.teams,
                    workflow_states: s.workflow_states,
                    cycles: s.cycles,
                    projects: s.projects,
                    labels: s.labels,
                    users: s.users,
                    pages_fetched: 0,
                    issues_upserted: s.issues,
                    notifications: self.storage.list_notifications("", true)?.len(),
                    documents: self.storage.count_documents()?,
                    initiatives: self.storage.list_initiatives()?.len(),
                    custom_views: self.storage.list_custom_views()?.len(),
                    previous_cursor: cursor.clone(),
                    new_cursor: cursor,
                    rate_limit: self.rate_limit_status(),
                })
            }
            ServiceBackend::Live { client } => {
                let meta = sync::bootstrap_workspace(client, &self.storage).await?;
                let report = sync::delta_sync_issues(client, &self.storage).await?;
                let notifications = sync::sync_inbox(client, &self.storage).await?;
                let knowledge = sync::sync_knowledge(client, &self.storage).await?;
                Ok(SyncSummary {
                    demo: false,
                    teams: meta.teams.len(),
                    workflow_states: meta.workflow_states.len(),
                    cycles: meta.cycles.len(),
                    projects: meta.projects.len(),
                    labels: meta.labels.len(),
                    users: meta.users.len(),
                    pages_fetched: report.pages_fetched,
                    issues_upserted: report.issues_upserted,
                    notifications,
                    documents: knowledge.documents,
                    initiatives: knowledge.initiatives,
                    custom_views: knowledge.custom_views,
                    previous_cursor: report.previous_cursor,
                    new_cursor: report.new_cursor,
                    rate_limit: client.rate_limit_snapshot(),
                })
            }
        }
    }
}

/// Whether two RFC 3339 timestamps name the same instant, so `Z` and `+00:00` agree.
fn same_instant(a: &str, b: &str) -> bool {
    match (
        DateTime::parse_from_rfc3339(a),
        DateTime::parse_from_rfc3339(b),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
