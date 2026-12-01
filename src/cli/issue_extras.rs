//! CLI handlers for the issue subcommands beyond the basic edit set: `batch`, `unarchive`,
//! `branch`, `sub-issues`, `link`, `unlink`, and `react`.

use anyhow::Result;
use serde_json::json;

use super::{
    args::IssueBatchArgs,
    format::{issues_json, print_issues, print_json, OutputOptions},
};
use crate::{
    models::{CodedError, IssueRelationKind},
    service::{LinearService, UpdateIssueRequest},
};

pub async fn cmd_from_url(
    service: &LinearService,
    url: &str,
    include_archived: bool,
    out: OutputOptions,
) -> Result<()> {
    let matches = service.find_issues_by_url(url, include_archived).await?;
    let (attachments, issues): (Vec<_>, Vec<_>) = matches.into_iter().unzip();
    if out.json {
        let count = issues.len();
        let issues = issues_json(&issues);
        return print_json(
            &json!({ "ok": true, "count": count, "issues": issues, "attachments": attachments }),
        );
    }
    print_issues(&issues, out);
    Ok(())
}
pub async fn cmd_batch(
    service: &LinearService,
    args: IssueBatchArgs,
    out: OutputOptions,
) -> Result<()> {
    let req = UpdateIssueRequest {
        state: args.state,
        priority: args.priority,
        assignee: args.assignee,
        cycle: args.cycle,
        project: args.project,
        labels: args.labels,
        estimate: args.estimate,
        due_date: args.due,
        ..Default::default()
    };
    let issues = service.update_issues(&args.ids, &req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "count": issues.len(), "issues": issues_json(&issues) }))
    } else {
        println!("Updated {} issues:", issues.len());
        print_issues(&issues, out);
        Ok(())
    }
}

pub async fn cmd_unarchive(
    service: &LinearService,
    id_or_key: &str,
    out: OutputOptions,
) -> Result<()> {
    let outcome = service.unarchive_issue(id_or_key).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "id": outcome.id,
            "identifier": outcome.identifier,
            "archived": outcome.archived,
        }))
    } else {
        println!(
            "Restored {} (archived={})",
            outcome.identifier, outcome.archived
        );
        Ok(())
    }
}

/// Prints only the branch name, so `git switch -c "$(linear issues branch ENG-12)"` works.
pub async fn cmd_branch(
    service: &LinearService,
    id_or_key: &str,
    out: OutputOptions,
) -> Result<()> {
    let issue = service.get_issue(id_or_key).await?.issue;
    let Some(branch) = issue.branch_name.filter(|b| !b.is_empty()) else {
        return Err(CodedError::not_found(format!(
            "{} has no branch name cached; run `linear sync` first",
            issue.identifier
        ))
        .into());
    };
    if out.json {
        print_json(&json!({
            "ok": true,
            "identifier": issue.identifier,
            "branch_name": branch,
        }))
    } else {
        println!("{branch}");
        Ok(())
    }
}

pub async fn cmd_sub_issues(
    service: &LinearService,
    id_or_key: &str,
    out: OutputOptions,
) -> Result<()> {
    let detail = service.get_issue(id_or_key).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "parent": detail.issue.identifier,
            "count": detail.sub_issues.len(),
            "sub_issues": issues_json(&detail.sub_issues),
        }))
    } else {
        print_issues(&detail.sub_issues, out);
        Ok(())
    }
}

pub async fn cmd_link(
    service: &LinearService,
    id_or_key: &str,
    other: &str,
    kind: &str,
    out: OutputOptions,
) -> Result<()> {
    let kind = IssueRelationKind::parse(kind).ok_or_else(|| {
        CodedError::invalid_argument(format!(
            "--kind must be blocks, blocked-by, duplicate-of, duplicated-by, or related, got `{kind}`"
        ))
    })?;
    let relation = service.link_issues(id_or_key, kind, other).await?;
    if out.json {
        print_json(&json!({ "ok": true, "relation": relation }))
    } else {
        println!(
            "Linked: {id_or_key} {} {} ({})",
            relation.kind.label().to_lowercase(),
            relation.other_identifier,
            relation.id
        );
        Ok(())
    }
}

pub async fn cmd_unlink(
    service: &LinearService,
    relation_id: &str,
    out: OutputOptions,
) -> Result<()> {
    service.unlink_issues(relation_id).await?;
    if out.json {
        print_json(&json!({ "ok": true, "id": relation_id, "removed": true }))
    } else {
        println!("Removed relation {relation_id}");
        Ok(())
    }
}

pub async fn cmd_react(
    service: &LinearService,
    id_or_key: &str,
    emoji: &str,
    out: OutputOptions,
) -> Result<()> {
    let reaction = service.react_to_issue(id_or_key, emoji).await?;
    if out.json {
        print_json(&json!({ "ok": true, "reaction": reaction }))
    } else {
        println!("Reacted to {id_or_key} with :{}:", reaction.emoji);
        Ok(())
    }
}
