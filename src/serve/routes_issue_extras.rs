//! Issue relation, attachment, reaction, batch, and unarchive HTTP handlers.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use bitefoundry_serve::{require_json_content_type, ApiError};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    types::{map_domain_error, UpdateIssueBody},
    ApiState,
};
use crate::models::{CodedError, IssueRelationKind};

#[derive(Debug, Deserialize)]
pub struct LinkBody {
    /// `blocks`, `blocked_by`, `duplicate_of`, `duplicated_by`, or `related` (the default),
    /// read from the side of the issue in the path.
    #[serde(default)]
    pub kind: Option<String>,
    /// The other issue's identifier or ID.
    pub other: String,
}

#[derive(Debug, Deserialize)]
pub struct AttachBody {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ReactBody {
    /// Emoji character or shortcode.
    pub emoji: String,
}

/// Body of `POST /api/v1/issues/batch`: the issues and the fields to set on all of them.
#[derive(Debug, Deserialize)]
pub struct BatchBody {
    pub ids: Vec<String>,
    #[serde(flatten)]
    pub fields: UpdateIssueBody,
}

/// `GET /api/v1/issues/{id}/relations`
pub async fn list_relations_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let relations = state
        .service
        .get_issue(&id)
        .await
        .map_err(map_domain_error)?
        .relations;
    Ok(Json(json!({
        "ok": true,
        "count": relations.len(),
        "relations": relations,
    })))
}

/// `POST /api/v1/issues/{id}/relations`
pub async fn link_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<LinkBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_json_content_type(&headers)?;
    let spec = body.kind.as_deref().unwrap_or("related");
    let kind = IssueRelationKind::parse(spec).ok_or_else(|| {
        map_domain_error(
            CodedError::invalid_argument(format!(
                "kind must be blocks, blocked_by, duplicate_of, duplicated_by, or related, got `{spec}`"
            ))
            .into(),
        )
    })?;
    let relation = state
        .service
        .link_issues(&id, kind, &body.other)
        .await
        .map_err(map_domain_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "ok": true, "relation": relation })),
    ))
}

/// `DELETE /api/v1/issues/{id}/relations/{relation_id}`
pub async fn unlink_handler(
    State(state): State<Arc<ApiState>>,
    Path((_issue, relation_id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    state
        .service
        .unlink_issues(&relation_id)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(
        json!({ "ok": true, "id": relation_id, "removed": true }),
    ))
}

/// `GET /api/v1/issues/{id}/attachments`
pub async fn list_attachments_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let attachments = state
        .service
        .get_issue(&id)
        .await
        .map_err(map_domain_error)?
        .attachments;
    Ok(Json(json!({
        "ok": true,
        "count": attachments.len(),
        "attachments": attachments,
    })))
}

/// `POST /api/v1/issues/{id}/attachments`
pub async fn attach_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AttachBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_json_content_type(&headers)?;
    let attachment = state
        .service
        .attach_link(&id, &body.url, body.title.as_deref())
        .await
        .map_err(map_domain_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "ok": true, "attachment": attachment })),
    ))
}

/// `DELETE /api/v1/issues/{id}/attachments/{attachment_id}`
pub async fn remove_attachment_handler(
    State(state): State<Arc<ApiState>>,
    Path((_issue, attachment_id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    state
        .service
        .remove_attachment(&attachment_id)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(
        json!({ "ok": true, "id": attachment_id, "removed": true }),
    ))
}

/// `POST /api/v1/issues/{id}/reactions`
pub async fn react_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ReactBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_json_content_type(&headers)?;
    let reaction = state
        .service
        .react_to_issue(&id, &body.emoji)
        .await
        .map_err(map_domain_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "ok": true, "reaction": reaction })),
    ))
}

/// `POST /api/v1/issues/{id}/unarchive`
pub async fn unarchive_issue_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let outcome = state
        .service
        .unarchive_issue(&id)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "id": outcome.id,
        "identifier": outcome.identifier,
        "archived": outcome.archived,
    })))
}

/// `POST /api/v1/issues/batch` — applies the same change to several issues.
pub async fn batch_update_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<BatchBody>,
) -> Result<Json<Value>, ApiError> {
    require_json_content_type(&headers)?;
    let issues = state
        .service
        .update_issues(&body.ids, &body.fields.into())
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": issues.len(),
        "issues": issues,
    })))
}
