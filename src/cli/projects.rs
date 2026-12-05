//! CLI handlers for `linear projects`.

use anyhow::Result;
use bitefoundry_runtime::cli::{read_required_text_input, read_text_input};
use serde_json::json;

use super::{
    args::{ProjectCreateArgs, ProjectUpdateArgs, ProjectsAction},
    args_extra::{
        LinkAction, MilestonesAction, ProjectLabelsAction, ProjectLinkArgs, ProjectStatusAction,
    },
    format::{print_json, OutputOptions},
    format_extra::{print_project_detail, print_project_line, print_project_updates},
    workspace::handle_projects,
};
use crate::{
    models::{CodedError, MilestoneInput, ProjectHealth},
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
                    "content": detail.overview.content,
                    "members": detail.overview.members,
                    "external_links": detail.overview.external_links,
                    "label_ids": detail.overview.label_ids,
                    "label_names": detail.overview.label_names,
                    "scope_history": detail.overview.scope_history,
                    "completed_scope_history": detail.overview.completed_scope_history,
                }))
            } else {
                print_project_detail(&detail);
                Ok(())
            }
        }
        ProjectsAction::Create(args) => cmd_create(service, args, out).await,
        ProjectsAction::Update(args) => cmd_update(service, args, out).await,
        ProjectsAction::Updates {
            action: Some(action),
            ..
        } => cmd_updates(service, action, out).await,
        ProjectsAction::Updates {
            project,
            action: None,
        } => {
            let project =
                project.ok_or_else(|| CodedError::invalid_argument("Pass a project name or ID"))?;
            let updates = service.refresh_project(&project).await?.updates;
            if out.json {
                print_json(&json!({ "ok": true, "count": updates.len(), "updates": updates }))
            } else {
                print_project_updates(&updates);
                Ok(())
            }
        }
        ProjectsAction::Delete { project, confirm } => {
            require_confirm(confirm, "delete the project")?;
            let project = service.delete_project(&project).await?;
            if out.json {
                print_json(&json!({ "ok": true, "project": project }))
            } else {
                print_project_line("Deleted", &project);
                Ok(())
            }
        }
        ProjectsAction::Unarchive { project } => {
            let project = service.unarchive_project(&project).await?;
            if out.json {
                print_json(&json!({ "ok": true, "project": project }))
            } else {
                print_project_line("Restored", &project);
                Ok(())
            }
        }
        ProjectsAction::Link(action) => cmd_link(service, action, out).await,
        ProjectsAction::Labels { action } => {
            let labels = if let Some(ProjectLabelsAction::Create { name, color }) = action {
                let label = service
                    .create_project_label(&name, color.as_deref())
                    .await?;
                if out.json {
                    return print_json(&json!({ "ok": true, "label": label }));
                }
                vec![label]
            } else {
                service.list_project_labels().await?
            };
            if out.json {
                print_json(&json!({ "ok": true, "count": labels.len(), "labels": labels }))
            } else {
                for label in &labels {
                    println!("{}  {}  {}", label.id, label.name, label.color);
                }
                Ok(())
            }
        }
        ProjectsAction::AddLabel { project, label } => {
            cmd_label(service, &project, &label, true, out).await
        }
        ProjectsAction::RemoveLabel { project, label } => {
            cmd_label(service, &project, &label, false, out).await
        }
        ProjectsAction::Milestones(action) => cmd_milestones(service, action, out).await,
        ProjectsAction::PostUpdate {
            project,
            body,
            body_file,
            health,
        } => {
            let body = read_required_text_input(body.as_deref(), body_file.as_deref(), "body")?;
            cmd_post_update(service, &project, &body, health.as_deref(), out).await
        }
    }
}

async fn cmd_link(
    service: &LinearService,
    args: ProjectLinkArgs,
    out: OutputOptions,
) -> Result<()> {
    let id = args.link_id.as_deref();
    let (label, url) = (args.label.as_deref(), args.url.as_deref());
    let project = &args.project;
    let link = match (args.action, id) {
        (LinkAction::Delete, Some(id)) => {
            require_confirm(args.confirm, "delete the project link")?;
            service.delete_project_link(project, id).await?
        }
        (LinkAction::Add, None) | (LinkAction::Edit, Some(_)) => {
            service.save_project_link(project, id, label, url).await?
        }
        _ => {
            return Err(CodedError::invalid_argument(
                "LINK_ID is required only for edit and delete",
            )
            .into())
        }
    };
    if out.json {
        return print_json(&json!({ "ok": true, "link": link }));
    }
    println!("{}  {}  {}", link.id, link.label, link.url);
    Ok(())
}

