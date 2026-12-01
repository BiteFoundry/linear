//! Applies subscription events to the cache before publishing TUI updates.

use anyhow::Result;
use tokio::sync::mpsc;

use crate::{
    config::AppConfig,
    linear::{realtime::RealtimeEvent, LinearClient},
    models::{LinearCycle, LinearDocument, LinearIssue, LinearProject, WorkspaceMetadata},
    storage::Storage,
};

use super::{delta_sync_issues, sync_inbox};

/// A committed cache change delivered to the TUI.
pub enum RealtimeUpdate {
    IssueUpserted(String),
    CommentChanged(String),
    InboxChanged,
    ProjectUpserted(LinearProject),
    DocumentUpserted(Box<LinearDocument>),
    DocumentRemoved(String),
    CycleUpserted(LinearCycle),
    WorkspaceReloaded,
}

pub(crate) async fn run(
    client: &LinearClient,
    cfg: &AppConfig,
    storage: &Storage,
    mut publish: impl FnMut(RealtimeUpdate),
) -> Result<()> {
    let (events, mut rx) = mpsc::unbounded_channel();
    let (result, ()) = tokio::join!(async move { client.subscribe(cfg, &events).await }, async {
        while let Some(event) = rx.recv().await {
            match apply_event(client, storage, event).await {
                Ok(update) => publish(update),
                Err(err) => {
                    tracing::warn!(error = %err, "Could not cache Linear subscription event")
                }
            }
        }
    });
    result
}

async fn apply_event(
    client: &LinearClient,
    storage: &Storage,
    event: RealtimeEvent,
) -> Result<RealtimeUpdate> {
    let update = match event {
        RealtimeEvent::Issue(raw) => {
            let issue = LinearIssue::from(*raw);
            storage.upsert_issues_batch(std::slice::from_ref(&issue))?;
            RealtimeUpdate::IssueUpserted(issue.id)
        }
        RealtimeEvent::Comment(raw) => {
            let mut comment = raw.comment;
            let issue_id = raw.issue.id;
            let reactions: Vec<_> = std::mem::take(&mut comment.reactions)
                .into_iter()
                .map(|r| r.into_model(&issue_id, Some(&comment.id)))
                .collect();
            storage.upsert_comment_with_reactions(&comment.into_model(&issue_id), &reactions)?;
            RealtimeUpdate::CommentChanged(issue_id)
        }
        RealtimeEvent::CommentArchived(raw) => {
            storage.delete_comment(&raw.id)?;
            RealtimeUpdate::CommentChanged(raw.issue.id)
        }
        RealtimeEvent::Notification(raw) => {
            let mut notification = (*raw).into();
            client.hydrate_notification(&mut notification).await;
            storage.upsert_notification(&notification)?;
            RealtimeUpdate::InboxChanged
        }
        RealtimeEvent::NotificationArchived(raw) => {
            storage.delete_notification(&raw.id)?;
            RealtimeUpdate::InboxChanged
        }
        RealtimeEvent::Project(raw) => {
            let project = LinearProject::from(raw);
            storage.upsert_project(&project)?;
            RealtimeUpdate::ProjectUpserted(project)
        }
        RealtimeEvent::Document(raw) => {
            let removed = raw.is_removed();
            let document = LinearDocument::from(*raw);
            if removed {
                storage.delete_document(&document.id)?;
                RealtimeUpdate::DocumentRemoved(document.id)
            } else {
                storage.upsert_documents(std::slice::from_ref(&document))?;
                RealtimeUpdate::DocumentUpserted(Box::new(document))
            }
        }
        RealtimeEvent::Cycle(raw) => {
            let cycle = LinearCycle::from(raw);
            storage.upsert_workspace_metadata(&WorkspaceMetadata {
                cycles: vec![cycle.clone()],
                ..Default::default()
            })?;
            RealtimeUpdate::CycleUpserted(cycle)
        }
        RealtimeEvent::Reconnected => {
            let (issues, inbox) = tokio::join!(
                delta_sync_issues(client, storage),
                sync_inbox(client, storage)
            );
            if let Err(err) = issues {
                tracing::warn!(error = %err, "Linear subscription issue backfill failed");
            }
            if let Err(err) = inbox {
                tracing::warn!(error = %err, "Linear subscription Inbox backfill failed");
            }
            RealtimeUpdate::WorkspaceReloaded
        }
    };
    Ok(update)
}
