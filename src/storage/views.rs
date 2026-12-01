//! Custom view cache: the saved views and the issues last fetched for each.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, TransactionBehavior};

use super::{issues::map_issue_row, search::prefixed_issue_cols, Storage};
use crate::models::{CustomView, LinearIssue};

impl Storage {
    /// Replaces the cached custom views, dropping the issue lists of views that are gone.
    pub fn replace_custom_views(&self, views: &[CustomView]) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start custom view replace transaction")?;
        tx.execute("DELETE FROM custom_views", [])?;
        for v in views {
            upsert(&tx, v)?;
        }
        tx.execute(
            "DELETE FROM custom_view_issues WHERE view_id NOT IN (SELECT id FROM custom_views)",
            [],
        )?;
        tx.commit()
            .context("Failed to commit custom view replace transaction")?;
        Ok(())
    }

    pub fn list_custom_views(&self) -> Result<Vec<CustomView>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, name, description, icon, color, shared, model_name, team_id, owner_name, filter_data_json
             FROM custom_views ORDER BY name ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(CustomView {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    icon: row.get(3)?,
                    color: row.get(4)?,
                    shared: row.get(5)?,
                    model_name: row.get(6)?,
                    team_id: row.get(7)?,
                    owner_name: row.get(8)?,
                    filter_data: row
                        .get::<_, Option<String>>(9)?
                        .and_then(|json| serde_json::from_str(&json).ok()),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn upsert_custom_view(&self, view: &CustomView, filter_changed: bool) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn.transaction()?;
        upsert(&tx, view)?;
        if filter_changed {
            tx.execute(
                "DELETE FROM custom_view_issues WHERE view_id = ?1",
                [&view.id],
            )?;
            tx.execute(
                "DELETE FROM sync_cursors WHERE key = ?1",
                [fetched_key(&view.id)],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn delete_custom_view(&self, id: &str) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM custom_views WHERE id = ?1", [id])?;
        tx.execute("DELETE FROM custom_view_issues WHERE view_id = ?1", [id])?;
        tx.execute("DELETE FROM favorites WHERE custom_view_id = ?1", [id])?;
        tx.execute("DELETE FROM sync_cursors WHERE key = ?1", [fetched_key(id)])?;
        tx.commit()?;
        Ok(())
    }

    /// Records which issues a view lists, in order. The issues themselves must be cached
    /// separately (see [`Storage::upsert_issues_batch`]).
    pub fn store_view_issues(&self, view_id: &str, issue_ids: &[&str]) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start view issues transaction")?;
        tx.execute(
            "DELETE FROM custom_view_issues WHERE view_id = ?1",
            [view_id],
        )?;
        for (position, issue_id) in issue_ids.iter().enumerate() {
            tx.execute(
                "INSERT OR REPLACE INTO custom_view_issues (view_id, issue_id, position)
                 VALUES (?1, ?2, ?3)",
                params![view_id, issue_id, position as i64],
            )?;
        }
        tx.commit()
            .context("Failed to commit view issues transaction")?;
        Ok(())
    }

    /// Returns the issues last recorded for a view, in the view's order.
    pub fn list_view_issues(&self, view_id: &str) -> Result<Vec<LinearIssue>> {
        let conn = self.pool.read_conn()?;
        let sql = format!(
            "SELECT {} FROM custom_view_issues v JOIN issues i ON i.id = v.issue_id
             WHERE v.view_id = ?1 ORDER BY v.position ASC",
            prefixed_issue_cols("i")
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt
            .query_map([view_id], map_issue_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

pub(crate) fn fetched_key(id: &str) -> String {
    format!("view_issues_fetched_at:{id}")
}

fn upsert(conn: &Connection, view: &CustomView) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO custom_views
          (id, name, description, icon, color, shared, model_name, team_id, owner_name, filter_data_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![view.id, view.name, view.description, view.icon, view.color, view.shared,
          view.model_name, view.team_id, view.owner_name, view.filter_data.as_ref().map(ToString::to_string)],
    )?;
    Ok(())
}
