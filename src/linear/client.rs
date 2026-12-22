//! Async Linear GraphQL HTTP client with corporate extra-CA TLS trust, rate-limit tracking,
//! and 429 exponential backoff.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use bitefoundry_runtime::{
    sync::{parse_retry_after_secs, ErrorBackoffState},
    tls::annotate_tls_error,
};
use reqwest::header::HeaderMap;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use tracing::{debug, warn};

use super::{
    mutations::{
        batch_update_issue_variables, build_batch_update_issues_mutation,
        build_create_issue_mutation, build_unarchive_issue_mutation, build_update_issue_mutation,
        create_issue_variables, update_issue_variables, MUTATION_COMMENT_CREATE,
        MUTATION_ISSUE_ARCHIVE,
    },
    queries::{
        self, build_issue_detail_query, build_list_issues_query, COMMENT_FIELDS, ISSUE_FIELDS,
        QUERY_VIEWER_AND_ORG, QUERY_WORKSPACE_METADATA,
    },
    types::{
        CommentCreateData, GraphQlError, GraphQlRequest, GraphQlResponse, IssueArchiveData,
        IssueBatchUpdateData, IssueDetailData, IssueMutationData, IssuePage, IssueUnarchiveData,
        IssuesPageData, NodeConnection, PageInfo, ViewerOrgData, WorkspaceMetadataData,
    },
};
use crate::{
    auth::LinearAuthManager,
    config::AppConfig,
    models::{
        CodedError, CreateIssueInput, IssueDetail, LinearComment, LinearIssue, RateLimitSnapshot,
        UpdateIssueInput, ViewerContext, WorkspaceMetadata,
    },
};

const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_BACKOFF_BASE_MS: u64 = 2_000;

/// Async Linear GraphQL API client.
#[derive(Clone)]
pub struct LinearClient {
    pub(super) http: reqwest::Client,
    endpoint: String,
    pub(super) auth: LinearAuthManager,
    rate_limit: Arc<RwLock<RateLimitSnapshot>>,
    backoff: Arc<Mutex<ErrorBackoffState>>,
}

impl LinearClient {
    /// Builds a [`LinearClient`] using the configured endpoint and `bitefoundry-runtime::tls`.
    pub fn new(cfg: &AppConfig, auth: LinearAuthManager) -> Result<Self> {
        let endpoint = cfg.resolved_api_base_url();
        Self::with_endpoint(cfg, auth, endpoint)
    }

    /// Builds a [`LinearClient`] targeting an explicit GraphQL `endpoint` (useful for mock tests).
    pub fn with_endpoint(
        cfg: &AppConfig,
        auth: LinearAuthManager,
        endpoint: impl Into<String>,
    ) -> Result<Self> {
        let http = cfg
            .tls_extra_ca_config()
            .client_builder()?
            .timeout(DEFAULT_REQUEST_TIMEOUT)
            .build()
            .context("Failed to construct Linear HTTP client")?;
        Ok(Self {
            http,
            endpoint: endpoint.into(),
            auth,
            rate_limit: Arc::new(RwLock::new(RateLimitSnapshot::default())),
            backoff: Arc::new(Mutex::new(ErrorBackoffState::new(DEFAULT_BACKOFF_BASE_MS))),
        })
    }

