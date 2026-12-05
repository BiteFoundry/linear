//! Knowledge lane: documents (incremental), initiatives, and custom views (mirrored).

use anyhow::Result;

use super::inbox::now_rfc3339;
use crate::{linear::LinearClient, storage::Storage};

/// Sync cursor holding the newest `updatedAt` among synced documents.
pub const DOCUMENTS_UPDATED_AT_CURSOR_KEY: &str = "documents_updated_at";
/// Sync cursor recording when documents, initiatives, and custom views were last synced.
pub const KNOWLEDGE_SYNCED_AT_CURSOR_KEY: &str = "knowledge_synced_at";

const DOCUMENT_PAGE_SIZE: usize = 50;
const DOCUMENT_MAX_PAGES: usize = 20;

/// How many of each are cached after a [`sync_knowledge`] run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KnowledgeSyncReport {
    pub documents: usize,
    pub initiatives: usize,
    pub custom_views: usize,
}

/// Syncs documents changed since the last run and mirrors initiatives and custom views.
pub async fn sync_knowledge(
    client: &LinearClient,
    storage: &Storage,
) -> Result<KnowledgeSyncReport> {
    let ((), initiatives, views, favorites) = tokio::try_join!(
        sync_documents(client, storage),
        client.list_initiatives(),
        client.list_custom_views(),
        client.list_favorites(),
    )?;
    storage.replace_initiatives(&initiatives)?;
    storage.replace_custom_views(&views)?;
    storage.replace_favorites(&favorites)?;
    storage.set_sync_cursor(KNOWLEDGE_SYNCED_AT_CURSOR_KEY, &now_rfc3339())?;
    Ok(KnowledgeSyncReport {
        documents: storage.list_documents(None)?.len(),
        initiatives: initiatives.len(),
        custom_views: views.len(),
    })
}

/// Fetches documents updated at or after the stored cursor, including archived or trashed rows
/// so that they can still be resolved and restored by name.
async fn sync_documents(client: &LinearClient, storage: &Storage) -> Result<()> {
    let previous = storage.get_sync_cursor(DOCUMENTS_UPDATED_AT_CURSOR_KEY)?;
    let mut newest = previous.clone();
    let mut after: Option<String> = None;
    for _ in 0..DOCUMENT_MAX_PAGES {
        let page = client
            .list_documents_page(previous.as_deref(), after.as_deref(), DOCUMENT_PAGE_SIZE)
            .await?;
        for document in page.documents.iter().chain(&page.removed) {
            if newest
                .as_deref()
                .is_none_or(|cur| document.updated_at.as_str() > cur)
            {
                newest = Some(document.updated_at.clone());
            }
        }
        storage.upsert_documents(&page.documents)?;
        storage.upsert_documents(&page.removed)?;
        after = page.page_info.end_cursor.filter(|c| !c.trim().is_empty());
        if !page.page_info.has_next_page || after.is_none() {
            break;
        }
    }
    if let Some(watermark) = newest.filter(|n| Some(n) != previous.as_ref()) {
        storage.set_sync_cursor(DOCUMENTS_UPDATED_AT_CURSOR_KEY, &watermark)?;
    }
    Ok(())
}
