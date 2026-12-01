use bitefoundry_mcp::{Args, McpError};
use serde_json::{json, Value};

use super::read_extra::internal;
use crate::{models::MilestoneInput, service::LinearService};

pub(super) async fn dispatch(
    service: &LinearService,
    name: &str,
    args: &Args<'_>,
) -> Option<Result<Value, McpError>> {
    match name {
        "subscribe_issue" => Some(subscribe_issue(service, args).await),
        "add_issue_label" => Some(set_issue_label(service, args, true).await),
        "remove_issue_label" => Some(set_issue_label(service, args, false).await),
        "mark_all_notifications_read" => Some(mark_all_notifications_read(service, args).await),
        "create_milestone" => Some(create_milestone(service, args).await),
        "update_milestone" => Some(update_milestone(service, args).await),
        "delete_issue" => Some(delete_issue(service, args).await),
        "archive_all_notifications" => Some(archive_all_notifications(service, args).await),
        "delete_milestone" => Some(delete_milestone(service, args).await),
        _ => None,
    }
}

async fn subscribe_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "subscribed"])?;
    let key = args.required_str("issue")?;
    let subscribed = args.optional_bool("subscribed")?.unwrap_or(true);
    let issue = if subscribed {
        service.subscribe_issue(&key).await
    } else {
        service.unsubscribe_issue(&key).await
    }
    .map_err(internal)?;
    Ok(json!({ "ok": true, "issue": issue, "subscribed": subscribed }))
}

async fn set_issue_label(
    service: &LinearService,
    args: &Args<'_>,
    add: bool,
) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "label"])?;
    let key = args.required_str("issue")?;
    let label = args.required_str("label")?;
    let issue = if add {
        service.add_issue_label(&key, &label).await
    } else {
        service.remove_issue_label(&key, &label).await
    }
    .map_err(internal)?;
    Ok(json!({ "ok": true, "issue": issue }))
}

async fn mark_all_notifications_read(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&[])?;
    service
        .mark_all_notifications_read()
        .await
        .map_err(internal)?;
    Ok(json!({ "ok": true }))
}

async fn create_milestone(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["project", "name", "target_date", "description"])?;
    let project = args.required_str("project")?;
    let input = MilestoneInput {
        name: Some(args.required_str("name")?),
        target_date: args.optional_str("target_date")?,
        description: args.optional_text("description")?,
    };
    let milestone = service
        .create_milestone(&project, input)
        .await
        .map_err(internal)?;
    Ok(json!({ "ok": true, "milestone": milestone }))
}

async fn update_milestone(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["milestone", "name", "target_date", "description"])?;
    let id = args.required_str("milestone")?;
    let input = MilestoneInput {
        name: args.optional_str("name")?,
        target_date: args.optional_str("target_date")?,
        description: args.optional_text("description")?,
    };
    let milestone = service
        .update_milestone(&id, input)
        .await
        .map_err(internal)?;
    Ok(json!({ "ok": true, "milestone": milestone }))
}

async fn delete_issue(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["issue", "confirm"])?;
    args.required_true("confirm")?;
    let key = args.required_str("issue")?;
    let outcome = service.delete_issue(&key).await.map_err(internal)?;
    Ok(json!({ "ok": true, "id": outcome.id, "identifier": outcome.identifier, "deleted": true }))
}

async fn archive_all_notifications(
    service: &LinearService,
    args: &Args<'_>,
) -> Result<Value, McpError> {
    args.reject_unknown(&["confirm"])?;
    args.required_true("confirm")?;
    service
        .archive_all_notifications()
        .await
        .map_err(internal)?;
    Ok(json!({ "ok": true }))
}

async fn delete_milestone(service: &LinearService, args: &Args<'_>) -> Result<Value, McpError> {
    args.reject_unknown(&["milestone", "confirm"])?;
    args.required_true("confirm")?;
    let id = args.required_str("milestone")?;
    service.delete_milestone(&id).await.map_err(internal)?;
    Ok(json!({ "ok": true, "id": id, "deleted": true }))
}