    /// Returns the active GraphQL endpoint URL.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Returns the latest observed Linear API rate-limit and complexity budget headers.
    pub fn rate_limit_snapshot(&self) -> RateLimitSnapshot {
        self.rate_limit
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Returns `true` if recent HTTP 429 responses placed the client in backoff.
    pub fn is_backed_off(&self) -> bool {
        self.backoff
            .lock()
            .is_ok_and(|b| b.is_backed_off(Instant::now()))
    }

    /// Returns the number of consecutive transient/rate-limit failures recorded on the client.
    pub fn consecutive_backoff_failures(&self) -> u32 {
        self.backoff.lock().map_or(0, |b| b.consecutive_failures())
    }

    /// Fetches the authenticated viewer and workspace organization.
    pub async fn viewer_and_org(&self) -> Result<ViewerContext> {
        let data: ViewerOrgData = self.execute_graphql(QUERY_VIEWER_AND_ORG, None).await?;
        Ok(data.into())
    }

    /// Fetches all workspace metadata (teams, workflow states, cycles, projects, labels, users).
    pub async fn fetch_workspace_metadata(&self) -> Result<WorkspaceMetadata> {
        let mut data: WorkspaceMetadataData =
            self.execute_graphql(QUERY_WORKSPACE_METADATA, None).await?;
        self.collect_pages(&mut data.teams, queries::TEAMS, None)
            .await?;
        self.collect_pages(&mut data.workflow_states, queries::STATES, None)
            .await?;
        self.collect_pages(&mut data.cycles, queries::CYCLES, None)
            .await?;
        self.collect_pages(&mut data.projects, queries::PROJECTS, None)
            .await?;
        self.collect_pages(&mut data.issue_labels, queries::LABELS, None)
            .await?;
        self.collect_pages(&mut data.users, queries::USERS, None)
            .await?;
        if let Some(labels) = &mut data.project_labels {
            if let Some(cursor) = labels
                .page_info
                .take()
                .filter(|p| p.has_next_page)
                .and_then(|p| p.end_cursor)
            {
                labels.nodes = self
                    .more_project_labels(std::mem::take(&mut labels.nodes), Some(cursor))
                    .await?;
            }
        }
        Ok(data.into())
    }

    /// Fetches one Relay-paginated page of issues, optionally restricted to `updatedAt >= updated_after`.
    pub async fn list_issues_page(
        &self,
        updated_after: Option<&str>,
        after: Option<&str>,
        first: usize,
    ) -> Result<IssuePage> {
        let limit = first.clamp(1, 250);
        let query = build_list_issues_query(updated_after.is_some());
        let variables = match updated_after {
            Some(ts) => json!({
                "first": limit,
                "after": after,
                "updatedAfter": ts,
            }),
            None => json!({
                "first": limit,
                "after": after,
            }),
        };

        self.fetch_issue_page(&query, variables).await
    }

    async fn fetch_issue_page(&self, query: &str, variables: Value) -> Result<IssuePage> {
        let data: IssuesPageData = self.execute_graphql(query, Some(variables)).await?;
        let page_info = data.issues.page_info.unwrap_or(PageInfo {
            has_next_page: false,
            end_cursor: None,
        });
        let issues = data
            .issues
            .nodes
            .into_iter()
            .map(LinearIssue::from)
            .collect();
        Ok(IssuePage { issues, page_info })
    }

    pub async fn list_filtered_issues(
        &self,
        filter: Value,
        archived: bool,
        limit: usize,
    ) -> Result<Vec<LinearIssue>> {
        let query = format!(
            r#"
query FilteredIssues($filter: IssueFilter!, $archived: Boolean!, $first: Int!, $after: String) {{
  issues(filter: $filter, includeArchived: $archived, first: $first, after: $after, orderBy: updatedAt) {{
    nodes {{ {ISSUE_FIELDS} {subscribers} }}
    pageInfo {{ hasNextPage endCursor }}
  }}
}}
"#,
            subscribers = super::queries::SUBSCRIBER_FIELDS
        );
        let limit = limit.clamp(1, 500);
        let mut issues = Vec::new();
        let mut after = None;
        while issues.len() < limit {
            let variables = json!({
                "filter": filter, "archived": archived, "first": (limit - issues.len()).min(100), "after": after,
            });
            let page = self.fetch_issue_page(&query, variables).await?;
            issues.extend(page.issues);
            after = page
                .page_info
                .end_cursor
                .filter(|_| page.page_info.has_next_page);
            if after.is_none() {
                break;
            }
        }
        issues.truncate(limit);
        Ok(issues)
    }

    pub async fn get_issue_detail(&self, id_or_identifier: &str) -> Result<IssueDetail> {
        let key = id_or_identifier.trim();
        if key.is_empty() {
            return Err(CodedError::invalid_argument("issue id or identifier is required").into());
        }
        let query = build_issue_detail_query();
        let data: IssueDetailData = self
            .execute_graphql(&query, Some(json!({ "id": key })))
            .await?;
        let mut detail = data
            .issue
            .ok_or_else(|| CodedError::not_found(format!("Issue not found: {key}")))?;
        let id = Some(detail.base.id.as_str());
        if let Some(comments) = &mut detail.comments {
            self.collect_pages(comments, ("comments", 100, COMMENT_FIELDS), id)
                .await?;
        }
        if let Some(children) = &mut detail.children {
            self.collect_pages(children, ("children", 100, ISSUE_FIELDS), id)
                .await?;
        }
        Ok(detail.into())
    }

    async fn collect_pages<T: DeserializeOwned>(
        &self,
        connection: &mut NodeConnection<T>,
        (name, first, fields): (&str, usize, &str),
        issue_id: Option<&str>,
    ) -> Result<()> {
        if !connection.has_next_page() {
            return Ok(());
        }
        #[derive(serde::Deserialize)]
        struct IssuePageData<T> {
            issue: HashMap<String, NodeConnection<T>>,
        }
        let selection = format!(
            "{name}(first: {first}, after: $after) {{ nodes {{ {fields} }} pageInfo {{ hasNextPage endCursor }} }}"
        );
        let limit = if issue_id.is_some() { 10 } else { 20 };
        let query = if issue_id.is_some() {
            format!("query IssuePage($id: String!, $after: String!) {{ issue(id: $id) {{ {selection} }} }}")
        } else {
            format!("query WorkspacePage($after: String!) {{ {selection} }}")
        };
        let mut seen = HashSet::new();
        for _ in 1..limit {
            let Some(info) = connection.page_info.as_ref().filter(|p| p.has_next_page) else {
                break;
            };
            let Some(cursor) = info.end_cursor.as_ref().filter(|c| !c.trim().is_empty()) else {
                break;
            };
            if !seen.insert(cursor.clone()) {
                break;
            }
            let mut data = if let Some(id) = issue_id {
                let vars = json!({"id": id, "after": cursor});
                self.execute_graphql::<IssuePageData<T>>(&query, Some(vars))
                    .await?
                    .issue
            } else {
                self.execute_graphql(&query, Some(json!({"after": cursor})))
                    .await?
            };
            let page = data
                .remove(name)
                .with_context(|| format!("Missing {name} page"))?;
            connection.nodes.extend(page.nodes);
            connection.page_info = page.page_info;
        }
        if issue_id.is_none() && connection.has_next_page() {
            warn!(collection = name, "Linear workspace sync truncated {name}");
        }
        Ok(())
    }

    /// Creates a new Linear issue via `issueCreate`.
    pub async fn create_issue(&self, input: &CreateIssueInput) -> Result<LinearIssue> {
        let query = build_create_issue_mutation();
        let variables = create_issue_variables(input)?;
        let data: IssueMutationData = self.execute_graphql(&query, Some(variables)).await?;
        if !data.payload.success {
            return Err(
                CodedError::api_error("Linear issueCreate returned success=false", None).into(),
            );
        }
        let issue = data.payload.issue.ok_or_else(|| {
            CodedError::api_error("Linear issueCreate omitted issue payload", None)
        })?;
        Ok(issue.into())
    }

    /// Reads the current `updatedAt` of an `issue`, `document`, or `project` from Linear.
    pub async fn updated_at(&self, entity: &'static str, id: &str) -> Result<String> {
        let query =
            format!("query RemoteUpdatedAt($id: String!) {{ {entity}(id: $id) {{ updatedAt }} }}");
        let data: Value = self
            .execute_graphql(&query, Some(json!({ "id": id })))
            .await?;
        data[entity]["updatedAt"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| CodedError::not_found(format!("{entity} {id} was not found")).into())
    }

    /// Updates an existing Linear issue via `issueUpdate`.
    pub async fn update_issue(&self, id: &str, input: &UpdateIssueInput) -> Result<LinearIssue> {
        let query = build_update_issue_mutation();
        let variables = update_issue_variables(id, input)?;
        let data: IssueMutationData = self.execute_graphql(&query, Some(variables)).await?;
        if !data.payload.success {
            return Err(
                CodedError::api_error("Linear issueUpdate returned success=false", None).into(),
            );
        }
        let issue = data.payload.issue.ok_or_else(|| {
            CodedError::api_error("Linear issueUpdate omitted issue payload", None)
        })?;
        Ok(issue.into())
    }

    /// Applies one update to up to 50 issues (by UUID) in a single transaction via
    /// `issueBatchUpdate`, returning the updated issues.
    pub async fn batch_update_issues(
        &self,
        ids: &[&str],
        input: &UpdateIssueInput,
    ) -> Result<Vec<LinearIssue>> {
        let query = build_batch_update_issues_mutation();
        let variables = batch_update_issue_variables(ids, input)?;
        let data: IssueBatchUpdateData = self.execute_graphql(&query, Some(variables)).await?;
        if !data.issue_batch_update.success {
            return Err(CodedError::api_error(
                "Linear issueBatchUpdate returned success=false",
                None,
            )
            .into());
        }
        Ok(data
            .issue_batch_update
            .issues
            .into_iter()
            .map(LinearIssue::from)
            .collect())
    }

    /// Adds a Markdown comment to an issue via `commentCreate`.
    pub async fn add_comment(&self, issue_id: &str, body: &str) -> Result<LinearComment> {
        self.create_comment(issue_id, None, body).await
    }

    /// Adds a comment, as a reply inside `parent_id`'s thread when one is given.
    pub async fn create_comment(
        &self,
        issue_id: &str,
        parent_id: Option<&str>,
        body: &str,
    ) -> Result<LinearComment> {
        if issue_id.trim().is_empty() || body.trim().is_empty() {
            return Err(
                CodedError::invalid_argument("issue_id and comment body are required").into(),
            );
        }
        let mut input = json!({ "issueId": issue_id.trim(), "body": body });
        if let Some(parent_id) = parent_id {
            input["parentId"] = json!(parent_id);
        }
        let variables = json!({ "input": input });
        let data: CommentCreateData = self
            .execute_graphql(MUTATION_COMMENT_CREATE, Some(variables))
            .await?;
        if !data.comment_create.success {
            return Err(
                CodedError::api_error("Linear commentCreate returned success=false", None).into(),
            );
        }
        let comment = data.comment_create.comment.ok_or_else(|| {
            CodedError::api_error("Linear commentCreate omitted comment payload", None)
        })?;
        Ok(comment.into_model(issue_id.trim()))
    }

    /// Archives an issue via `issueArchive`.
    pub async fn archive_issue(&self, id: &str) -> Result<bool> {
        if id.trim().is_empty() {
            return Err(CodedError::invalid_argument("issue id is required").into());
        }
        let data: IssueArchiveData = self
            .execute_graphql(MUTATION_ISSUE_ARCHIVE, Some(json!({ "id": id.trim() })))
            .await?;
        if !data.issue_archive.success {
            return Err(
                CodedError::api_error("Linear issueArchive returned success=false", None).into(),
            );
        }
        Ok(true)
    }

    /// Restores an archived issue via `issueUnarchive`.
    pub async fn unarchive_issue(&self, id: &str) -> Result<bool> {
        self.unarchive_issue_entity(id).await?;
        Ok(true)
    }

    pub(crate) async fn unarchive_issue_entity(&self, id: &str) -> Result<Option<LinearIssue>> {
        if id.trim().is_empty() {
            return Err(CodedError::invalid_argument("issue id is required").into());
        }
        let data: IssueUnarchiveData = self
            .execute_graphql(
                &build_unarchive_issue_mutation(),
                Some(json!({ "id": id.trim() })),
            )
            .await?;
        if !data.issue_unarchive.success {
            return Err(CodedError::api_error(
                "Linear issueUnarchive returned success=false",
                None,
            )
            .into());
        }
        Ok(data.issue_unarchive.entity.map(Into::into))
    }

    pub(super) async fn execute_graphql<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: Option<Value>,
    ) -> Result<T> {
        self.execute_graphql_with_error_map(query, variables, |_| None)
            .await
    }

