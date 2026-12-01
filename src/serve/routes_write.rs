//! Mutating HTTP handlers (`POST /api/v1/issues`, `PATCH /api/v1/issues/{id}`,
//! `POST /api/v1/issues/{id}/comments`, `POST /api/v1/issues/{id}/archive`, `POST /api/v1/sync`).

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use bitefoundry_serve::{require_json_content_type, ApiError};
use serde_json::{json, Value};

use super::{
    types::{map_domain_error, AddCommentBody, CreateIssueBody, UpdateIssueBody},
    ApiState,
};
use crate::service::{CreateIssueRequest, UpdateIssueRequest};

/// `POST /api/v1/issues`
pub async fn create_issue_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<CreateIssueBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_json_content_type(&headers)?;
    let req = CreateIssueRequest {
        team: body.team,
        title: body.title,
        description: body.description,
        priority: body.priority,
        state: body.state,
        assignee: body.assignee,
        cycle: body.cycle,
        project: body.project,
        parent: body.parent,
        labels: body.labels,
        estimate: body.estimate,
        due_date: None,
    };
    let issue = state
        .service
        .create_issue(&req)
        .await
        .map_err(map_domain_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "ok": true,
            "issue": issue,
        })),
    ))
}

/// `PATCH /api/v1/issues/{id}`
pub async fn patch_issue_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateIssueBody>,
) -> Result<Json<Value>, ApiError> {
    require_json_content_type(&headers)?;
    let req = UpdateIssueRequest {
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
        due_date: None,
    };
    let issue = state
        .service
        .update_issue(&id, &req)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "issue": issue,
    })))
}

/// `POST /api/v1/issues/{id}/comments`
pub async fn add_comment_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AddCommentBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_json_content_type(&headers)?;
    let comment = state
        .service
        .add_comment(&id, &body.body)
        .await
        .map_err(map_domain_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "ok": true,
            "comment": comment,
        })),
    ))
}

/// `POST /api/v1/issues/{id}/archive`
pub async fn archive_issue_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let outcome = state
        .service
        .archive_issue(&id)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "id": outcome.id,
        "identifier": outcome.identifier,
        "archived": outcome.archived,
    })))
}

/// `POST /api/v1/sync`
pub async fn sync_handler(State(state): State<Arc<ApiState>>) -> Result<Json<Value>, ApiError> {
    let summary = state.service.sync_now().await.map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "sync": summary,
    })))
}
