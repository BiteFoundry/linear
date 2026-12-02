//! Dispatchers for the 12 read-only Linear MCP tools of v0.1; the 8 added in v0.2.0 are in
//! [`super::read_extra`].

use bitefoundry_mcp::{Args, McpError};
use serde_json::{json, Value};

use super::read_extra::tool_err;
use crate::{
    models::LinearIssue,
    service::{IssueListQuery, LinearService},
};

/// Executes a read-only MCP tool by name. Returns `None` if `name` is not a read-only tool.
pub async fn dispatch_read_tool(
    service: &LinearService,
    name: &str,
    args: &Args<'_>,
) -> Option<Result<Value, McpError>> {
    match name {
        "whoami" => Some(tool_whoami(service, args).await),
        "list_teams" => Some(tool_list_teams(service, args).await),
        "list_workflow_states" => Some(tool_list_workflow_states(service, args).await),
        "list_cycles" => Some(tool_list_cycles(service, args).await),
        "list_projects" => Some(tool_list_projects(service, args).await),
        "list_labels" => Some(tool_list_labels(service, args).await),
        "list_issues" => Some(tool_list_issues(service, args).await),
        "list_my_issues" => Some(tool_list_my_issues(service, args).await),
        "list_triage" => Some(tool_list_triage(service, args).await),
        "get_issue" => Some(tool_get_issue(service, args).await),
        "search_issues" => Some(tool_search_issues(service, args).await),
        "get_rate_limit_status" => Some(tool_rate_limit_status(service, args)),
        _ => None,
    }
}

async fn tool_whoami(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[])?;
    let ctx = service.whoami().await.map_err(tool_err)?;
    Ok(json!({
        "ok": true,
        "demo": service.is_demo(),
        "viewer": ctx.viewer,
        "organization": ctx.organization,
    }))
}

async fn tool_list_teams(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[])?;
    let teams = service.list_teams().await.map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": teams.len(), "teams": teams }))
}

async fn tool_list_workflow_states(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["team"])?;
    let team = args.optional_str("team")?;
    let states = service
        .list_workflow_states(team.as_deref())
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": states.len(), "states": states }))
}

async fn tool_list_cycles(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["team"])?;
    let team = args.optional_str("team")?;
    let cycles = service
        .list_cycles(team.as_deref())
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": cycles.len(), "cycles": cycles }))
}

async fn tool_list_projects(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[])?;
    let projects = service.list_projects().await.map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": projects.len(), "projects": projects }))
}

async fn tool_list_labels(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["team"])?;
    let team = args.optional_str("team")?;
    let labels = service
        .list_labels(team.as_deref())
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "count": labels.len(), "labels": labels }))
}

async fn tool_list_issues(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[
        "team",
        "state",
        "assignee",
        "priority",
        "cycle",
        "project",
        "label",
        "limit",
        "created_by_me",
    ])?;
    let priority = match args.optional_i64("priority")? {
        Some(p) if (0..=4).contains(&p) => Some(p as i32),
        Some(p) => {
            return Err(McpError::invalid_params(format!(
                "'priority' must be between 0 and 4, got {p}"
            )));
        }
        None => None,
    };
    let query = IssueListQuery {
        team: args.optional_str("team")?,
        state: args.optional_str("state")?,
        assignee: args.optional_str("assignee")?,
        priority,
        cycle: args.optional_str("cycle")?,
        project: args.optional_str("project")?,
        label: args.optional_str("label")?,
        mine: false,
        triage: false,
        include_archived: false,
        created_by_me: args.optional_bool("created_by_me")?.unwrap_or(false),
        limit: args.bounded_usize("limit", 50, 1, 200)?,
        ..Default::default()
    };
    let issues = service.list_issues(&query).await.map_err(tool_err)?;
    Ok(issue_summaries(&issues))
}

async fn tool_list_my_issues(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["team", "limit"])?;
    let team = args.optional_str("team")?;
    let limit = args.bounded_usize("limit", 50, 1, 200)?;
    let issues = service
        .list_my_issues(team.as_deref(), limit)
        .await
        .map_err(tool_err)?;
    Ok(issue_summaries(&issues))
}

async fn tool_list_triage(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["team", "limit"])?;
    let team = args.optional_str("team")?;
    let limit = args.bounded_usize("limit", 50, 1, 200)?;
    let issues = service
        .list_triage(team.as_deref(), limit)
        .await
        .map_err(tool_err)?;
    Ok(issue_summaries(&issues))
}

fn issue_summaries(issues: &[LinearIssue]) -> Value {
    json!({ "ok": true, "count": issues.len(), "issues": issues.iter().map(issue_summary).collect::<Vec<_>>() })
}

fn issue_summary(issue: &LinearIssue) -> Value {
    json!({
        "id": issue.id,
        "identifier": issue.identifier,
        "title": issue.title,
        "state_name": issue.state_name,
        "state_type": issue.state_type,
        "priority": issue.priority,
        "team_key": issue.team_key,
        "assignee_name": issue.assignee_name,
        "project_name": issue.project_name,
        "cycle_name": issue.cycle_name,
        "label_names": issue.label_names,
        "due_date": issue.due_date,
        "updated_at": issue.updated_at,
        "url": issue.url,
    })
}

async fn tool_get_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "refresh"])?;
    let key = args.required_str("issue")?;
    let detail = if args.optional_bool("refresh")?.unwrap_or(false) {
        service.refresh_issue(&key).await
    } else {
        service.get_issue(&key).await
    }
    .map_err(tool_err)?;
    Ok(json!({
        "ok": true,
        "issue": detail.issue,
        "comments": detail.comments,
        "sub_issues": detail.sub_issues,
        "relations": detail.relations,
        "attachments": detail.attachments,
        "reactions": detail.reactions,
    }))
}

async fn tool_search_issues(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["query", "team", "limit"])?;
    let query = args.required_str("query")?;
    let team = args.optional_str("team")?;
    let limit = args.bounded_usize("limit", 25, 1, 200)?;
    let hits = service
        .search_issues(&query, team.as_deref(), limit)
        .await
        .map_err(tool_err)?;
    Ok(json!({ "ok": true, "query": query, "count": hits.len(), "hits": hits }))
}

fn tool_rate_limit_status(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&[])?;
    Ok(json!({
        "ok": true,
        "demo": service.is_demo(),
        "rate_limit": service.rate_limit_status(),
    }))
}
