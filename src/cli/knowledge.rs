//! CLI handlers for `linear documents`, `linear initiatives`, and `linear views`.

use std::io::Read;

use anyhow::{Context, Result};
use serde_json::json;

use super::{
    args::{DocumentBodyArgs, DocumentsAction, DocumentsCmd, InitiativesAction, ViewsAction},
    format::{issues_json, print_issues, print_json, OutputOptions},
    format_extra::{
        print_document, print_document_hits, print_documents, print_initiative_detail,
        print_initiatives, print_views,
    },
};
use crate::{
    models::LinearDocument,
    service::{documents::DocumentTarget, LinearService, UpdateDocumentRequest},
};

/// Dispatches `linear documents [subcommand]`; no subcommand lists the documents.
pub async fn handle_documents(
    service: &LinearService,
    cmd: DocumentsCmd,
    out: OutputOptions,
) -> Result<()> {
    let action = cmd.action.unwrap_or(DocumentsAction::List {
        project: cmd.project,
        issue: None,
    });
    match action {
        DocumentsAction::Delete { document, confirm } => {
            super::projects::require_confirm(confirm, "delete the document")?;
            let document = service.delete_document(&document).await?;
            report_document(&document, Some("Deleted"), out)
        }
        DocumentsAction::Unarchive { document } => {
            let document = service.unarchive_document(&document).await?;
            report_document(&document, Some("Restored"), out)
        }
        DocumentsAction::List { project, issue } => {
            let documents = service
                .list_documents_for(project.as_deref(), issue.as_deref())
                .await?;
            if out.json {
                print_json(&json!({
                    "ok": true,
                    "count": documents.len(),
                    "documents": documents,
                }))
            } else {
                print_documents(&documents);
                Ok(())
            }
        }
        DocumentsAction::Get { document, refresh } => {
            let document = if refresh {
                service.refresh_document(&document).await?
            } else {
                service.get_document(&document).await?
            };
            report_document(&document, None, out)
        }
        DocumentsAction::Search { query, limit } => {
            let hits = service.search_documents(&query, limit).await?;
            if out.json {
                print_json(&json!({
                    "ok": true,
                    "query": query,
                    "count": hits.len(),
                    "hits": hits,
                }))
            } else {
                print_document_hits(&hits);
                Ok(())
            }
        }
        DocumentsAction::Create {
            title,
            project,
            issue,
            body,
        } => {
            let target = issue
                .map(DocumentTarget::Issue)
                .or_else(|| project.map(DocumentTarget::Project))
                .ok_or_else(|| {
                    crate::models::CodedError::invalid_argument("Pass --project or --issue")
                })?;
            let document = service
                .create_document_for(&target, &title, read_body(&body)?.as_deref())
                .await?;
            report_document(&document, Some("Created"), out)
        }
        DocumentsAction::Update {
            document,
            title,
            body,
        } => {
            let req = UpdateDocumentRequest {
                title,
                content: read_body(&body)?,
            };
            let document = service.update_document(&document, &req).await?;
            report_document(&document, Some("Updated"), out)
        }
    }
}

/// Prints a document: in full after a read, as one line (`verb`) after a write.
fn report_document(
    document: &LinearDocument,
    verb: Option<&str>,
    out: OutputOptions,
) -> Result<()> {
    if out.json {
        return print_json(&json!({ "ok": true, "document": document }));
    }
    match verb {
        Some(verb) => println!(
            "{verb} document {} ({}) {}",
            document.title, document.slug_id, document.url
        ),
        None => print_document(document, out.print),
    }
    Ok(())
}

/// Returns the Markdown given by `--content` or `--content-file` (`-` reads stdin).
fn read_body(body: &DocumentBodyArgs) -> Result<Option<String>> {
    let Some(path) = &body.content_file else {
        return Ok(body.content.clone());
    };
    read_text_file(path).map(Some)
}

pub(super) fn read_text_file(path: &std::path::Path) -> Result<String> {
    if path.as_os_str() == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("failed to read stdin")?;
        return Ok(text);
    }
    std::fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))
}

/// Dispatches `linear initiatives [subcommand]`; no subcommand lists the initiatives.
pub async fn handle_initiatives(
    service: &LinearService,
    action: Option<InitiativesAction>,
    out: OutputOptions,
) -> Result<()> {
    match action.unwrap_or(InitiativesAction::List) {
        InitiativesAction::List => {
            let initiatives = service.list_initiatives().await?;
            if out.json {
                print_json(&json!({
                    "ok": true,
                    "count": initiatives.len(),
                    "initiatives": initiatives,
                }))
            } else {
                print_initiatives(&initiatives);
                Ok(())
            }
        }
        InitiativesAction::Get { initiative } => {
            let detail = service.get_initiative(&initiative).await?;
            if out.json {
                print_json(&json!({
                    "ok": true,
                    "initiative": detail.initiative,
                    "projects": detail.projects,
                }))
            } else {
                print_initiative_detail(&detail);
                Ok(())
            }
        }
    }
}

