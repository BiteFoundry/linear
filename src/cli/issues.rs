//! CLI handlers for `linear issues <subcommand>`; the newer subcommands live in
//! [`super::issue_extras`].

use anyhow::Result;
use bitefoundry_runtime::cli::{read_required_text_input, read_text_input};
use serde_json::json;

use super::{
    args::{IssueCreateArgs, IssueListArgs, IssueMoveArgs, IssueUpdateArgs, IssuesAction},
    format::{
        issue_json, issues_json, print_comment, print_issue_detail, print_issues, print_json,
        print_projects, OutputOptions,
    },
    format_extra::print_documents,
    issue_extras as extras, issue_stage3 as stage3,
};
use crate::{
    linear::SemanticSearchType,
    models::{CodedError, LinearIssue},
    service::{
        resolve, search::SearchScope, CreateIssueRequest, IssueListQuery, LinearService,
        UpdateIssueRequest,
    },
};

pub(super) async fn handle_semantic_search(
    service: &LinearService,
    query: &str,
    types: &[SemanticSearchType],
    limit: usize,
    include_archived: bool,
    out: OutputOptions,
) -> Result<()> {
    let hits = service
        .semantic_search(query, types, limit, include_archived)
        .await?;
    if out.json {
        return print_json(
            &json!({ "ok": true, "query": query, "count": hits.len(), "hits": hits }),
        );
    }
    if hits.is_empty() {
        println!("No matches found.");
    }
    for hit in hits {
        let (kind, label) = hit.display();
        println!("{kind:<12} {label}");
    }
    Ok(())
}

pub(super) async fn handle_filter_prompt(
    service: &LinearService,
    prompt: &str,
    team: Option<String>,
    project: Option<String>,
    limit: usize,
    out: OutputOptions,
) -> Result<()> {
    if team.is_some() || project.is_some() {
        service.list_teams().await?;
    }
    let team = team
        .map(|spec| resolve::resolve_team(service.storage(), &spec).map(|t| t.id))
        .transpose()?;
    let project = project
        .map(|spec| resolve::resolve_project(service.storage(), &spec).map(|p| p.id))
        .transpose()?;
    let issues = service
        .search_issues_by_filter_prompt(prompt, team.as_deref(), project.as_deref(), limit)
        .await?;
    print_issue_results(&issues, out)
}

fn print_issue_results(issues: &[LinearIssue], out: OutputOptions) -> Result<()> {
    if out.json {
        print_json(&json!({ "ok": true, "count": issues.len(), "issues": issues_json(issues) }))
    } else {
        print_issues(issues, out);
        Ok(())
    }
}

pub async fn handle_remote_search(
    service: &LinearService,
    query: &str,
    scope: SearchScope,
    limit: usize,
    out: OutputOptions,
) -> Result<()> {
    let results = service.search_remote(query, scope, limit).await?;
    let count = results.issues.len() + results.projects.len() + results.documents.len();
    if out.json {
        return print_json(&json!({
            "ok": true,
            "query": query,
            "count": count,
            "issues": issues_json(&results.issues),
            "projects": results.projects,
            "documents": results.documents,
        }));
    }
    if count == 0 {
        println!("No matches found.");
    }
    if !results.issues.is_empty() {
        println!("Issues");
        for issue in results.issues {
            let archived = if issue.archived { " [archived]" } else { "" };
            println!("{:<12} {}{archived}", issue.identifier, issue.title);
        }
    }
    if !results.projects.is_empty() {
        println!("Projects");
        print_projects(&results.projects);
    }
    if !results.documents.is_empty() {
        println!("Documents");
        print_documents(&results.documents);
    }
    Ok(())
}