    pub(super) async fn execute_graphql_with_error_map<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: Option<Value>,
        map_error: impl FnOnce(&[GraphQlError]) -> Option<CodedError>,
    ) -> Result<T> {
        let resolved = self.auth.resolve_credentials().await?;
        let auth_header = resolved.credentials.authorization_header();
        let req_body = GraphQlRequest { query, variables };

        debug!(endpoint = %self.endpoint, "sending Linear GraphQL request");
        let resp = self
            .http
            .post(&self.endpoint)
            .header(reqwest::header::AUTHORIZATION, auth_header)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&req_body)
            .send()
            .await
            .map_err(|err| {
                annotate_tls_error(
                    anyhow::Error::new(err).context("Failed to send Linear GraphQL request"),
                    crate::config::EXTRA_CA_ENV_VAR,
                )
            })?;

        let status = resp.status();
        self.update_rate_limit_headers(resp.headers());
        let retry_after = extract_retry_after_header(resp.headers());
        let body_text = resp
            .text()
            .await
            .context("Failed to read Linear GraphQL response body")?;

        if status.as_u16() == 401 {
            return Err(CodedError::not_authenticated(
                "Linear rejected credentials (HTTP 401). Verify LINEAR_API_KEY or re-run `linear login`.",
            )
            .into());
        }
        if status.as_u16() == 403 {
            return Err(CodedError::permission_denied(format!(
                "Linear denied permission (HTTP 403): {}",
                truncate_body(&body_text)
            ))
            .into());
        }
        if status.as_u16() == 429 {
            let secs = retry_after.or_else(|| parse_retry_after_secs(&body_text));
            if let Ok(mut backoff) = self.backoff.lock() {
                backoff.record_transient_failure(Instant::now());
            }
            warn!(retry_after_secs = ?secs, "Linear API rate-limited request (HTTP 429)");
            return Err(CodedError::rate_limited(
                format!(
                    "Linear API rate limited (HTTP 429): {}",
                    truncate_body(&body_text)
                ),
                secs,
            )
            .into());
        }
        if !status.is_success() {
            return Err(CodedError::api_error(
                format!(
                    "Linear API HTTP {}: {}",
                    status.as_u16(),
                    truncate_body(&body_text)
                ),
                Some(status.as_u16()),
            )
            .into());
        }

        let envelope: GraphQlResponse<T> = serde_json::from_str(&body_text).with_context(|| {
            format!(
                "Failed to decode Linear GraphQL JSON response: {}",
                truncate_body(&body_text)
            )
        })?;

        if !envelope.errors.is_empty() {
            let error = map_error(&envelope.errors)
                .unwrap_or_else(|| map_graphql_errors(&envelope.errors, &self.backoff));
            return Err(error.into());
        }

        if let Ok(mut backoff) = self.backoff.lock() {
            backoff.record_success();
        }

        envelope.data.ok_or_else(|| {
            CodedError::api_error(
                "Linear GraphQL response contained neither data nor errors",
                None,
            )
            .into()
        })
    }

    fn update_rate_limit_headers(&self, headers: &HeaderMap) {
        let requests_limit = parse_u64_header(headers, "x-ratelimit-requests-limit");
        let requests_remaining = parse_u64_header(headers, "x-ratelimit-requests-remaining");
        let requests_reset_ms = parse_u64_header(headers, "x-ratelimit-requests-reset");
        let complexity_limit = parse_u64_header(headers, "x-ratelimit-complexity-limit");
        let complexity_remaining = parse_u64_header(headers, "x-ratelimit-complexity-remaining");

        if requests_limit.is_none()
            && requests_remaining.is_none()
            && requests_reset_ms.is_none()
            && complexity_limit.is_none()
            && complexity_remaining.is_none()
        {
            return;
        }

        if let Ok(mut snap) = self.rate_limit.write() {
            if requests_limit.is_some() {
                snap.requests_limit = requests_limit;
            }
            if requests_remaining.is_some() {
                snap.requests_remaining = requests_remaining;
            }
            if requests_reset_ms.is_some() {
                snap.requests_reset_ms = requests_reset_ms;
            }
            if complexity_limit.is_some() {
                snap.complexity_limit = complexity_limit;
            }
            if complexity_remaining.is_some() {
                snap.complexity_remaining = complexity_remaining;
            }
        }
    }
}

