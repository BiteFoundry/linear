//! Inbox notification cache.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::Storage;
use crate::models::LinearNotification;

const NOTIFICATION_COLS: &str = "
    id, notification_type, read_at, snoozed_until_at, created_at, updated_at, actor_name,
    issue_id, issue_identifier, issue_title, comment_id, comment_body, project_id, project_name,
    subject_kind, subject_id, subject_title, subject_url
";

impl Storage {
    /// Replaces the cached inbox with `notifications`, so entries archived or deleted in
    /// Linear disappear locally as well.
    pub fn replace_notifications(&self, notifications: &[LinearNotification]) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start inbox replace transaction")?;
        tx.execute("DELETE FROM notifications", [])?;
        for notification in notifications {
            upsert_notification_conn(&tx, notification)?;
        }
        tx.commit()
            .context("Failed to commit inbox replace transaction")?;
        Ok(())
    }

    pub(crate) fn upsert_notification(&self, notification: &LinearNotification) -> Result<()> {
        upsert_notification_conn(&self.pool.write_conn(), notification)
    }

    pub(crate) fn insert_notification(&self, notification: &LinearNotification) -> Result<()> {
        self.upsert_notification(notification)
    }

    /// Lists cached notifications, newest first. Entries snoozed past `now` (RFC 3339 UTC)
    /// are left out unless `include_snoozed` is set.
    pub fn list_notifications(
        &self,
        now: &str,
        include_snoozed: bool,
    ) -> Result<Vec<LinearNotification>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {NOTIFICATION_COLS} FROM notifications
             WHERE ?2 OR snoozed_until_at IS NULL OR snoozed_until_at <= ?1
             ORDER BY created_at DESC, id ASC"
        ))?;
        let rows = stmt
            .query_map(params![now, include_snoozed], map_notification_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_notification(&self, id: &str) -> Result<Option<LinearNotification>> {
        let conn = self.pool.read_conn()?;
        let sql = format!("SELECT {NOTIFICATION_COLS} FROM notifications WHERE id = ?1");
        Ok(conn
            .query_row(&sql, [id.trim()], map_notification_row)
            .optional()?)
    }

    /// Counts unread notifications that are not snoozed past `now`.
    pub fn count_unread_notifications(&self, now: &str) -> Result<usize> {
        let conn = self.pool.read_conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM notifications
             WHERE read_at IS NULL AND (snoozed_until_at IS NULL OR snoozed_until_at <= ?1)",
            [now],
            |r| r.get(0),
        )?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    pub fn set_notification_read_at(&self, id: &str, read_at: Option<&str>) -> Result<bool> {
        let conn = self.pool.write_conn();
        let changed = conn.execute(
            "UPDATE notifications SET read_at = ?2 WHERE id = ?1",
            params![id.trim(), read_at],
        )?;
        Ok(changed > 0)
    }

    pub fn set_notification_snoozed_until(&self, id: &str, until: Option<&str>) -> Result<bool> {
        let conn = self.pool.write_conn();
        let changed = conn.execute(
            "UPDATE notifications SET snoozed_until_at = ?2 WHERE id = ?1",
            params![id.trim(), until],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_notification(&self, id: &str) -> Result<bool> {
        let conn = self.pool.write_conn();
        let changed = conn.execute("DELETE FROM notifications WHERE id = ?1", [id.trim()])?;
        Ok(changed > 0)
    }
}

fn upsert_notification_conn(conn: &Connection, n: &LinearNotification) -> Result<()> {
    conn.prepare_cached(&format!(
        "INSERT OR REPLACE INTO notifications ({NOTIFICATION_COLS})
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)"
    ))?
    .execute(params![
        n.id,
        n.notification_type,
        n.read_at,
        n.snoozed_until_at,
        n.created_at,
        n.updated_at,
        n.actor_name,
        n.issue_id,
        n.issue_identifier,
        n.issue_title,
        n.comment_id,
        n.comment_body,
        n.project_id,
        n.project_name,
        n.subject_kind,
        n.subject_id,
        n.subject_title,
        n.subject_url,
    ])?;
    Ok(())
}

fn map_notification_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LinearNotification> {
    Ok(LinearNotification {
        id: row.get(0)?,
        notification_type: row.get(1)?,
        read_at: row.get(2)?,
        snoozed_until_at: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        actor_name: row.get(6)?,
        issue_id: row.get(7)?,
        issue_identifier: row.get(8)?,
        issue_title: row.get(9)?,
        comment_id: row.get(10)?,
        comment_body: row.get(11)?,
        project_id: row.get(12)?,
        project_name: row.get(13)?,
        subject_kind: row.get(14)?,
        subject_id: row.get(15)?,
        subject_title: row.get(16)?,
        subject_url: row.get(17)?,
    })
}
