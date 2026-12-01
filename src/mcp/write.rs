//! Dispatchers for the 8 write Linear MCP tools of v0.1 (including `confirm: true` gated
//! `archive_issue`); the 10 added in v0.2.0 are in [`super::write_extra`].

use bitefoundry_mcp::{Args, McpError};
use serde_json::{json, Value};

use crate::service::{CreateIssueRequest, LinearService, UpdateIssueRequest};

/// Executes a mutating MCP tool by name. Returns `None` if `name` is not a write tool.
pub async fn dispatch_write_tool(
    service: &LinearService,
    name: &str,
    args: &Args<'_>,
) -> Option<Result<Value, McpError>> {
    match name {
        "create_issue" => Some(tool_create_issue(service, args).await),
        "update_issue" => Some(tool_update_issue(service, args).await),
        "transition_issue" => Some(tool_transition_issue(service, args).await),
        "assign_issue" => Some(tool_assign_issue(service, args).await),
        "move_issue_to_cycle" => Some(tool_move_to_cycle(service, args).await),
        "move_issue_to_project" => Some(tool_move_to_project(service, args).await),
        "add_comment" => Some(tool_add_comment(service, args).await),
        "archive_issue" => Some(tool_archive_issue(service, args).await),
        _ => None,
    }
}

pub(super) fn parse_optional_priority(args: &Args<'_>) -> Result<Option<i32>, McpError> {
    match args.optional_i64("priority")? {
        Some(p) if (0..=4).contains(&p) => Ok(Some(p as i32)),
        Some(p) => Err(McpError::invalid_params(format!(
            "'priority' must be between 0 and 4, got {p}"
        ))),
        None => Ok(None),
    }
}

pub(super) fn parse_optional_f64(args: &Args<'_>, key: &str) -> Result<Option<f64>, McpError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| McpError::invalid_params(format!("'{key}' must be a finite number"))),
    }
}

async fn tool_create_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[
        "team",
        "title",
        "description",
        "priority",
        "state",
        "assignee",
        "cycle",
        "project",
        "parent",
        "labels",
        "estimate",
        "due_date",
    ])?;
    let req = CreateIssueRequest {
        template_id: None,
        team: args.required_str("team")?,
        title: args.required_str("title")?,
        description: args.optional_text("description")?,
        priority: parse_optional_priority(args)?,
        state: args.optional_str("state")?,
        assignee: args.optional_str("assignee")?,
        cycle: args.optional_str("cycle")?,
        project: args.optional_str("project")?,
        parent: args.optional_str("parent")?,
        labels: args.optional_str_array("labels")?,
        estimate: parse_optional_f64(args, "estimate")?,
        due_date: args.optional_str("due_date")?,
    };
    let issue = service
        .create_issue(&req)
        .await
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
    Ok(json!({ "ok": true, "issue": issue }))
}

async fn tool_update_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[
        "issue",
        "title",
        "description",
        "priority",
        "state",
        "assignee",
        "cycle",
        "project",
        "parent",
        "labels",
        "estimate",
        "due_date",
    ])?;
    let key = args.required_str("issue")?;
    let req = UpdateIssueRequest {
        title: args.optional_str("title")?,
        description: args.optional_text("description")?,
        state: args.optional_str("state")?,
        priority: parse_optional_priority(args)?,
        assignee: args.optional_str("assignee")?,
        cycle: args.optional_str("cycle")?,
        project: args.optional_str("project")?,
        parent: args.optional_str("parent")?,
        labels: args.optional_str_array("labels")?,
        estimate: parse_optional_f64(args, "estimate")?,
        due_date: args.optional_str("due_date")?,
        ..Default::default()
    };
    if req.is_empty() {
        return Err(McpError::invalid_params(
            "update_issue requires at least one field to modify",
        ));
    }
    let issue = service
        .update_issue(&key, &req)
        .await
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
    Ok(json!({ "ok": true, "issue": issue }))
}

async fn tool_transition_issue(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "state"])?;
    let key = args.required_str("issue")?;
    let state = args.required_str("state")?;
    let issue = service
        .transition_issue(&key, &state)
        .await
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
    Ok(json!({ "ok": true, "issue": issue }))
}

async fn tool_assign_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "assignee"])?;
    let key = args.required_str("issue")?;
    let assignee = args.required_str("assignee")?;
    let issue = service
        .assign_issue(&key, &assignee)
        .await
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
    Ok(json!({ "ok": true, "issue": issue }))
}

async fn tool_move_to_cycle(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "cycle"])?;
    let key = args.required_str("issue")?;
    let cycle = args.required_str("cycle")?;
    let issue = service
        .move_issue_to_cycle(&key, &cycle)
        .await
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
    Ok(json!({ "ok": true, "issue": issue }))
}

async fn tool_move_to_project(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "project"])?;
    let key = args.required_str("issue")?;
    let project = args.required_str("project")?;
    let issue = service
        .move_issue_to_project(&key, &project)
        .await
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
    Ok(json!({ "ok": true, "issue": issue }))
}

async fn tool_add_comment(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "body"])?;
    let key = args.required_str("issue")?;
    let body = args.required_text("body")?;
    let comment = service
        .add_comment(&key, &body)
        .await
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
    Ok(json!({ "ok": true, "comment": comment }))
}

async fn tool_archive_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "confirm"])?;
    args.required_true("confirm")?;
    let key = args.required_str("issue")?;
    let outcome = service
        .archive_issue(&key)
        .await
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
    Ok(json!({
        "ok": true,
        "id": outcome.id,
        "identifier": outcome.identifier,
        "archived": outcome.archived,
    }))
}
