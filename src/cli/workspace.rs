//! CLI handlers for workspace inspection, offline search, and sync commands.

use anyhow::Result;
use serde_json::json;

use super::format::{
    print_cycles, print_json, print_labels, print_projects, print_search_hits, print_states,
    print_sync_summary, print_teams, OutputOptions,
};
use crate::service::LinearService;

pub async fn handle_search(
    service: &LinearService,
    query: &str,
    team: Option<&str>,
    limit: usize,
    out: OutputOptions,
) -> Result<()> {
    let hits = service.search_issues(query, team, limit).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "query": query,
            "count": hits.len(),
            "hits": hits,
        }))?;
    } else {
        print_search_hits(&hits, out);
    }
    Ok(())
}

pub async fn handle_members(
    service: &LinearService,
    user: Option<&str>,
    out: OutputOptions,
) -> Result<()> {
    let members = service.list_members_workload(user).await?;
    if out.json {
        return print_json(&json!({ "ok": true, "count": members.len(), "members": members }));
    }
    for member in members {
        let status = if member.active { "active" } else { "inactive" };
        println!(
            "{}  {}  {}  cached_open_issues={}",
            member.id, member.display_name, status, member.cached_open_issues
        );
    }
    Ok(())
}

pub async fn handle_teams(service: &LinearService, out: OutputOptions) -> Result<()> {
    let teams = service.list_teams().await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "count": teams.len(),
            "teams": teams,
        }))?;
    } else {
        print_teams(&teams);
    }
    Ok(())
}

pub async fn handle_states(
    service: &LinearService,
    team: Option<&str>,
    out: OutputOptions,
) -> Result<()> {
    let states = service.list_workflow_states(team).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "count": states.len(),
            "states": states,
        }))?;
    } else {
        print_states(&states);
    }
    Ok(())
}

pub async fn handle_cycles(
    service: &LinearService,
    team: Option<&str>,
    out: OutputOptions,
) -> Result<()> {
    let cycles = service.list_cycles(team).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "count": cycles.len(),
            "cycles": cycles,
        }))?;
    } else {
        print_cycles(&cycles);
    }
    Ok(())
}

pub async fn handle_projects(service: &LinearService, out: OutputOptions) -> Result<()> {
    let projects = service.list_projects().await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "count": projects.len(),
            "projects": projects,
        }))?;
    } else {
        print_projects(&projects);
    }
    Ok(())
}

pub async fn handle_labels(
    service: &LinearService,
    team: Option<&str>,
    out: OutputOptions,
) -> Result<()> {
    let labels = service.list_labels(team).await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "count": labels.len(),
            "labels": labels,
        }))?;
    } else {
        print_labels(&labels);
    }
    Ok(())
}

pub async fn handle_sync(service: &LinearService, out: OutputOptions) -> Result<()> {
    let summary = service.sync_now().await?;
    if out.json {
        print_json(&json!({
            "ok": true,
            "sync": summary,
        }))?;
    } else {
        print_sync_summary(&summary);
    }
    Ok(())
}
