//! Request/query DTOs and error mapping for the local Linear HTTP API (`:8794`).

use axum::http::StatusCode;
use bitefoundry_serve::ApiError;
use serde::Deserialize;

use crate::models::CodedError;

#[derive(Debug, Default, Deserialize)]
pub struct TeamFilterQuery {
    pub team: Option<String>,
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
