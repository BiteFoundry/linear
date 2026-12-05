//! Dispatchers for the 10 write MCP tools added in v0.2.0, plus `update_project` and
//! `edit_comment`. `unlink_issues` and `archive_notification` remove something and only run with
//! a literal `confirm: true`.

use bitefoundry_mcp::{Args, McpError};
use serde_json::{json, Value};

use super::{
    read_extra::tool_err,
    write::{parse_optional_f64, parse_optional_priority},
};
use crate::{
    models::{IssueRelationKind, ProjectHealth},
    service::{
        documents::DocumentTarget, LinearService, UpdateDocumentRequest, UpdateIssueRequest,
        UpdateProjectRequest,
    },
};

/// Executes one of the v0.2.0 write tools. Returns `None` if `name` is not one of them.
pub async fn dispatch_extra_write_tool(
    service: &LinearService,
    name: &str,
    args: &Args<'_>,
) -> Option<Result<Value, McpError>> {
    match name {
        "update_issues" => Some(tool_update_issues(service, args).await),
        "unarchive_issue" => Some(tool_unarchive_issue(service, args).await),
        "link_issues" => Some(tool_link_issues(service, args).await),
        "unlink_issues" => Some(tool_unlink_issues(service, args).await),
        "attach_link" => Some(tool_attach_link(service, args).await),
        "mark_notification_read" => Some(tool_mark_notification_read(service, args).await),
        "archive_notification" => Some(tool_archive_notification(service, args).await),
        "post_project_update" => Some(tool_post_project_update(service, args).await),
        "create_document" => Some(tool_create_document(service, args).await),
        "update_document" => Some(tool_update_document(service, args).await),
        "update_project" => Some(tool_update_project(service, args).await),
        "edit_comment" => Some(tool_edit_comment(service, args).await),
        _ => None,
    }
}

async fn tool_update_issues(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[
        "issues", "state", "priority", "assignee", "cycle", "project", "labels", "estimate",
        "due_date",
    ])?;
    let keys = args.required_str_array("issues")?;
    let req = UpdateIssueRequest {
        state: args.optional_str("state")?,
        priority: parse_optional_priority(args)?,
        assignee: args.optional_str("assignee")?,
        cycle: args.optional_str("cycle")?,
        project: args.optional_str("project")?,
        labels: args.optional_str_array("labels")?,
        estimate: parse_optional_f64(args, "estimate")?,
        due_date: args.optional_str("due_date")?,
        ..Default::default()
    };
    if req.is_empty() {
        return Err(McpError::invalid_params(
            "update_issues requires at least one field to modify",
        ));
    }
    let issues = service.update_issues(&keys, &req).await.map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": issues.len(), "issues": issues }))
}

async fn tool_unarchive_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue"])?;
    let key = args.required_str("issue")?;
    let outcome = service.unarchive_issue(&key).await.map_err(tool_err)?;
    Ok(json!({
        "ok": true,
        "id": outcome.id,
        "identifier": outcome.identifier,
        "archived": outcome.archived,
    }))
}

async fn tool_link_issues(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "other", "kind"])?;
    let key = args.required_str("issue")?;
    let other = args.required_str("other")?;
    let spec = args.optional_str("kind")?;
    let spec = spec.as_deref().unwrap_or("related");
    let kind = IssueRelationKind::parse(spec).ok_or_else(|| {
        McpError::invalid_params(format!(
            "'kind' must be blocks, blocked_by, duplicate_of, duplicated_by, or related, got '{spec}'"
        ))
    })?;
    let relation = service
        .link_issues(&key, kind, &other)
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "relation": relation }))
}

async fn tool_unlink_issues(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["relation_id", "confirm"])?;
    args.required_true("confirm")?;
    let id = args.required_str("relation_id")?;
    service.unlink_issues(&id).await.map_err(tool_err)?;
    Ok(json!({ "ok": true, "id": id, "removed": true }))
}

async fn tool_attach_link(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "url", "title"])?;
    let key = args.required_str("issue")?;
    let url = args.required_str("url")?;
    let title = args.optional_str("title")?;
    let attachment = service
        .attach_link(&key, &url, title.as_deref())
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "attachment": attachment }))
}

async fn tool_mark_notification_read(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["notification", "read"])?;
    let id = args.required_str("notification")?;
    let read = args.optional_bool("read")?.unwrap_or(true);
    let notification = service
        .set_notification_read(&id, read)
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "notification": notification }))
}

async fn tool_archive_notification(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["notification", "confirm"])?;
    args.required_true("confirm")?;
    let id = args.required_str("notification")?;
    service.archive_notification(&id).await.map_err(tool_err)?;
    Ok(json!({ "ok": true, "id": id, "archived": true }))
}

async fn tool_post_project_update(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["project", "body", "health"])?;
    let project = args.required_str("project")?;
    let body = args.required_text("body")?;
    let health = match args.optional_str("health")? {
        Some(spec) => Some(ProjectHealth::parse(&spec).ok_or_else(|| {
            McpError::invalid_params(format!(
                "'health' must be on_track, at_risk, or off_track, got '{spec}'"
            ))
        })?),
        None => None,
    };
    let update = service
        .post_project_update(&project, &body, health)
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "update": update }))
}

async fn tool_create_document(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["title", "project", "issue", "content"])?;
    let target = match (args.get("project"), args.get("issue")) {
        (Some(_), None) => DocumentTarget::Project(args.required_str("project")?),
        (None, Some(_)) => DocumentTarget::Issue(args.required_str("issue")?),
        _ => {
            return Err(McpError::invalid_params(
                "provide exactly one of 'project' or 'issue'",
            ))
        }
    };
    let title = args.required_str("title")?;
    let content = args.optional_text("content")?;
    let document = service
        .create_document_for(&target, &title, content.as_deref())
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "document": document }))
}

async fn tool_update_document(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["document", "title", "content", "expected_updated_at"])?;
    let spec = args.required_str("document")?;
    let req = UpdateDocumentRequest {
        title: args.optional_str("title")?,
        content: args.optional_text("content")?,
        expected_updated_at: args.optional_str("expected_updated_at")?,
    };
    if req.title.is_none() && req.content.is_none() {
        return Err(McpError::invalid_params(
            "update_document requires a title or content",
        ));
    }
    let document = service
        .update_document(&spec, &req)
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "document": document }))
}

async fn tool_update_project(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[
        "project",
        "name",
        "description",
        "lead",
        "status",
        "target_date",
        "start_date",
        "expected_updated_at",
    ])?;
    let spec = args.required_str("project")?;
    let req = UpdateProjectRequest {
        name: args.optional_str("name")?,
        description: args.optional_text("description")?,
        lead: args.optional_str("lead")?,
        status: args.optional_str("status")?,
        target_date: args.optional_str("target_date")?,
        start_date: args.optional_str("start_date")?,
        expected_updated_at: args.optional_str("expected_updated_at")?,
    };
    let project = service
        .update_project(&spec, &req)
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "project": project }))
}

async fn tool_edit_comment(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["comment", "body"])?;
    let comment_id = args.required_str("comment")?;
    let body = args.required_text("body")?;
    let comment = service
        .edit_comment(&comment_id, &body)
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "comment": comment }))
}
