//! Project and initiative HTTP handlers (`/api/v1/projects/...`, `/api/v1/initiatives`).

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use bitefoundry_serve::{require_json_content_type, ApiError};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{types::map_domain_error, ApiState};
use crate::{
    models::{CodedError, ProjectHealth},
    service::{CreateProjectRequest, UpdateProjectRequest},
};

#[derive(Debug, Deserialize)]
pub struct CreateProjectBody {
    pub name: String,
    /// Team keys or IDs; at least one.
    pub teams: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub lead: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub target_date: Option<String>,
    #[serde(default)]
    pub start_date: Option<String>,
}

/// Body of `PATCH /api/v1/projects/{id}`; `"none"` clears the lead or a date.
#[derive(Debug, Default, Deserialize)]
pub struct UpdateProjectBody {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub lead: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub target_date: Option<String>,
    #[serde(default)]
    pub start_date: Option<String>,
    /// `updatedAt` from an earlier read; a different current value fails with `409 conflict`.
    #[serde(default)]
    pub expected_updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ProjectUpdateBody {
    pub body: String,
    /// `on_track`, `at_risk`, or `off_track`.
    #[serde(default)]
    pub health: Option<String>,
}

/// `GET /api/v1/projects/{id}` — a project with its milestones and recent status updates.
pub async fn get_project_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let detail = state
        .service
        .refresh_project(&id)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "project": detail.project,
        "milestones": detail.milestones,
        "updates": detail.updates,
    })))
}

/// `POST /api/v1/projects`
pub async fn create_project_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<CreateProjectBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_json_content_type(&headers)?;
    let req = CreateProjectRequest {
        name: body.name,
        description: body.description,
        teams: body.teams,
        lead: body.lead,
        status: body.status,
        target_date: body.target_date,
        start_date: body.start_date,
    };
    let project = state
        .service
        .create_project(&req)
        .await
        .map_err(map_domain_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "ok": true, "project": project })),
    ))
}

/// `PATCH /api/v1/projects/{id}`
pub async fn patch_project_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateProjectBody>,
) -> Result<Json<Value>, ApiError> {
    require_json_content_type(&headers)?;
    let req = UpdateProjectRequest {
        name: body.name,
        description: body.description,
        lead: body.lead,
        status: body.status,
        target_date: body.target_date,
        start_date: body.start_date,
        expected_updated_at: body.expected_updated_at,
    };
    let project = state
        .service
        .update_project(&id, &req)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({ "ok": true, "project": project })))
}

/// `GET /api/v1/projects/{id}/updates` — status updates, newest first.
pub async fn list_project_updates_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let updates = state
        .service
        .refresh_project(&id)
        .await
        .map_err(map_domain_error)?
        .updates;
    Ok(Json(json!({
        "ok": true,
        "count": updates.len(),
        "updates": updates,
    })))
}

/// `POST /api/v1/projects/{id}/updates`
pub async fn post_project_update_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ProjectUpdateBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_json_content_type(&headers)?;
    let health = match body.health.as_deref() {
        Some(spec) => Some(ProjectHealth::parse(spec).ok_or_else(|| {
            map_domain_error(
                CodedError::invalid_argument(format!(
                    "health must be on_track, at_risk, or off_track, got `{spec}`"
                ))
                .into(),
            )
        })?),
        None => None,
    };
    let update = state
        .service
        .post_project_update(&id, &body.body, health)
        .await
        .map_err(map_domain_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "ok": true, "update": update })),
    ))
}

/// `GET /api/v1/initiatives`
pub async fn initiatives_handler(
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Value>, ApiError> {
    let initiatives = state
        .service
        .list_initiatives()
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": initiatives.len(),
        "initiatives": initiatives,
    })))
}

/// `GET /api/v1/initiatives/{id}` — an initiative with the projects it groups.
pub async fn get_initiative_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let detail = state
        .service
        .get_initiative(&id)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "initiative": detail.initiative,
        "projects": detail.projects,
    })))
}
