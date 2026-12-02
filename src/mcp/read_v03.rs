use bitefoundry_mcp::{Args, McpError};
use clap::ValueEnum;
use serde_json::{json, Value};

use super::read_extra::tool_err;
use crate::service::{search::SearchScope, LinearService};

pub(super) async fn dispatch(
    service: &LinearService,
    name: &str,
    args: &Args<'_>,
) -> Option<Result<Value, McpError>> {
    match name {
        "search_remote" => Some(search_remote(service, args).await),
        "get_branch_issue" => Some(get_branch_issue(service, args).await),
        _ => None,
    }
}

async fn search_remote(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["query", "scope", "limit"])?;
    let query = args.required_str("query")?;
    let scope = args.optional_str("scope")?;
    let scope = SearchScope::from_str(scope.as_deref().unwrap_or("all"), false)
        .map_err(McpError::invalid_params)?;
    let limit = args.optional_usize("limit")?.unwrap_or_default();
    let results = service
        .search_remote(&query, scope, limit)
        .await
        .map_err(tool_err)?;
    Ok(json!(results))
}

async fn get_branch_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["branch"])?;
    let branch = args.optional_str("branch")?;
    let issue = service
        .current_branch_issue(branch.as_deref())
        .await
        .map_err(tool_err)?;
    Ok(json!({ "issue": issue }))
}
