use anyhow::Result;
use rusqlite::OptionalExtension;

use super::Storage;

impl Storage {
    pub(crate) fn load_view_pref(&self, key: [&str; 3]) -> Result<Option<[String; 3]>> {
        let conn = self.pool.read_conn()?;
        let pref = conn
            .query_row(
                "SELECT sort, grouping, layout FROM view_prefs
             WHERE workspace_id = ?1 AND viewer_id = ?2 AND view_key = ?3",
                key,
                |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]),
            )
            .optional()?;
        Ok(pref)
    }

    pub(crate) fn save_view_pref(&self, key: [&str; 3], display: [&str; 3]) -> Result<()> {
        let [workspace, viewer, view] = key;
        let [sort, grouping, layout] = display;
        self.pool.write_conn().execute(
            "INSERT INTO view_prefs (workspace_id, viewer_id, view_key, sort, grouping, layout)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(workspace_id, viewer_id, view_key) DO UPDATE SET
             sort = excluded.sort, grouping = excluded.grouping, layout = excluded.layout",
            [workspace, viewer, view, sort, grouping, layout],
        )?;
        Ok(())
    }

    pub(crate) fn delete_view_pref(&self, key: [&str; 3]) -> Result<()> {
        self.pool.write_conn().execute(
            "DELETE FROM view_prefs WHERE workspace_id = ?1 AND viewer_id = ?2 AND view_key = ?3",
            key,
        )?;
        Ok(())
    }
}