/// Dispatches `linear issues <subcommand>`.
pub async fn handle_issues(
    service: &LinearService,
    action: IssuesAction,
    out: OutputOptions,
) -> Result<()> {
    match action {
        IssuesAction::FromUrl {
            url,
            include_archived,
        } => extras::cmd_from_url(service, &url, include_archived, out).await,
        IssuesAction::AttachmentTitle {
            attachment_id,
            title,
        } => {
            let attachment = service
                .update_attachment_title(&attachment_id, &title)
                .await?;
            stage3::print_attachment("Renamed attachment", &attachment, out)
        }
        IssuesAction::Triage { action } => super::triage::handle_triage(service, action, out).await,
        IssuesAction::List(args) => cmd_list(service, args, out).await,
        IssuesAction::Get { id_or_key, refresh } => {
            cmd_get(service, &id_or_key, refresh, out).await
        }
        IssuesAction::Batch(args) => extras::cmd_batch(service, args, out).await,
        IssuesAction::Unarchive { id_or_key } => {
            extras::cmd_unarchive(service, &id_or_key, out).await
        }
        IssuesAction::Branch { id_or_key } => extras::cmd_branch(service, &id_or_key, out).await,
        IssuesAction::SubIssues { id_or_key } => {
            extras::cmd_sub_issues(service, &id_or_key, out).await
        }
        IssuesAction::Link {
            id_or_key,
            other,
            kind,
        } => extras::cmd_link(service, &id_or_key, &other, &kind, out).await,
        IssuesAction::Unlink { relation_id } => {
            extras::cmd_unlink(service, &relation_id, out).await
        }
        IssuesAction::Attach {
            id_or_key,
            url,
            file,
            title,
        } => {
            let attachment = if let Some(path) = file {
                service
                    .upload_attachment(&id_or_key, &path, title.as_deref())
                    .await?
            } else {
                service
                    .attach_link(
                        &id_or_key,
                        url.as_deref().unwrap_or_default(),
                        title.as_deref(),
                    )
                    .await?
            };
            stage3::print_attachment(&format!("Attached to {id_or_key}"), &attachment, out)
        }
        IssuesAction::History { id_or_key, limit } => {
            stage3::cmd_history(service, &id_or_key, limit, out).await
        }
        IssuesAction::Current { branch } => {
            stage3::cmd_current(service, branch.as_deref(), out).await
        }
        IssuesAction::Comments { action } => stage3::cmd_comments(service, action, out).await,
        IssuesAction::React { id_or_key, emoji } => {
            extras::cmd_react(service, &id_or_key, &emoji, out).await
        }
        action @ (IssuesAction::Subscribe { .. }
        | IssuesAction::Unsubscribe { .. }
        | IssuesAction::Delete { .. }
        | IssuesAction::Remind { .. }
        | IssuesAction::AddLabel { .. }
        | IssuesAction::RemoveLabel { .. }) => {
            super::issue_ops::handle_issue_operation(service, action, out).await
        }
        IssuesAction::Create(args) => cmd_create(service, args, out).await,
        IssuesAction::BatchCreate { from_json } => {
            let input = read_required_text_input(None, Some(&from_json), "--from-json")?;
            let issues: Vec<serde_json::Value> = serde_json::from_str(&input).map_err(|err| {
                CodedError::invalid_argument(format!("Expected a JSON issue array: {err}"))
            })?;
            print_issue_results(&service.batch_create_issues(&issues).await?, out)
        }
        IssuesAction::Update(args) => cmd_update(service, args, out).await,
        IssuesAction::Reorder {
            id_or_key,
            before,
            after,
        } => {
            let place_after = after.is_some();
            let anchor = before.or(after).expect("one placement required by clap");
            let issue = service
                .reorder_issue(&id_or_key, &anchor, place_after)
                .await?;
            if out.json {
                print_json(&json!({ "ok": true, "issue": issue_json(&issue) }))
            } else {
                println!("Reordered {}", issue.identifier);
                Ok(())
            }
        }
        IssuesAction::Move(args) => cmd_move(service, args, out).await,
        IssuesAction::Comment {
            id_or_key,
            body,
            body_file,
        } => {
            let body = read_required_text_input(body.as_deref(), body_file.as_deref(), "body")?;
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
        created_by_me: args.created_by_me,
        subscribed: args.subscribed,
        triage: args.triage,
        include_archived: false,
        limit: args.limit,
    };
    let issues = service.list_issues(&query).await?;
    print_issue_results(&issues, out)
}

async fn cmd_get(
    service: &LinearService,
    id_or_key: &str,
    refresh: bool,
    out: OutputOptions,
) -> Result<()> {
    let detail = if refresh {
        service.refresh_issue(id_or_key).await?
    } else {
        service.get_issue(id_or_key).await?
    };
    if out.json {
        let mut payload = json!({
            "ok": true,
            "issue": issue_json(&detail.issue),
            "comments": detail.comments,
            "sub_issues": issues_json(&detail.sub_issues),
            "relations": detail.relations,
            "attachments": detail.attachments,
            "reactions": detail.reactions,
        });
        if !detail.truncated_collections.is_empty() {
            payload["truncated_collections"] = json!(detail.truncated_collections);
        }
        print_json(&payload)?;
    } else {
        if !detail.truncated_collections.is_empty() {
            println!(
                "Truncated collections: {}",
                detail.truncated_collections.join(", ")
            );
        }
        print_issue_detail(&detail, out);
    }
    Ok(())
}

async fn cmd_create(
    service: &LinearService,
    args: IssueCreateArgs,
    out: OutputOptions,
) -> Result<()> {
    let template =
        stage3::find_template(service, args.team.as_deref(), args.template.as_deref()).await?;
    let defaults = template.as_ref().map(|t| t.defaults()).unwrap_or_default();
    let team = args
        .team
        .or_else(|| template.as_ref().and_then(|t| t.team_id.clone()))
        .ok_or_else(|| CodedError::invalid_argument("Pass --team to use a workspace template"))?;
    let req = CreateIssueRequest {
        template_id: template.map(|t| t.id),
        team,
        title: args.title.or(defaults.title).unwrap_or_default(),
        description: read_text_input(
            args.description.as_deref(),
            args.description_file.as_deref(),
        )?
        .or(defaults.description),
        priority: args.priority.or(defaults.priority),
        state: args.state,
        assignee: args.assignee,
        cycle: args.cycle,
        project: args.project,
        parent: args.parent,
        labels: args.labels.or(defaults.label_ids),
        estimate: args.estimate,
        due_date: args.due,
    };
    let created = service.create_issue(&req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "issue": issue_json(&created) }))?;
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
    let (estimate, clear_estimate) = super::issue_ops::estimate_update(
        service,
        &args.id_or_key,
        args.team.as_deref(),
        args.estimate.as_deref(),
    )
    .await?;
    let req = UpdateIssueRequest {
        title: args.title,
        description: read_text_input(
            args.description.as_deref(),
            args.description_file.as_deref(),
        )?,
        state: args.state,
        priority: args.priority,
        assignee: args.assignee,
        cycle: args.cycle,
        project: args.project,
        parent: args.parent,
        labels: args.labels,
        estimate,
        clear_estimate,
        due_date: args.due,
        team: args.team,
        milestone: args.milestone,
        expected_updated_at: args.expected_updated_at,
        ..Default::default()
    };
    let updated = service.update_issue(&args.id_or_key, &req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "issue": issue_json(&updated) }))?;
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
        team: args.team,
        state: args.state,
        cycle: args.cycle,
        project: args.project,
        parent: args.parent,
        ..Default::default()
    };
    if req.is_empty() {
        return Err(CodedError::invalid_argument(
            "`linear issues move` requires at least one of --team, --state, --cycle, --project, or --parent",
        )
        .into());
    }
    let updated = service.update_issue(&args.id_or_key, &req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "issue": issue_json(&updated) }))?;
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
