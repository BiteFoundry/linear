//! Document and saved-view HTTP handlers (`/api/v1/documents`, `/api/v1/views`).

use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use bitefoundry_serve::{require_json_content_type, ApiError};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    types::{map_domain_error, RefreshQuery},
    ApiState,
};
use crate::service::{CreateDocumentRequest, UpdateDocumentRequest};

#[derive(Debug, Default, Deserialize)]
pub struct DocumentsQuery {
    pub project: Option<String>,
    /// Searches titles and content instead of listing.
    pub q: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct CreateDocumentBody {
    pub title: String,
    /// Name or ID of the project the document belongs to.
    pub project: String,
    #[serde(default)]
    pub content: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct UpdateDocumentBody {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    /// `updatedAt` from an earlier read; a different current value fails with `409 conflict`.
    #[serde(default)]
    pub expected_updated_at: Option<String>,
}

/// `GET /api/v1/documents` — lists documents without content, or searches them with `?q=`.
pub async fn list_documents_handler(
    State(state): State<Arc<ApiState>>,
    Query(params): Query<DocumentsQuery>,
) -> Result<Json<Value>, ApiError> {
    if let Some(q) = params.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let limit = params.limit.unwrap_or(20).clamp(1, 100);
        let hits = state
            .service
            .search_documents(q, limit)
            .await
            .map_err(map_domain_error)?;
        return Ok(Json(json!({
            "ok": true,
            "query": q,
            "count": hits.len(),
            "hits": hits,
        })));
    }
    let documents = state
        .service
        .list_documents(params.project.as_deref())
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": documents.len(),
        "documents": documents,
    })))
}

/// `GET /api/v1/documents/{id}` — a document with its Markdown content.
pub async fn get_document_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Query(params): Query<RefreshQuery>,
) -> Result<Json<Value>, ApiError> {
    let document = if params.refresh.unwrap_or(false) {
        state.service.refresh_document(&id).await
    } else {
        state.service.get_document(&id).await
    }
    .map_err(map_domain_error)?;
    Ok(Json(json!({ "ok": true, "document": document })))
}

/// `POST /api/v1/documents`
pub async fn create_document_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<CreateDocumentBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    require_json_content_type(&headers)?;
    let req = CreateDocumentRequest {
        title: body.title,
        content: body.content,
        project: body.project,
    };
    let document = state
        .service
        .create_document(&req)
        .await
        .map_err(map_domain_error)?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "ok": true, "document": document })),
    ))
}

/// `PATCH /api/v1/documents/{id}`
pub async fn patch_document_handler(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdateDocumentBody>,
) -> Result<Json<Value>, ApiError> {
    require_json_content_type(&headers)?;
    let req = UpdateDocumentRequest {
        title: body.title,
        content: body.content,
        expected_updated_at: body.expected_updated_at,
    };
    let document = state
        .service
        .update_document(&id, &req)
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({ "ok": true, "document": document })))
}

/// `GET /api/v1/views`
pub async fn views_handler(State(state): State<Arc<ApiState>>) -> Result<Json<Value>, ApiError> {
    let views = state
        .service
        .list_custom_views()
        .await
        .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": views.len(),
        "views": views,
    })))
}

/// `GET /api/v1/views/{id}/issues` — the issues a saved view selects.
pub async fn view_issues_handler(
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Query(params): Query<RefreshQuery>,
) -> Result<Json<Value>, ApiError> {
    let issues = if params.refresh.unwrap_or(false) {
        state.service.refresh_view_issues(&id).await
    } else {
        state.service.get_view_issues(&id).await
    }
    .map_err(map_domain_error)?;
    Ok(Json(json!({
        "ok": true,
        "count": issues.len(),
        "issues": issues,
    })))
}
