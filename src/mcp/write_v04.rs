use bitefoundry_mcp::{Args, McpError};
use serde_json::{json, Value};

use super::read_extra::internal;
use crate::service::LinearService;

pub(super) async fn create_issues(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["issues"])?;
    let issues = args
        .get("issues")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            McpError::invalid_params("'issues' must be an array of IssueCreateInput objects")
        })?;
    let created = service
        .batch_create_issues(issues)
        .await
        .map_err(internal)?;
    Ok(json!({ "ok": true, "count": created.len(), "issues": created }))
}
