//! CLI handlers for `linear issues <list|get|create|update|move|comment|archive>`.

use anyhow::Result;
use serde_json::json;

use super::{
    args::{IssueCreateArgs, IssueListArgs, IssueMoveArgs, IssueUpdateArgs, IssuesAction},
    format::{print_comment, print_issue_detail, print_issues, print_json, OutputOptions},
};
use crate::{
    models::CodedError,
    service::{CreateIssueRequest, IssueListQuery, LinearService, UpdateIssueRequest},
};

/// Dispatches `linear issues <subcommand>`.
pub async fn handle_issues(
    service: &LinearService,
    action: IssuesAction,
    out: OutputOptions,
) -> Result<()> {
    match action {
        IssuesAction::List(args) => cmd_list(service, args, out).await,
        IssuesAction::Get { id_or_key } => cmd_get(service, &id_or_key, out).await,
        IssuesAction::Create(args) => cmd_create(service, args, out).await,
        IssuesAction::Update(args) => cmd_update(service, args, out).await,
        IssuesAction::Move(args) => cmd_move(service, args, out).await,
        IssuesAction::Comment { id_or_key, body } => {
            cmd_comment(service, &id_or_key, &body, out).await
        }
        IssuesAction::Archive { id_or_key, confirm } => {
            cmd_archive(service, &id_or_key, confirm, out).await
        }
    }
}

async fn cmd_list(service: &LinearService, args: IssueListArgs, out: OutputOptions) -> Result<()> {
    let query = IssueListQuery {
        team: args.team,
        state: args.state,
        assignee: args.assignee,
        priority: args.priority,
        cycle: args.cycle,
        project: args.project,
        label: None,
        mine: args.mine,
        triage: args.triage,
        include_archived: false,
        limit: args.limit,
    };
    let issues = service.list_issues(&query).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "count": issues.len(),
            "issues": issues,
        }))?;
    } else {
        print_issues(&issues, out);
    }
    Ok(())
}

async fn cmd_get(service: &LinearService, id_or_key: &str, out: OutputOptions) -> Result<()> {
    let detail = service.get_issue(id_or_key).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "issue": detail.issue,
            "comments": detail.comments,
            "sub_issues": detail.sub_issues,
        }))?;
    } else {
        print_issue_detail(&detail, out);
    }
    Ok(())
}

async fn cmd_create(
    service: &LinearService,
    args: IssueCreateArgs,
    out: OutputOptions,
) -> Result<()> {
    let req = CreateIssueRequest {
        team: args.team,
        title: args.title,
        description: args.description,
        priority: args.priority,
        state: args.state,
        assignee: args.assignee,
        cycle: args.cycle,
        project: args.project,
        parent: None,
        labels: args.labels,
        estimate: args.estimate,
        due_date: None,
    };
    let created = service.create_issue(&req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "issue": created }))?;
    } else {
        println!(
            "Created {} [{}] {}",
            created.identifier, created.state_name, created.title
        );
    }
    Ok(())
}

async fn cmd_update(
    service: &LinearService,
    args: IssueUpdateArgs,
    out: OutputOptions,
) -> Result<()> {
    let req = UpdateIssueRequest {
        title: args.title,
        description: args.description,
        state: args.state,
        priority: args.priority,
        assignee: args.assignee,
        cycle: args.cycle,
        project: args.project,
        parent: args.parent,
        labels: None,
        estimate: args.estimate,
        due_date: None,
    };
    let updated = service.update_issue(&args.id_or_key, &req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "issue": updated }))?;
    } else {
        println!(
            "Updated {} [{}] {}",
            updated.identifier, updated.state_name, updated.title
        );
    }
    Ok(())
}

async fn cmd_move(service: &LinearService, args: IssueMoveArgs, out: OutputOptions) -> Result<()> {
    let req = UpdateIssueRequest {
        state: args.state,
        cycle: args.cycle,
        project: args.project,
        parent: args.parent,
        ..Default::default()
    };
    if req.is_empty() {
        return Err(CodedError::invalid_argument(
            "`linear issues move` requires at least one of --state, --cycle, --project, or --parent",
        )
        .into());
    }
    let updated = service.update_issue(&args.id_or_key, &req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "issue": updated }))?;
    } else {
        println!(
            "Moved {} -> state={} cycle={} project={}",
            updated.identifier,
            updated.state_name,
            updated.cycle_name.as_deref().unwrap_or("-"),
            updated.project_name.as_deref().unwrap_or("-"),
        );
    }
    Ok(())
}

async fn cmd_comment(
    service: &LinearService,
    id_or_key: &str,
    body: &str,
    out: OutputOptions,
) -> Result<()> {
    let comment = service.add_comment(id_or_key, body).await?;
    if out.json {
        print_json(&json!({ "ok": true, "comment": comment }))?;
    } else {
        println!("Comment added to {id_or_key}:");
        print_comment(&comment);
    }
    Ok(())
}

async fn cmd_archive(
    service: &LinearService,
    id_or_key: &str,
    confirm: bool,
    out: OutputOptions,
) -> Result<()> {
    if !confirm {
        return Err(CodedError::invalid_argument(format!(
            "Refusing to archive {id_or_key} without --confirm. Re-run with `linear issues archive {id_or_key} --confirm`."
        ))
        .into());
    }
    let outcome = service.archive_issue(id_or_key).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "id": outcome.id,
            "identifier": outcome.identifier,
            "archived": outcome.archived,
        }))?;
    } else {
        println!(
            "Archived {} (archived={})",
            outcome.identifier, outcome.archived
        );
    }
    Ok(())
}
