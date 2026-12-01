//! Read-only HTTP handlers (`/health`, `/api/v1/whoami`, metadata, issues, rate-limit).

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    Json,
};
use bitefoundry_serve::ApiError;
use serde_json::{json, Value};

use super::{
    types::{map_domain_error, IssuesListQuery, RefreshQuery, TeamFilterQuery},
    ApiState,
};
use crate::service::IssueListQuery;

/// `GET /health` — unauthenticated liveness probe.
pub async fn health_handler(State(state): State<Arc<ApiState>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "linear-cli",
        "version": env!("CARGO_PKG_VERSION"),
        "demo": state.service.is_demo(),
    }))
}

/// `GET /api/v1/whoami`
pub async fn whoami_handler(State(state): State<Arc<ApiState>>) -> Result<Json<Value>, ApiError> {
    let ctx = state.service.whoami().await.map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "demo": state.service.is_demo(),
        "viewer": ctx.viewer,
        "organization": ctx.organization,
    })))
}

/// `GET /api/v1/teams`
pub async fn teams_handler(State(state): State<Arc<ApiState>>) -> Result<Json<Value>, ApiError> {
    let teams = state.service.list_teams().await.map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": teams.len(),
        "teams": teams,
    })))
}

/// `GET /api/v1/states`
pub async fn states_handler(
    State(state): State<Arc<ApiState>>,
    Query(params): Query<TeamFilterQuery>,
) -> Result<Json<Value>, ApiError> {
    let states = state
        .service
        .list_workflow_states(params.team.as_deref())
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": states.len(),
        "states": states,
    })))
}

/// `GET /api/v1/cycles`
pub async fn cycles_handler(
    State(state): State<Arc<ApiState>>,
    Query(params): Query<TeamFilterQuery>,
) -> Result<Json<Value>, ApiError> {
    let cycles = state
        .service
        .list_cycles(params.team.as_deref())
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": cycles.len(),
        "cycles": cycles,
    })))
}

/// `GET /api/v1/projects`
pub async fn projects_handler(State(state): State<Arc<ApiState>>) -> Result<Json<Value>, ApiError> {
    let projects = state
        .service
        .list_projects()
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": projects.len(),
        "projects": projects,
    })))
}

/// `GET /api/v1/labels`
pub async fn labels_handler(
    State(state): State<Arc<ApiState>>,
    Query(params): Query<TeamFilterQuery>,
) -> Result<Json<Value>, ApiError> {
    let labels = state
        .service
        .list_labels(params.team.as_deref())
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": labels.len(),
        "labels": labels,
    })))
}

/// `GET /api/v1/rate-limit`
pub async fn rate_limit_handler(State(state): State<Arc<ApiState>>) -> Json<Value> {
    let snapshot = state.service.rate_limit_status();
    Json(json!({
        "ok": true,
        "demo": state.service.is_demo(),
        "rate_limit": snapshot,
    }))
}

/// `GET /api/v1/issues`
pub async fn list_issues_handler(
    State(state): State<Arc<ApiState>>,
    Query(params): Query<IssuesListQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = params.limit.unwrap_or(50).clamp(1, 200);
    if let Some(q) = params.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let hits = state
            .service
            .search_issues(q, params.team.as_deref(), limit)
            .await
            .map_err(map_domain_error)?;
        let issues: Vec<_> = hits.iter().map(|h| &h.issue).collect();
        return Ok(Json(json!({
            "ok": true,
            "query": q,
            "count": hits.len(),
            "issues": issues,
            "hits": hits,
        })));
    }

    let query = IssueListQuery {
        team: params.team,
        state: params.state,
        assignee: params.assignee,
        priority: params.priority,
        cycle: params.cycle,
        project: params.project,
        label: None,
        mine: params.mine.unwrap_or(false),
        triage: params.triage.unwrap_or(false),
        include_archived: false,
        limit,
        ..Default::default()
    };
    let issues = state
        .service
        .list_issues(&query)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": issues.len(),
        "issues": issues,
    })))
}

/// `GET /api/v1/issues/{id}` — `?refresh=true` re-reads the issue from Linear first.
pub async fn get_issue_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Query(params): Query<RefreshQuery>,
) -> Result<Json<Value>, ApiError> {
    let detail = if params.refresh.unwrap_or(false) {
        state.service.refresh_issue(&id).await
    } else {
        state.service.get_issue(&id).await
    }
    .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "issue": detail.issue,
        "comments": detail.comments,
        "sub_issues": detail.sub_issues,
        "relations": detail.relations,
        "attachments": detail.attachments,
        "reactions": detail.reactions,
    })))
}