/// Dispatches `linear views [subcommand]`; no subcommand lists the saved views.
pub async fn handle_views(
    service: &LinearService,
    action: Option<ViewsAction>,
    out: OutputOptions,
) -> Result<()> {
    match action.unwrap_or(ViewsAction::List) {
        ViewsAction::Create {
            name,
            team,
            shared,
            filters,
        } => {
            let team = team.as_deref();
            let filter = build_view_filter(service, team, filters).await?;
            let view = service
                .create_custom_view(&name, team, filter, shared)
                .await?;
            print_saved_view(view, out)
        }
        ViewsAction::Update {
            view,
            name,
            filters,
        } => {
            let current = service.get_custom_view(&view).await?;
            let patch = build_view_filter(service, current.team_id.as_deref(), filters).await?;
            let patch = patch.as_object().expect("view filter is an object");
            let filter = (!patch.is_empty()).then(|| {
                let mut existing = current
                    .filter_data
                    .and_then(|value| value.as_object().cloned())
                    .unwrap_or_default();
                existing.extend(patch.clone());
                serde_json::Value::Object(existing)
            });
            let updated = service
                .update_custom_view(&current.id, name.as_deref(), filter)
                .await?;
            print_saved_view(updated, out)
        }
        ViewsAction::Delete { view, confirm } => {
            if !confirm {
                return Err(crate::models::CodedError::invalid_argument(
                    "Pass --confirm to delete the saved view",
                )
                .into());
            }
            service.delete_custom_view(&view).await?;
            if out.json {
                print_json(&json!({"ok": true, "view": view}))
            } else {
                println!("Deleted {view}");
                Ok(())
            }
        }
        ViewsAction::List => {
            let views = service.list_custom_views().await?;
            if out.json {
                print_json(&json!({ "ok": true, "count": views.len(), "views": views }))
            } else {
                print_views(&views);
                Ok(())
            }
        }
        ViewsAction::Issues { view, refresh } => {
            let issues = if refresh {
                service.refresh_view_issues(&view).await?
            } else {
                service.get_view_issues(&view).await?
            };
            if out.json {
                print_json(
                    &json!({ "ok": true, "count": issues.len(), "issues": issues_json(&issues) }),
                )
            } else {
                print_issues(&issues, out);
                Ok(())
            }
        }
    }
}

fn print_saved_view(view: crate::models::CustomView, out: OutputOptions) -> Result<()> {
    if out.json {
        print_json(&json!({"ok": true, "view": view}))
    } else {
        print_views(&[view]);
        Ok(())
    }
}

async fn build_view_filter(
    service: &LinearService,
    team: Option<&str>,
    args: super::args_extra::ViewFilterArgs,
) -> Result<serde_json::Value> {
    use crate::service::{resolve, views::issue_view_filter};
    let storage = service.storage();
    let states = service.list_workflow_states(team).await?;
    let team_id = team
        .map(|name| resolve::resolve_team(storage, name).map(|team| team.id))
        .transpose()?;
    let mut state_ids = Vec::new();
    for name in args.state {
        let found = resolve::resolve_state(storage, team_id.as_deref(), &name)?;
        let matching = states.iter().filter(|state| {
            state.id == found.id
                || state.name.eq_ignore_ascii_case(&name)
                || state.state_type.as_str().eq_ignore_ascii_case(&name)
        });
        state_ids.extend(matching.map(|state| state.id.clone()));
    }
    let mut state = serde_json::Value::Null;
    if !state_ids.is_empty() {
        state = json!({"id": {"in": state_ids}});
    }
    let priorities = args
        .priority
        .into_iter()
        .map(resolve::validate_priority)
        .collect::<Result<Vec<_>>>()?;
    let unassigned = args
        .assignee
        .iter()
        .any(|name| name.eq_ignore_ascii_case("none"));
    let users = args
        .assignee
        .iter()
        .filter(|name| !name.eq_ignore_ascii_case("none"))
        .map(|name| resolve::resolve_user(storage, name).map(|user| user.id))
        .collect::<Result<Vec<_>>>()?;
    let (labels, _) = resolve::resolve_labels(storage, team_id.as_deref(), &args.label)?;
    Ok(issue_view_filter(
        state,
        &priorities,
        &users,
        unassigned,
        &labels,
    ))
}