async fn cmd_create(
    service: &LinearService,
    args: ProjectCreateArgs,
    out: OutputOptions,
) -> Result<()> {
    let req = CreateProjectRequest {
        name: args.name,
        description: read_text_input(
            args.description.as_deref(),
            args.description_file.as_deref(),
        )?,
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
        description: read_text_input(
            args.description.as_deref(),
            args.description_file.as_deref(),
        )?,
        lead: args.lead,
        status: args.status,
        target_date: args.target_date,
        start_date: args.start_date,
        expected_updated_at: args.expected_updated_at,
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
    let health = parse_health(health)?;
    let update = service.post_project_update(project, body, health).await?;
    if out.json {
        print_json(&json!({ "ok": true, "update": update }))
    } else {
        println!("Posted update to {project}:");
        print_project_updates(std::slice::from_ref(&update));
        Ok(())
    }
}

fn parse_health(spec: Option<&str>) -> Result<Option<ProjectHealth>> {
    spec.map(|value| {
        ProjectHealth::parse(value).ok_or_else(|| {
            CodedError::invalid_argument(format!(
                "health must be on-track, at-risk, or off-track, got `{value}`"
            ))
            .into()
        })
    })
    .transpose()
}

pub(super) fn require_confirm(confirm: bool, action: &str) -> Result<()> {
    if !confirm {
        return Err(CodedError::invalid_argument(format!("Pass --confirm to {action}")).into());
    }
    Ok(())
}

async fn cmd_label(
    service: &LinearService,
    project: &str,
    label: &str,
    add: bool,
    out: OutputOptions,
) -> Result<()> {
    service.set_project_label(project, label, add).await?;
    if out.json {
        return print_json(&json!({ "ok": true, "project": project, "label": label }));
    }
    println!(
        "{} {label} {} {project}",
        if add { "Added" } else { "Removed" },
        if add { "to" } else { "from" }
    );
    Ok(())
}

async fn cmd_milestones(
    service: &LinearService,
    action: MilestonesAction,
    out: OutputOptions,
) -> Result<()> {
    let (verb, milestone) = match action {
        MilestonesAction::Create {
            project,
            name,
            target_date,
            description,
            description_file,
        } => (
            "Created",
            service
                .create_milestone(
                    &project,
                    MilestoneInput {
                        name: Some(name),
                        target_date,
                        description: read_text_input(
                            description.as_deref(),
                            description_file.as_deref(),
                        )?,
                    },
                )
                .await?,
        ),
        MilestonesAction::Update {
            milestone_id,
            name,
            target_date,
        } => (
            "Updated",
            service
                .update_milestone(
                    &milestone_id,
                    MilestoneInput {
                        name,
                        target_date,
                        description: None,
                    },
                )
                .await?,
        ),
        MilestonesAction::Delete {
            milestone_id,
            confirm,
        } => {
            require_confirm(confirm, "delete the milestone")?;
            service.delete_milestone(&milestone_id).await?;
            return report_id("Deleted milestone", "milestone_id", &milestone_id, out);
        }
    };
    if out.json {
        print_json(&json!({ "ok": true, "milestone": milestone }))
    } else {
        println!("{verb} milestone {} ({})", milestone.name, milestone.id);
        Ok(())
    }
}

async fn cmd_updates(
    service: &LinearService,
    action: ProjectStatusAction,
    out: OutputOptions,
) -> Result<()> {
    match action {
        ProjectStatusAction::Edit {
            update_id,
            body,
            body_file,
            health,
        } => {
            let body = read_required_text_input(body.as_deref(), body_file.as_deref(), "body")?;
            let update = service
                .edit_project_update(&update_id, &body, parse_health(health.as_deref())?)
                .await?;
            if out.json {
                print_json(&json!({ "ok": true, "update": update }))
            } else {
                print_project_updates(&[update]);
                Ok(())
            }
        }
        ProjectStatusAction::Archive { update_id, confirm } => {
            require_confirm(confirm, "archive the project update")?;
            service.archive_project_update(&update_id).await?;
            report_id("Archived project update", "update_id", &update_id, out)
        }
    }
}

fn report_id(message: &str, key: &str, id: &str, out: OutputOptions) -> Result<()> {
    if out.json {
        return print_json(&json!({ "ok": true, (key): id }));
    }
    println!("{message} {id}");
    Ok(())
}
