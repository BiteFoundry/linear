//! Terminal and JSON output formatters for `linear` CLI commands.

use anyhow::Result;
use serde::Serialize;

use super::format_extra::print_issue_extras;
use crate::{
    models::{
        priority_label, IssueDetail, IssueSearchHit, LinearComment, LinearCycle, LinearIssue,
        LinearLabel, LinearProject, LinearTeam, RateLimitSnapshot, ViewerContext, WorkflowState,
    },
    service::SyncSummary,
};

/// Active CLI rendering options derived from global flags.
#[derive(Debug, Clone, Copy, Default)]
pub struct OutputOptions {
    pub json: bool,
    pub print: bool,
    pub no_color: bool,
}

impl OutputOptions {
    pub fn use_color(self) -> bool {
        !self.no_color && !self.print && !self.json && std::env::var_os("NO_COLOR").is_none()
    }
}

/// Prints a serialized JSON value to `stdout`.
pub fn print_json<T: Serialize>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

#[derive(Serialize)]
pub(super) struct IssueJson<'a> {
    #[serde(flatten)]
    issue: &'a LinearIssue,
    sla_status: Option<crate::models::sla::SlaStatus>,
}

pub(super) fn issue_json(issue: &LinearIssue) -> IssueJson<'_> {
    IssueJson {
        issue,
        sla_status: crate::models::sla::compute_sla_status(issue, chrono::Utc::now()),
    }
}

pub(super) fn issues_json(issues: &[LinearIssue]) -> Vec<IssueJson<'_>> {
    issues.iter().map(issue_json).collect()
}

/// Formats and prints a compact issue table.
pub fn print_issues(issues: &[LinearIssue], out: OutputOptions) {
    if issues.is_empty() {
        println!("No issues found.");
        return;
    }
    let color = out.use_color();
    for issue in issues {
        let prio = format!("P{}", issue.priority);
        let assignee = issue.assignee_name.as_deref().unwrap_or("Unassigned");
        if color {
            println!(
                "\x1b[1;36m{:<8}\x1b[0m \x1b[33m{:<12}\x1b[0m {:<3} {} \x1b[2m({})\x1b[0m",
                issue.identifier, issue.state_name, prio, issue.title, assignee
            );
        } else {
            println!(
                "{:<8} [{:<11}] {:<3} {} ({})",
                issue.identifier, issue.state_name, prio, issue.title, assignee
            );
        }
    }
}

/// Formats and prints full issue detail (Markdown-friendly in `-p`/`--print` mode).
pub fn print_issue_detail(detail: &IssueDetail, out: OutputOptions) {
    let issue = &detail.issue;
    if out.print {
        println!("# {} — {}", issue.identifier, issue.title);
        println!();
        println!("- **Team**: {}", issue.team_key);
        println!(
            "- **State**: {} ({})",
            issue.state_name,
            issue.state_type.as_str()
        );
        println!(
            "- **Priority**: {} ({})",
            issue.priority,
            priority_label(issue.priority)
        );
        println!(
            "- **Assignee**: {}",
            issue.assignee_name.as_deref().unwrap_or("Unassigned")
        );
        if let Some(ref cycle) = issue.cycle_name {
            println!("- **Cycle**: {cycle}");
        }
        if let Some(ref project) = issue.project_name {
            println!("- **Project**: {project}");
        }
        if !issue.label_names.is_empty() {
            println!("- **Labels**: {}", issue.label_names.join(", "));
        }
        if let Some(est) = issue.estimate {
            println!("- **Estimate**: {est}");
        }
        if let Some(ref due) = issue.due_date {
            println!("- **Due**: {due}");
        }
        if let Some(ref parent) = issue.parent_identifier {
            println!("- **Parent**: {parent}");
        }
        if let Some(ref branch) = issue.branch_name {
            println!("- **Branch**: {branch}");
        }
        if let Some(ref url) = issue.url {
            println!("- **URL**: {url}");
        }
        if let Some(ref desc) = issue.description {
            if !desc.trim().is_empty() {
                println!("\n{desc}");
            }
        }
        if !detail.sub_issues.is_empty() {
            println!("\n## Sub-issues ({})", detail.sub_issues.len());
            for sub in &detail.sub_issues {
                println!("- {} [{}] {}", sub.identifier, sub.state_name, sub.title);
            }
        }
        print_issue_extras(detail, "- ", |name, count| format!("## {name} ({count})"));
        if !detail.comments.is_empty() {
            println!("\n## Comments ({})", detail.comments.len());
            for c in &detail.comments {
                let author = c.user_name.as_deref().unwrap_or("Unknown");
                println!("\n### {author} ({})\n{}", c.created_at, c.body);
            }
        }
        return;
    }

    println!("{} — {}", issue.identifier, issue.title);
    println!(
        "  state={} | priority={} ({}) | team={} | assignee={}",
        issue.state_name,
        issue.priority,
        priority_label(issue.priority),
        issue.team_key,
        issue.assignee_name.as_deref().unwrap_or("Unassigned")
    );
    if let Some(ref cycle) = issue.cycle_name {
        println!("  cycle={cycle}");
    }
    if let Some(ref project) = issue.project_name {
        println!("  project={project}");
    }
    if !issue.label_names.is_empty() {
        println!("  labels={}", issue.label_names.join(", "));
    }
    if !issue.subscriber_names.is_empty() {
        println!("  subscribers={}", issue.subscriber_names.join(", "));
    }
    let extra_fields: Vec<String> = [
        ("creator", &issue.creator_name),
        ("milestone", &issue.project_milestone_name),
        ("due", &issue.due_date),
        ("parent", &issue.parent_identifier),
        ("branch", &issue.branch_name),
    ]
    .iter()
    .filter_map(|(name, value)| value.as_ref().map(|v| format!("{name}={v}")))
    .collect();
    if !extra_fields.is_empty() {
        println!("  {}", extra_fields.join(" | "));
    }
    if let Some(ref desc) = issue.description {
        if !desc.trim().is_empty() {
            println!("\n{desc}");
        }
    }
    if !detail.sub_issues.is_empty() {
        println!("\nSub-issues ({}):", detail.sub_issues.len());
        for sub in &detail.sub_issues {
            println!("  {} [{}] {}", sub.identifier, sub.state_name, sub.title);
        }
    }
    print_issue_extras(detail, "  ", |name, count| format!("{name} ({count}):"));
    if !detail.comments.is_empty() {
        println!("\nComments ({}):", detail.comments.len());
        for c in &detail.comments {
            print_comment(c);
        }
    }
}