fn map_graphql_errors(
    errors: &[GraphQlError],
    backoff: &Arc<Mutex<ErrorBackoffState>>,
) -> CodedError {
    let joined = errors
        .iter()
        .map(|e| e.message.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    let first_code = errors
        .first()
        .and_then(GraphQlError::extension_code)
        .unwrap_or("");
    let lower_msg = joined.to_ascii_lowercase();

    if first_code.eq_ignore_ascii_case("AUTHENTICATION_ERROR")
        || lower_msg.contains("authentication required")
        || lower_msg.contains("invalid api key")
    {
        return CodedError::not_authenticated(joined);
    }
    if first_code.eq_ignore_ascii_case("FORBIDDEN") || lower_msg.contains("not authorized") {
        return CodedError::permission_denied(joined);
    }
    if first_code.eq_ignore_ascii_case("ENTITY_NOT_FOUND") || lower_msg.contains("entity not found")
    {
        return CodedError::not_found(joined);
    }
    if first_code.eq_ignore_ascii_case("RATELIMITED") || lower_msg.contains("rate limit") {
        if let Ok(mut b) = backoff.lock() {
            b.record_transient_failure(Instant::now());
        }
        return CodedError::rate_limited(joined, parse_retry_after_secs(&lower_msg));
    }
    if first_code.eq_ignore_ascii_case("INVALID_INPUT")
        || first_code.eq_ignore_ascii_case("BAD_USER_INPUT")
    {
        return CodedError::invalid_argument(joined);
    }
    CodedError::api_error(joined, None)
}

fn parse_u64_header(headers: &HeaderMap, name: &str) -> Option<u64> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

fn extract_retry_after_header(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

fn truncate_body(body: &str) -> String {
    const MAX: usize = 240;
    let trimmed = body.trim();
    if trimmed.chars().count() <= MAX {
        trimmed.to_string()
    } else {
        let prefix: String = trimmed.chars().take(MAX).collect();
        format!("{prefix}…")
    }
}
