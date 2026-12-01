//! CLI handlers for `linear documents`, `linear initiatives`, and `linear views`.

use std::io::Read;

use anyhow::{Context, Result};
use serde_json::json;

use super::{
    args::{DocumentBodyArgs, DocumentsAction, DocumentsCmd, InitiativesAction, ViewsAction},
    format::{print_issues, print_json, OutputOptions},
    format_extra::{
        print_document, print_document_hits, print_documents, print_initiative_detail,
        print_initiatives, print_views,
    },
};
use crate::{
    models::LinearDocument,
    service::{CreateDocumentRequest, LinearService, UpdateDocumentRequest},
};

/// Dispatches `linear documents [subcommand]`; no subcommand lists the documents.
pub async fn handle_documents(
    service: &LinearService,
    cmd: DocumentsCmd,
    out: OutputOptions,
) -> Result<()> {
    let action = cmd.action.unwrap_or(DocumentsAction::List {
        project: cmd.project,
    });
    match action {
        DocumentsAction::List { project } => {
            let documents = service.list_documents(project.as_deref()).await?;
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
            body,
        } => {
            let req = CreateDocumentRequest {
                title,
                content: read_body(&body)?,
                project,
            };
            let document = service.create_document(&req).await?;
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
    if path.as_os_str() == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("failed to read document content from stdin")?;
        return Ok(Some(text));
    }
    std::fs::read_to_string(path)
        .map(Some)
        .with_context(|| format!("failed to read {}", path.display()))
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
                print_json(&json!({ "ok": true, "count": issues.len(), "issues": issues }))
            } else {
                print_issues(&issues, out);
                Ok(())
            }
        }
    }
}
