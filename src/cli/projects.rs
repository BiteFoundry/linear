//! CLI handlers for `linear projects`.

use anyhow::Result;
use serde_json::json;

use super::{
    args::{ProjectCreateArgs, ProjectUpdateArgs, ProjectsAction},
    format::{print_json, OutputOptions},
    format_extra::{print_project_detail, print_project_line, print_project_updates},
    workspace::handle_projects,
};
use crate::{
    models::{CodedError, ProjectHealth},
    service::{CreateProjectRequest, LinearService, UpdateProjectRequest},
};

/// Dispatches `linear projects [subcommand]`; no subcommand lists the projects.
pub async fn handle_projects_action(
    service: &LinearService,
    action: Option<ProjectsAction>,
    out: OutputOptions,
) -> Result<()> {
    match action.unwrap_or(ProjectsAction::List) {
        ProjectsAction::List => handle_projects(service, out).await,
        ProjectsAction::Get { project } => {
            let detail = service.refresh_project(&project).await?;
            if out.json {
                print_json(&json!({
                    "ok": true,
                    "project": detail.project,
                    "milestones": detail.milestones,
                    "updates": detail.updates,
                }))
            } else {
                print_project_detail(&detail);
                Ok(())
            }
        }
        ProjectsAction::Create(args) => cmd_create(service, args, out).await,
        ProjectsAction::Update(args) => cmd_update(service, args, out).await,
        ProjectsAction::Updates { project } => {
            let updates = service.refresh_project(&project).await?.updates;
            if out.json {
                print_json(&json!({ "ok": true, "count": updates.len(), "updates": updates }))
            } else {
                print_project_updates(&updates);
                Ok(())
            }
        }
        ProjectsAction::PostUpdate {
            project,
            body,
            health,
        } => cmd_post_update(service, &project, &body, health.as_deref(), out).await,
    }
}

async fn cmd_create(
    service: &LinearService,
    args: ProjectCreateArgs,
    out: OutputOptions,
) -> Result<()> {
    let req = CreateProjectRequest {
        name: args.name,
        description: args.description,
        teams: args.team,
        lead: args.lead,
        status: args.status,
        target_date: args.target_date,
        start_date: args.start_date,
    };
    let project = service.create_project(&req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "project": project }))
    } else {
        print_project_line("Created", &project);
        Ok(())
    }
}

async fn cmd_update(
    service: &LinearService,
    args: ProjectUpdateArgs,
    out: OutputOptions,
) -> Result<()> {
    let req = UpdateProjectRequest {
        name: args.name,
        description: args.description,
        lead: args.lead,
        status: args.status,
        target_date: args.target_date,
        start_date: args.start_date,
    };
    let project = service.update_project(&args.project, &req).await?;
    if out.json {
        print_json(&json!({ "ok": true, "project": project }))
    } else {
        print_project_line("Updated", &project);
        Ok(())
    }
}

async fn cmd_post_update(
    service: &LinearService,
    project: &str,
    body: &str,
    health: Option<&str>,
    out: OutputOptions,
) -> Result<()> {
    let health = match health {
        Some(spec) => Some(ProjectHealth::parse(spec).ok_or_else(|| {
            CodedError::invalid_argument(format!(
                "health must be on-track, at-risk, or off-track, got `{spec}`"
            ))
        })?),
        None => None,
    };
    let update = service.post_project_update(project, body, health).await?;
    if out.json {
        print_json(&json!({ "ok": true, "update": update }))
    } else {
        println!("Posted update to {project}:");
        print_project_updates(std::slice::from_ref(&update));
        Ok(())
    }
}
