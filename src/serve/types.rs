//! Request/query DTOs and error mapping for the local Linear HTTP API (`:8794`).

use axum::http::StatusCode;
use bitefoundry_serve::ApiError;
use serde::{Deserialize, Deserializer};

use crate::{models::CodedError, service::UpdateIssueRequest};

#[derive(Debug, Default, Deserialize)]
pub struct TeamFilterQuery {
    pub team: Option<String>,
}

/// `?refresh=true` re-reads the resource from Linear before answering.
#[derive(Debug, Default, Deserialize)]
pub struct RefreshQuery {
    pub refresh: Option<bool>,
}

/// Deserializes a field where an explicit `null` means "clear it" and absence means
/// "leave it alone" (use with `#[serde(default)]`).
pub fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Default, Deserialize)]
pub struct IssuesListQuery {
    pub team: Option<String>,
    pub state: Option<String>,
    pub assignee: Option<String>,
    pub cycle: Option<String>,
    pub project: Option<String>,
    pub priority: Option<i32>,
    pub q: Option<String>,
    pub mine: Option<bool>,
    pub triage: Option<bool>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct CreateIssueBody {
    pub team: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub priority: Option<i32>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub assignee: Option<String>,
    #[serde(default)]
    pub cycle: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub labels: Option<Vec<String>>,
    #[serde(default)]
    pub estimate: Option<f64>,
    /// `YYYY-MM-DD`.
    #[serde(default)]
    pub due_date: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateIssueBody {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub priority: Option<i32>,
    #[serde(default)]
    pub assignee: Option<String>,
    #[serde(default)]
    pub cycle: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub labels: Option<Vec<String>>,
    #[serde(default)]
    pub estimate: Option<f64>,
    /// `YYYY-MM-DD`, or `"none"` to clear it.
    #[serde(default)]
    pub due_date: Option<String>,
    /// `updatedAt` from an earlier read; a different current value fails with `409 conflict`.
    #[serde(default)]
    pub expected_updated_at: Option<String>,
}

impl From<UpdateIssueBody> for UpdateIssueRequest {
    fn from(body: UpdateIssueBody) -> Self {
        Self {
            title: body.title,
            description: body.description,
            state: body.state,
            priority: body.priority,
            assignee: body.assignee,
            cycle: body.cycle,
            project: body.project,
            parent: body.parent,
            labels: body.labels,
            estimate: body.estimate,
            due_date: body.due_date,
            expected_updated_at: body.expected_updated_at,
            ..Default::default()
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct AddCommentBody {
    pub body: String,
}

/// Converts a domain `anyhow::Error` into a structured `bitefoundry_serve::ApiError`,
/// preserving canonical BiteFoundry error codes (`not_authenticated`, `not_found`, etc.).
pub fn map_domain_error(err: anyhow::Error) -> ApiError {
    if let Some(coded) = err.downcast_ref::<CodedError>() {
        let status = coded
            .http_status()
            .and_then(|code| StatusCode::from_u16(code).ok())
            .unwrap_or(StatusCode::BAD_GATEWAY);
        return ApiError::new(status, coded.code(), coded.to_string());
    }
    ApiError::internal(format!("{err:#}"))
}
