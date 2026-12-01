//! Cache for projects and what an opened project carries: milestones and status updates.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};

use super::Storage;
use crate::models::{LinearProject, ProjectDetail, ProjectHealth, ProjectMilestone, ProjectUpdate};

pub(super) const PROJECT_SELECT_COLS: &str = "id, name, state, progress, target_date, lead_name, \
     description, status_name, health, start_date, url";

pub(super) fn map_project_row(row: &Row<'_>) -> rusqlite::Result<LinearProject> {
    Ok(LinearProject {
        id: row.get(0)?,
        name: row.get(1)?,
        state: row.get(2)?,
        progress: row.get(3)?,
        target_date: row.get(4)?,
        lead_name: row.get(5)?,
        description: row.get(6)?,
        status_name: row.get(7)?,
        health: health_from_row(row, 8)?,
        start_date: row.get(9)?,
        url: row.get(10)?,
    })
}

fn health_from_row(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<ProjectHealth>> {
    let raw: Option<String> = row.get(idx)?;
    Ok(raw.as_deref().and_then(ProjectHealth::parse))
}

pub(super) fn upsert_project_conn(conn: &Connection, p: &LinearProject) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO projects (id, name, state, progress, target_date, lead_name, description,
                               status_name, health, start_date, url)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           state = excluded.state,
           progress = excluded.progress,
           target_date = excluded.target_date,
           lead_name = excluded.lead_name,
           description = excluded.description,
           status_name = excluded.status_name,
           health = excluded.health,
           start_date = excluded.start_date,
           url = excluded.url",
    )?
    .execute(params![
        p.id,
        p.name,
        p.state,
        p.progress,
        p.target_date,
        p.lead_name,
        p.description,
        p.status_name,
        p.health.map(ProjectHealth::as_str),
        p.start_date,
        p.url
    ])?;
    Ok(())
}

fn insert_update(conn: &Connection, u: &ProjectUpdate) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO project_updates
           (id, project_id, body, health, user_name, created_at, url)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![
        u.id,
        u.project_id,
        u.body,
        u.health.map(ProjectHealth::as_str),
        u.user_name,
        u.created_at,
        u.url
    ])?;
    Ok(())
}

impl Storage {
    pub fn upsert_project(&self, project: &LinearProject) -> Result<()> {
        upsert_project_conn(&self.pool.write_conn(), project)?;
        Ok(())
    }

    pub fn list_projects(&self) -> Result<Vec<LinearProject>> {
        let conn = self.pool.read_conn()?;
        let sql = format!("SELECT {PROJECT_SELECT_COLS} FROM projects ORDER BY name ASC");
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([], map_project_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Caches a freshly fetched project. Its milestones and status updates are replaced, so
    /// whatever was deleted in Linear disappears locally too.
    pub fn store_project_detail(&self, detail: &ProjectDetail) -> Result<()> {
        let project_id = detail.project.id.as_str();
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start project detail transaction")?;
        upsert_project_conn(&tx, &detail.project)?;
        tx.execute(
            "DELETE FROM project_milestones WHERE project_id = ?1",
            [project_id],
        )?;
        tx.execute(
            "DELETE FROM project_updates WHERE project_id = ?1",
            [project_id],
        )?;
        for m in &detail.milestones {
            tx.execute(
                "INSERT OR REPLACE INTO project_milestones
                   (id, project_id, name, description, target_date, sort_order, progress)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    m.id,
                    project_id,
                    m.name,
                    m.description,
                    m.target_date,
                    m.sort_order,
                    m.progress
                ],
            )?;
        }
        for update in &detail.updates {
            insert_update(&tx, update)?;
        }
        tx.commit()
            .context("Failed to commit project detail transaction")?;
        Ok(())
    }

    /// Returns a cached project with its milestones (in order) and updates (newest first).
    pub fn get_project_detail(&self, id: &str) -> Result<Option<ProjectDetail>> {
        let conn = self.pool.read_conn()?;
        let sql = format!("SELECT {PROJECT_SELECT_COLS} FROM projects WHERE id = ?1");
        let Some(project) = conn
            .query_row(&sql, [id.trim()], map_project_row)
            .optional()?
        else {
            return Ok(None);
        };

        let mut stmt = conn.prepare_cached(
            "SELECT id, project_id, name, description, target_date, sort_order, progress
             FROM project_milestones WHERE project_id = ?1 ORDER BY sort_order ASC, name ASC",
        )?;
        let milestones = stmt
            .query_map([&project.id], |row| {
                Ok(ProjectMilestone {
                    id: row.get(0)?,
                    project_id: row.get(1)?,
                    name: row.get(2)?,
                    description: row.get(3)?,
                    target_date: row.get(4)?,
                    sort_order: row.get(5)?,
                    progress: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut stmt = conn.prepare_cached(
            "SELECT id, project_id, body, health, user_name, created_at, url
             FROM project_updates WHERE project_id = ?1 ORDER BY created_at DESC, id ASC",
        )?;
        let updates = stmt
            .query_map([&project.id], |row| {
                Ok(ProjectUpdate {
                    id: row.get(0)?,
                    project_id: row.get(1)?,
                    body: row.get(2)?,
                    health: health_from_row(row, 3)?,
                    user_name: row.get(4)?,
                    created_at: row.get(5)?,
                    url: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(Some(ProjectDetail {
            project,
            milestones,
            updates,
        }))
    }

    pub fn insert_project_update(&self, update: &ProjectUpdate) -> Result<()> {
        insert_update(&self.pool.write_conn(), update)?;
        Ok(())
    }
}
