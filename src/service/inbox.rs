//! Inbox operations on [`LinearService`].

use anyhow::Result;
use chrono::{DateTime, SecondsFormat, Utc};

use super::{LinearService, ServiceBackend};
use crate::{
    models::{CodedError, LinearNotification},
    sync::{self, now_rfc3339, INBOX_SYNCED_AT_CURSOR_KEY},
};

impl LinearService {
    /// Mirrors the newest notifications from Linear into the cache; returns how many are cached.
    pub async fn refresh_inbox(&self) -> Result<usize> {
        match &self.backend {
            ServiceBackend::Demo { .. } => Ok(self.storage.list_notifications("", true)?.len()),
            ServiceBackend::Live { client } => sync::sync_inbox(client, &self.storage).await,
        }
    }

    /// Lists the cached inbox, newest first, fetching it once if it was never synced.
    pub async fn list_inbox(&self, include_snoozed: bool) -> Result<Vec<LinearNotification>> {
        if let ServiceBackend::Live { client } = &self.backend {
            if self
                .storage
                .get_sync_cursor(INBOX_SYNCED_AT_CURSOR_KEY)?
                .is_none()
            {
                sync::sync_inbox(client, &self.storage).await?;
            }
        }
        self.storage
            .list_notifications(&now_rfc3339(), include_snoozed)
    }

    /// Number of unread notifications currently visible in the inbox.
    pub fn unread_inbox_count(&self) -> Result<usize> {
        self.storage.count_unread_notifications(&now_rfc3339())
    }

    /// Marks a notification read or unread.
    pub async fn set_notification_read(&self, id: &str, read: bool) -> Result<LinearNotification> {
        let existing = self.cached_notification(id)?;
        let read_at = read.then(now_rfc3339);
        if let ServiceBackend::Live { client } = &self.backend {
            let ok = client
                .set_notification_read_at(&existing.id, read_at.as_deref())
                .await?;
            ensure_success(ok, "notificationUpdate")?;
        }
        self.storage
            .set_notification_read_at(&existing.id, read_at.as_deref())?;
        Ok(LinearNotification {
            read_at,
            ..existing
        })
    }

    /// Hides a notification until `until`, or brings it back when `None`.
    pub async fn snooze_notification(
        &self,
        id: &str,
        until: Option<DateTime<Utc>>,
    ) -> Result<LinearNotification> {
        if until.is_some_and(|t| t <= Utc::now()) {
            return Err(CodedError::invalid_argument("snooze time must be in the future").into());
        }
        let existing = self.cached_notification(id)?;
        let until = until.map(|t| t.to_rfc3339_opts(SecondsFormat::Millis, true));
        if let ServiceBackend::Live { client } = &self.backend {
            let ok = client
                .set_notification_snoozed_until(&existing.id, until.as_deref())
                .await?;
            ensure_success(ok, "notificationUpdate")?;
        }
        self.storage
            .set_notification_snoozed_until(&existing.id, until.as_deref())?;
        Ok(LinearNotification {
            snoozed_until_at: until,
            ..existing
        })
    }

    /// Archives a notification, removing it from the inbox.
    pub async fn archive_notification(&self, id: &str) -> Result<()> {
        let existing = self.cached_notification(id)?;
        if let ServiceBackend::Live { client } = &self.backend {
            let ok = client.archive_notification(&existing.id).await?;
            ensure_success(ok, "notificationArchive")?;
        }
        self.storage.delete_notification(&existing.id)?;
        Ok(())
    }

    fn cached_notification(&self, id: &str) -> Result<LinearNotification> {
        self.storage.get_notification(id)?.ok_or_else(|| {
            CodedError::not_found(format!("Notification not found: {}", id.trim())).into()
        })
    }
}

fn ensure_success(ok: bool, operation: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(
            CodedError::api_error(format!("Linear {operation} returned success=false"), None)
                .into(),
        )
    }
}
