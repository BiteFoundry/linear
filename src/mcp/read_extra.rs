//! Dispatchers for the 8 read-only MCP tools added in v0.2.0.

use bitefoundry_mcp::{Args, McpError};
use serde_json::{json, Value};

use crate::{
    models::{CodedError, LinearNotification},
    service::LinearService,
};

pub(super) fn tool_err(err: anyhow::Error) -> McpError {
    match err.downcast_ref::<CodedError>() {
        Some(coded) => McpError::coded(coded.code(), format!("{err:#}")),
        None => McpError::internal(format!("{err:#}")),
    }
}

/// Executes one of the v0.2.0 read-only tools. Returns `None` if `name` is not one of them.
pub async fn dispatch_extra_read_tool(
    service: &LinearService,
    name: &str,
    args: &Args<'_>,
) -> Option<Result<Value, McpError>> {
    match name {
        "list_inbox" => Some(tool_list_inbox(service, args).await),
        "get_project" => Some(tool_get_project(service, args).await),
        "list_documents" => Some(tool_list_documents(service, args).await),
        "get_document" => Some(tool_get_document(service, args).await),
        "search_documents" => Some(tool_search_documents(service, args).await),
        "list_initiatives" => Some(tool_list_initiatives(service, args).await),
        "list_custom_views" => Some(tool_list_custom_views(service, args).await),
        "get_view_issues" => Some(tool_get_view_issues(service, args).await),
        _ => None,
    }
}

async fn tool_list_inbox(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["unread", "include_snoozed"])?;
    let only_unread = args.optional_bool("unread")?.unwrap_or(false);
    let include_snoozed = args.optional_bool("include_snoozed")?.unwrap_or(false);
    let mut notifications = service
        .list_inbox(include_snoozed)
        .await
        .map_err(tool_err)?;
    let unread = notifications.iter().filter(|n| n.is_unread()).count();
    if only_unread {
        notifications.retain(LinearNotification::is_unread);
    }
    Ok(json!({
        "ok": true,
        "count": notifications.len(),
        "unread": unread,
        "notifications": notifications,
    }))
}

async fn tool_get_project(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["project"])?;
    let project = args.required_str("project")?;
    let detail = service.refresh_project(&project).await.map_err(tool_err)?;
    Ok(json!({
        "ok": true,
        "project": detail.project,
        "milestones": detail.milestones,
        "updates": detail.updates,
    }))
}

async fn tool_list_documents(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["project"])?;
    let project = args.optional_str("project")?;
    let documents = service
        .list_documents(project.as_deref())
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": documents.len(), "documents": documents }))
}

async fn tool_get_document(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["document"])?;
    let spec = args.required_str("document")?;
    let document = service.get_document(&spec).await.map_err(tool_err)?;
    Ok(json!({ "ok": true, "document": document }))
}

async fn tool_search_documents(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["query", "limit"])?;
    let query = args.required_str("query")?;
    let limit = args.bounded_usize("limit", 20, 1, 100)?;
    let hits = service
        .search_documents(&query, limit)
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "query": query, "count": hits.len(), "hits": hits }))
}

async fn tool_list_initiatives(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&[])?;
    let initiatives = service.list_initiatives().await.map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": initiatives.len(), "initiatives": initiatives }))
}

async fn tool_list_custom_views(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&[])?;
    let views = service.list_custom_views().await.map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": views.len(), "views": views }))
}

async fn tool_get_view_issues(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["view", "refresh"])?;
    let view = args.required_str("view")?;
    let issues = if args.optional_bool("refresh")?.unwrap_or(false) {
        service.refresh_view_issues(&view).await
    } else {
        service.get_view_issues(&view).await
    }
    .map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": issues.len(), "issues": issues }))
}
