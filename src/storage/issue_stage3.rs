use anyhow::Result;
use rusqlite::{params, OptionalExtension, Transaction};

use super::{
    issues::{map_issue_row, ISSUE_SELECT_COLS},
    Storage,
};
use crate::models::{IssueTemplate, LinearIssue};

pub(super) fn replace_templates(tx: &Transaction<'_>, templates: &[IssueTemplate]) -> Result<()> {
    tx.execute("DELETE FROM templates", [])?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO templates (id, name, description, template_data_json, team_id, sort_order)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for t in templates {
        insert.execute(params![
            t.id,
            t.name,
            t.description,
            t.template_data.to_string(),
            t.team_id,
            t.sort_order
        ])?;
    }
    Ok(())
}

impl Storage {
    pub fn list_templates(&self) -> Result<Vec<IssueTemplate>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, name, description, template_data_json, team_id, sort_order
             FROM templates ORDER BY sort_order, name, id",
        )?;
        let mut rows = stmt.query([])?;
        let mut templates = Vec::new();
        while let Some(row) = rows.next()? {
            templates.push(IssueTemplate {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                template_data: serde_json::from_str(&row.get::<_, String>(3)?)?,
                team_id: row.get(4)?,
                sort_order: row.get(5)?,
            });
        }
        Ok(templates)
    }

    pub(crate) fn issue_for_branch(&self, branch: &str) -> Result<Option<LinearIssue>> {
        let conn = self.pool.read_conn()?;
        let sql = format!("SELECT {ISSUE_SELECT_COLS} FROM issues WHERE branch_name = ?1 LIMIT 1");
        Ok(conn.query_row(&sql, [branch], map_issue_row).optional()?)
    }
}
