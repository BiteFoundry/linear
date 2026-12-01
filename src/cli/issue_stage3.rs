use anyhow::Result;
use clap::Subcommand;
use serde_json::json;

use super::format::{issue_json, print_issues, print_json, OutputOptions};
use crate::{
    models::{CodedError, IssueAttachment, IssueTemplate},
    service::LinearService,
};

#[derive(Debug, Subcommand)]
pub enum CommentsAction {
    /// Resolve the thread rooted at this comment.
    Resolve { comment_id: String },
    /// Reopen the thread rooted at this comment.
    Unresolve { comment_id: String },
}

pub(super) async fn cmd_comments(
    service: &LinearService,
    action: CommentsAction,
    out: OutputOptions,
) -> Result<()> {
    let (id, resolved) = match action {
        CommentsAction::Resolve { comment_id } => (comment_id, true),
        CommentsAction::Unresolve { comment_id } => (comment_id, false),
    };
    let comment = service.set_comment_resolved(&id, resolved).await?;
    if out.json {
        return print_json(&json!({ "ok": true, "comment": comment }));
    }
    let action = if resolved { "Resolved" } else { "Reopened" };
    println!("{action} thread {id}");
    Ok(())
}

pub(super) async fn cmd_history(
    service: &LinearService,
    id: &str,
    limit: u32,
    out: OutputOptions,
) -> Result<()> {
    let history = service.get_issue_history(id, limit).await?;
    if out.json {
        return print_json(&json!({ "ok": true, "history": history }));
    }
    if history.is_empty() {
        println!("No activity for {id}.");
    }
    for entry in history {
        println!("{} · {}", entry.created_at, entry.actor);
        for change in entry.changes {
            println!("  {change}");
        }
    }
    Ok(())
}

pub(super) async fn cmd_current(
    service: &LinearService,
    branch: Option<&str>,
    out: OutputOptions,
) -> Result<()> {
    let issue = service.current_branch_issue(branch).await?;
    if out.json {
        return print_json(&json!({ "ok": true, "issue": issue_json(&issue) }));
    }
    print_issues(&[issue], out);
    Ok(())
}

pub(super) async fn cmd_templates(
    service: &LinearService,
    team: Option<&str>,
    out: OutputOptions,
) -> Result<()> {
    let templates = service.list_templates(team).await?;
    if out.json {
        return print_json(&json!({ "ok": true, "templates": templates }));
    }
    if templates.is_empty() {
        println!("No issue templates.");
    }
    for t in templates {
        println!("{} ({})", t.name, t.id);
        if let Some(description) = t.description {
            println!("  {description}");
        }
    }
    Ok(())
}

pub(super) async fn find_template(
    service: &LinearService,
    team: Option<&str>,
    spec: Option<&str>,
) -> Result<Option<IssueTemplate>> {
    let Some(spec) = spec else {
        return Ok(None);
    };
    let templates = service.list_templates(team).await?;
    let template = templates.iter().find(|t| t.id == spec).or_else(|| {
        templates
            .iter()
            .filter(|t| t.name.eq_ignore_ascii_case(spec))
            .min_by_key(|t| t.team_id.is_none())
    });
    template
        .cloned()
        .map(Some)
        .ok_or_else(|| CodedError::not_found(format!("Template not found: {spec}")).into())
}

pub(super) fn print_attachment(
    id: &str,
    attachment: &IssueAttachment,
    out: OutputOptions,
) -> Result<()> {
    if out.json {
        return print_json(&json!({ "ok": true, "attachment": attachment }));
    }
    println!(
        "Attached to {id}: {} <{}>",
        attachment.title, attachment.url
    );
    Ok(())
}