pub fn print_comment(c: &LinearComment) {
    let author = c.user_name.as_deref().unwrap_or("Unknown");
    println!("  [{}] {}: {}", c.created_at, author, c.body);
}

pub fn print_search_hits(hits: &[IssueSearchHit], out: OutputOptions) {
    if hits.is_empty() {
        println!("No matching issues found.");
        return;
    }
    let color = out.use_color();
    for hit in hits {
        if color {
            println!(
                "\x1b[1;36m{:<8}\x1b[0m [{}] {} — \x1b[2m{}\x1b[0m",
                hit.issue.identifier, hit.issue.state_name, hit.issue.title, hit.snippet
            );
        } else {
            println!(
                "{:<8} [{}] {} — {}",
                hit.issue.identifier, hit.issue.state_name, hit.issue.title, hit.snippet
            );
        }
    }
}

pub fn print_teams(teams: &[LinearTeam]) {
    if teams.is_empty() {
        println!("No teams found.");
        return;
    }
    for team in teams {
        let desc = team.description.as_deref().unwrap_or("");
        println!("{:<6} {:<24} {}", team.key, team.name, desc);
    }
}

pub fn print_states(states: &[WorkflowState]) {
    if states.is_empty() {
        println!("No workflow states found.");
        return;
    }
    for st in states {
        println!(
            "{:<14} {:<10} {:<10} {}",
            st.name,
            st.state_type.as_str(),
            st.team_id,
            st.color
        );
    }
}

pub fn print_cycles(cycles: &[LinearCycle]) {
    if cycles.is_empty() {
        println!("No cycles found.");
        return;
    }
    for c in cycles {
        let active = if c.is_active { "active" } else { "past" };
        println!(
            "{:<12} {:<6} {:>3}%  {}",
            c.id,
            active,
            (c.progress * 100.0).round() as i64,
            c.display_label()
        );
        if let Some(scope) = c.scope_history.last() {
            let done = c
                .completed_scope_history
                .last()
                .copied()
                .unwrap_or_default();
            println!("  Scope {scope}  Done {done}");
        }
    }
}

pub fn print_projects(projects: &[LinearProject]) {
    if projects.is_empty() {
        println!("No projects found.");
        return;
    }
    for p in projects {
        println!(
            "{:<14} {:<10} {:>3}%  {}",
            p.id,
            p.state,
            (p.progress * 100.0).round() as i64,
            p.name
        );
    }
}

pub fn print_labels(labels: &[LinearLabel]) {
    if labels.is_empty() {
        println!("No labels found.");
        return;
    }
    for l in labels {
        let scope = l.team_id.as_deref().unwrap_or("workspace");
        println!("{:<18} {:<10} {}", l.name, l.color, scope);
    }
}

pub fn print_sync_summary(summary: &SyncSummary) {
    let mode = if summary.demo { "demo" } else { "live" };
    println!(
        "Sync complete ({mode}): teams={} states={} cycles={} projects={} labels={} users={} pages={} issues_upserted={}",
        summary.teams,
        summary.workflow_states,
        summary.cycles,
        summary.projects,
        summary.labels,
        summary.users,
        summary.pages_fetched,
        summary.issues_upserted,
    );
    if let Some(ref cursor) = summary.new_cursor {
        println!("  cursor={cursor}");
    }
}

pub fn print_whoami(ctx: &ViewerContext, rate_limit: &RateLimitSnapshot) {
    println!(
        "{} ({}) — {} [{}]",
        ctx.viewer.display_name,
        ctx.viewer.email.as_deref().unwrap_or("no email"),
        ctx.organization.name,
        ctx.organization.url_key
    );
    if let Some(rem) = rate_limit.requests_remaining {
        println!(
            "  rate_limit: requests_remaining={rem}/{:?}, complexity_remaining={:?}/{:?}",
            rate_limit.requests_limit, rate_limit.complexity_remaining, rate_limit.complexity_limit
        );
    }
}
