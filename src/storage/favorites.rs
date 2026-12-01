use anyhow::Result;
use rusqlite::{params, Connection};

use super::Storage;
use crate::models::Favorite;

const COLS: &str = "id, fav_type, sort_order, label, issue_id, project_id, custom_view_id,
                    document_id, cycle_id, team_id, url";

impl Storage {
    pub fn list_favorites(&self) -> Result<Vec<Favorite>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLS} FROM favorites ORDER BY sort_order, id"
        ))?;
        let rows = stmt
            .query_map([], |row| {
                Ok(Favorite {
                    id: row.get(0)?,
                    fav_type: row.get(1)?,
                    sort_order: row.get(2)?,
                    label: row.get(3)?,
                    issue_id: row.get(4)?,
                    project_id: row.get(5)?,
                    custom_view_id: row.get(6)?,
                    document_id: row.get(7)?,
                    cycle_id: row.get(8)?,
                    team_id: row.get(9)?,
                    url: row.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn replace_favorites(&self, favorites: &[Favorite]) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM favorites", [])?;
        for favorite in favorites {
            upsert(&tx, favorite)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn upsert_favorite(&self, favorite: &Favorite) -> Result<()> {
        upsert(&self.pool.write_conn(), favorite)
    }

    pub(crate) fn delete_favorite(&self, id: &str) -> Result<()> {
        self.pool
            .write_conn()
            .execute("DELETE FROM favorites WHERE id = ?1", [id])?;
        Ok(())
    }
}

fn upsert(conn: &Connection, f: &Favorite) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT OR REPLACE INTO favorites ({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)"
        ),
        params![
            f.id,
            f.fav_type,
            f.sort_order,
            f.label,
            f.issue_id,
            f.project_id,
            f.custom_view_id,
            f.document_id,
            f.cycle_id,
            f.team_id,
            f.url
        ],
    )?;
    Ok(())
}
