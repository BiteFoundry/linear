use bitefoundry_mcp::{Args, McpError};
use clap::ValueEnum;
use serde_json::{json, Value};

use super::read_extra::internal;
use crate::{
    linear::SemanticSearchType,
    service::{resolve, LinearService},
};

pub(super) async fn dispatch(
    service: &LinearService,
    name: &str,
    args: &Args<'_>,
) -> Option<Result<Value, McpError>> {
    match name {
        "find_issues_by_url" => Some(find_issues_by_url(service, args).await),
        "semantic_search" => Some(semantic_search(service, args).await),
        "suggest_issue_filter" => Some(suggest_issue_filter(service, args).await),
        "list_agent_sessions" => Some(list_agent_sessions(service, args).await),
        "get_agent_session" => Some(get_agent_session(service, args).await),
        "list_release_pipelines" => Some(list_release_pipelines(service, args).await),
        "list_releases" => Some(list_releases(service, args).await),
        "get_release" => Some(get_release(service, args).await),
        "list_release_notes" => Some(list_release_notes(service, args).await),
        _ => None,
    }
}

async fn find_issues_by_url(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["url", "include_archived"])?;
    let url = args.required_str("url")?;
    let matches = service
        .find_issues_by_url(&url, include_archived(args)?)
        .await
        .map_err(internal)?;
    let (attachments, issues): (Vec<_>, Vec<_>) = matches.into_iter().unzip();
    Ok(json!({ "count": issues.len(), "issues": issues, "attachments": attachments }))
}

async fn semantic_search(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["query", "types", "limit", "include_archived"])?;
    let query = args.required_str("query")?;
    let types = args
        .optional_str_array("types")?
        .unwrap_or_default()
        .iter()
        .map(|kind| SemanticSearchType::from_str(kind, false).map_err(McpError::invalid_params))
        .collect::<Result<Vec<_>, _>>()?;
    let limit = args.optional_usize("limit")?.unwrap_or(20);
    let hits = service
        .semantic_search(&query, &types, limit, include_archived(args)?)
        .await
        .map_err(internal)?;
    Ok(json!({ "count": hits.len(), "hits": hits }))
}

async fn suggest_issue_filter(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["prompt", "team", "project", "execute", "limit"])?;
    let prompt = args.required_str("prompt")?;
    let team = args.optional_str("team")?;
    let project = args.optional_str("project")?;
    let limit = args.optional_usize("limit")?;
    let execute = args.optional_bool("execute")?.unwrap_or(limit.is_some());
    if team.is_some() || project.is_some() {
        service.list_teams().await.map_err(internal)?;
    }
    let team = team
        .map(|spec| resolve::resolve_team(service.storage(), &spec).map(|team| team.id))
        .transpose()
        .map_err(internal)?;
    let project = project
        .map(|spec| resolve::resolve_project(service.storage(), &spec).map(|project| project.id))
        .transpose()
        .map_err(internal)?;
    if execute {
        let issues = service
            .search_issues_by_filter_prompt(
                &prompt,
                team.as_deref(),
                project.as_deref(),
                limit.unwrap_or(25),
            )
            .await
            .map_err(internal)?;
        Ok(json!({ "count": issues.len(), "issues": issues }))
    } else {
        let suggestion = service
            .suggest_issue_filter(&prompt, team.as_deref(), project.as_deref())
            .await
            .map_err(internal)?;
        Ok(json!(suggestion))
    }
}

async fn list_agent_sessions(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["limit", "include_archived"])?;
    let limit = args.optional_usize("limit")?.unwrap_or(20);
    let sessions = service
        .list_agent_sessions(limit, include_archived(args)?)
        .await
        .map_err(internal)?;
    Ok(json!({ "count": sessions.len(), "sessions": sessions }))
}

async fn get_agent_session(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["id_or_slug", "activities_limit"])?;
    let id = args.required_str("id_or_slug")?;
    let limit = args.optional_usize("activities_limit")?.unwrap_or(20);
    let session = service
        .get_agent_session(&id, limit)
        .await
        .map_err(internal)?;
    Ok(json!({ "session": session }))
}

async fn list_release_pipelines(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["include_archived"])?;
    let pipelines = service
        .list_release_pipelines_with_archived(include_archived(args)?)
        .await
        .map_err(internal)?;
    Ok(json!({ "count": pipelines.len(), "pipelines": pipelines }))
}

async fn list_releases(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["pipeline", "include_archived"])?;
    let pipeline = args.optional_str("pipeline")?;
    let releases = service
        .list_releases(pipeline.as_deref(), include_archived(args)?)
        .await
        .map_err(internal)?;
    Ok(json!({ "count": releases.len(), "releases": releases }))
}

async fn get_release(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["id_or_slug"])?;
    let id = args.required_str("id_or_slug")?;
    let release = service.get_release(&id).await.map_err(internal)?;
    Ok(json!({ "release": release }))
}

async fn list_release_notes(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["pipeline", "release", "include_archived"])?;
    let pipeline = args.optional_str("pipeline")?;
    let release = args.optional_str("release")?;
    let notes = service
        .list_release_notes_with_archived(
            pipeline.as_deref(),
            release.as_deref(),
            include_archived(args)?,
        )
        .await
        .map_err(internal)?;
    Ok(json!({ "count": notes.len(), "notes": notes }))
}

fn include_archived(args: &Args<'_>) -> Result<bool, McpError> {
    Ok(args.optional_bool("include_archived")?.unwrap_or_default())
}
