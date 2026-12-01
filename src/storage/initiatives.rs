//! Initiative cache.

use anyhow::{Context, Result};
use rusqlite::{params, TransactionBehavior};

use super::Storage;
use crate::models::{LinearInitiative, ProjectHealth};

impl Storage {
    /// Replaces the cached initiatives, so ones deleted in Linear disappear locally as well.
    pub fn replace_initiatives(&self, initiatives: &[LinearInitiative]) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start initiative replace transaction")?;
        tx.execute("DELETE FROM initiatives", [])?;
        for i in initiatives {
            tx.execute(
                "INSERT INTO initiatives (id, name, description, status, health, target_date,
                                          owner_name, url, project_ids_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    i.id,
                    i.name,
                    i.description,
                    i.status,
                    i.health.map(ProjectHealth::as_str),
                    i.target_date,
                    i.owner_name,
                    i.url,
                    serde_json::to_string(&i.project_ids)?,
                ],
            )?;
        }
        tx.commit()
            .context("Failed to commit initiative replace transaction")?;
        Ok(())
    }

    pub fn list_initiatives(&self) -> Result<Vec<LinearInitiative>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, name, description, status, health, target_date, owner_name, url,
                    project_ids_json
             FROM initiatives ORDER BY name ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                let health: Option<String> = row.get(4)?;
                let project_ids: String = row.get(8)?;
                Ok(LinearInitiative {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    status: row.get(3)?,
                    health: health.as_deref().and_then(ProjectHealth::parse),
                    target_date: row.get(5)?,
                    owner_name: row.get(6)?,
                    url: row.get(7)?,
                    project_ids: serde_json::from_str(&project_ids).unwrap_or_default(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}
