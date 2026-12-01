//! Inbox lane: mirrors the viewer's most recent unarchived notifications into SQLite.

use anyhow::Result;
use chrono::{SecondsFormat, Utc};

use crate::{linear::LinearClient, storage::Storage};

/// Sync cursor recording when the inbox was last mirrored.
pub const INBOX_SYNCED_AT_CURSOR_KEY: &str = "inbox_synced_at";

const INBOX_PAGE_SIZE: usize = 50;
/// The inbox is a recency list, so only the newest 100 notifications are kept.
const INBOX_MAX_PAGES: usize = 2;

/// Fetches the newest notifications and replaces the cached inbox with them.
pub async fn sync_inbox(client: &LinearClient, storage: &Storage) -> Result<usize> {
    let mut notifications = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..INBOX_MAX_PAGES {
        let page = client
            .list_notifications_page(after.as_deref(), INBOX_PAGE_SIZE)
            .await?;
        notifications.extend(page.notifications);
        after = page.page_info.end_cursor.filter(|c| !c.trim().is_empty());
        if !page.page_info.has_next_page || after.is_none() {
            break;
        }
    }
    storage.replace_notifications(&notifications)?;
    storage.set_sync_cursor(INBOX_SYNCED_AT_CURSOR_KEY, &now_rfc3339())?;
    Ok(notifications.len())
}

/// Current UTC time in the millisecond `Z` format Linear uses, so timestamps compare as text.
pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}
