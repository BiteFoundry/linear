use anyhow::Result;
use serde::Serialize;
use serde_json::json;

use super::{
    args_extra::{AgentAction, AgentSessionsAction, ReleasesAction},
    format::{print_json, OutputOptions},
};
use crate::{
    models::v04::{AgentActivityContent, AgentSession, Release, ReleaseNote},
    service::LinearService,
};

pub(super) async fn handle_agent(
    service: &LinearService,
    action: AgentAction,
    out: OutputOptions,
) -> Result<()> {
    let AgentAction::Sessions(action) = action;
    match action {
        AgentSessionsAction::List {
            limit,
            include_archived,
        } => {
            let sessions = service.list_agent_sessions(limit, include_archived).await?;
            print_list("sessions", &sessions, agent_line, out)
        }
        AgentSessionsAction::Get {
            id,
            activities_limit,
        } => {
            let detail = service.get_agent_session(&id, activities_limit).await?;
            if out.json {
                return print_json(&json!({ "ok": true, "session": detail }));
            }
            println!("{}", agent_line(&detail.session));
            if let Some(summary) = detail.session.summary {
                println!("{summary}");
            }
            for activity in detail.activities.nodes {
                let (kind, text) = match activity.content {
                    AgentActivityContent::Response { body } => ("response", body),
                    AgentActivityContent::Error { body, .. } => ("error", body),
                    AgentActivityContent::Action { mut action, result } => {
                        if let Some(result) = result {
                            action.push_str(&format!(" ({result})"));
                        }
                        ("action", action)
                    }
                    AgentActivityContent::Prompt { body, .. } => ("prompt", body),
                    AgentActivityContent::Elicitation { body } => ("elicitation", body),
                    AgentActivityContent::Thought { body } => ("thought", body),
                };
                println!("{} [{kind}] {text}", activity.created_at);
            }
            Ok(())
        }
    }
}

pub(super) async fn handle_releases(
    service: &LinearService,
    action: ReleasesAction,
    out: OutputOptions,
) -> Result<()> {
    match action {
        ReleasesAction::Pipelines => {
            let pipelines = service.list_release_pipelines().await?;
            print_list(
                "pipelines",
                &pipelines,
                |p| format!("{} {} [{}]", p.id, p.name, p.kind),
                out,
            )
        }
        ReleasesAction::List {
            pipeline,
            include_archived,
        } => {
            let releases = service
                .list_releases(pipeline.as_deref(), include_archived)
                .await?;
            print_list("releases", &releases, release_line, out)
        }
        ReleasesAction::Get { id } => {
            let detail = service.get_release(&id).await?;
            if out.json {
                return print_json(&json!({ "ok": true, "release": detail }));
            }
            println!("{}\n{}", release_line(&detail.release), detail.release.url);
            for issue in detail.issues.nodes {
                println!("{} {}", issue.identifier, issue.title);
            }
            Ok(())
        }
        ReleasesAction::Notes { pipeline, release } => {
            let notes = service
                .list_release_notes(pipeline.as_deref(), release.as_deref())
                .await?;
            print_list("notes", &notes, note_line, out)
        }
        ReleasesAction::Note { id } => {
            let detail = service.get_release_note(&id).await?;
            if out.json {
                return print_json(&json!({ "ok": true, "note": detail }));
            }
            if !out.print {
                println!("{}", note_line(&detail));
            }
            if let Some(content) = detail.document_content.and_then(|doc| doc.content) {
                print!("{content}");
            }
            Ok(())
        }
    }
}

fn print_list<T: Serialize>(
    key: &str,
    items: &[T],
    line: impl Fn(&T) -> String,
    out: OutputOptions,
) -> Result<()> {
    if out.json {
        return print_json(&json!({ "ok": true, "count": items.len(), (key): items }));
    }
    if items.is_empty() {
        println!("No {key} found.");
    }
    for item in items {
        println!("{}", line(item));
    }
    Ok(())
}

fn agent_line(s: &AgentSession) -> String {
    let issue = s.issue.as_ref().map_or("", |i| i.identifier.as_str());
    format!(
        "{} [{}] {} {issue} {}",
        s.slug_id, s.status, s.app_user.display_name, s.updated_at
    )
}

fn release_line(r: &Release) -> String {
    format!(
        "{} {} [{} / {}]",
        r.slug_id, r.name, r.pipeline.name, r.stage.name
    )
}

fn note_line(n: &ReleaseNote) -> String {
    format!(
        "{} {}",
        n.slug_id,
        n.title.as_deref().unwrap_or("Untitled release note")
    )
}
