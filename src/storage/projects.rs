//! Cache for projects and what an opened project carries: milestones and status updates.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};

use super::{group_rows, Storage};
use crate::models::{
    LinearProject, ProjectDetail, ProjectHealth, ProjectLabel, ProjectLink, ProjectMilestone,
    ProjectOverview, ProjectUpdate,
};

pub(super) const PROJECT_SELECT_COLS: &str = "id, name, state, progress, target_date, lead_name, \
     description, status_name, health, start_date, url, archived";
const OVERVIEW_COLS: &str = "content, members_json, external_links_json, label_ids_json, \
     label_names_json, scope_history_json, completed_scope_history_json";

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
        archived: row.get(11)?,
        updated_at: None,
    })
}

fn health_from_row(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<ProjectHealth>> {
    let raw: Option<String> = row.get(idx)?;
    Ok(raw.as_deref().and_then(ProjectHealth::parse))
}

/// Reads the [`OVERVIEW_COLS`] starting at column `at`.
fn map_overview(row: &Row<'_>, at: usize) -> rusqlite::Result<ProjectOverview> {
    fn json<T: serde::de::DeserializeOwned>(row: &Row<'_>, idx: usize) -> rusqlite::Result<T> {
        let raw: String = row.get(idx)?;
        serde_json::from_str(&raw).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(idx, rusqlite::types::Type::Text, e.into())
        })
    }
    Ok(ProjectOverview {
        content: row.get(at)?,
        members: json(row, at + 1)?,
        external_links: json(row, at + 2)?,
        label_ids: json(row, at + 3)?,
        label_names: json(row, at + 4)?,
        scope_history: json(row, at + 5)?,
        completed_scope_history: json(row, at + 6)?,
    })
}

pub(super) fn upsert_project_conn(conn: &Connection, p: &LinearProject) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO projects (id, name, state, progress, target_date, lead_name, description,
                               status_name, health, start_date, url, archived)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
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
           url = excluded.url,
           archived = excluded.archived",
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
        p.url,
        p.archived,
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
        self.projects_with_archive(false)
    }

    pub fn archived_projects(&self) -> Result<Vec<LinearProject>> {
        self.projects_with_archive(true)
    }

    fn projects_with_archive(&self, archived: bool) -> Result<Vec<LinearProject>> {
        let conn = self.pool.read_conn()?;
        let sql = format!(
            "SELECT {PROJECT_SELECT_COLS} FROM projects WHERE archived = ?1 ORDER BY name ASC"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([archived], map_project_row)?;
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
        let overview = &detail.overview;
        tx.execute(
            "UPDATE projects SET content = ?2, members_json = ?3, external_links_json = ?4,
             label_ids_json = ?5, label_names_json = ?6, scope_history_json = ?7,
             completed_scope_history_json = ?8 WHERE id = ?1",
            params![
                project_id,
                overview.content,
                serde_json::to_string(&overview.members)?,
                serde_json::to_string(&overview.external_links)?,
                serde_json::to_string(&overview.label_ids)?,
                serde_json::to_string(&overview.label_names)?,
                serde_json::to_string(&overview.scope_history)?,
                serde_json::to_string(&overview.completed_scope_history)?,
            ],
        )?;
        tx.execute(
            "DELETE FROM project_milestones WHERE project_id = ?1",
            [project_id],
        )?;
        tx.execute(
            "DELETE FROM project_updates WHERE project_id = ?1",
            [project_id],
        )?;
        for m in &detail.milestones {
            insert_milestone(&tx, m)?;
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
            .query_map([&project.id], map_milestone)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut stmt = conn.prepare_cached(
            "SELECT id, project_id, body, health, user_name, created_at, url
             FROM project_updates WHERE project_id = ?1 ORDER BY created_at DESC, id ASC",
        )?;
        let updates = stmt
            .query_map([&project.id], map_update)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let overview = conn.query_row(
            &format!("SELECT {OVERVIEW_COLS} FROM projects WHERE id = ?1"),
            [&project.id],
            |row| map_overview(row, 0),
        )?;
        Ok(Some(ProjectDetail {
            overview,
            project,
            milestones,
            updates,
        }))
    }

    /// Every unarchived cached project with its milestones (in order) and updates (newest
    /// first): one query per table.
    pub(crate) fn list_project_details(&self) -> Result<Vec<ProjectDetail>> {
        let conn = self.pool.read_conn()?;
        let mut milestones = group_rows(
            &conn,
            "SELECT id, project_id, name, description, target_date, sort_order, progress
             FROM project_milestones ORDER BY sort_order ASC, name ASC",
            map_milestone,
            |m| m.project_id.as_str(),
        )?;
        let mut updates = group_rows(
            &conn,
            "SELECT id, project_id, body, health, user_name, created_at, url
             FROM project_updates ORDER BY created_at DESC, id ASC",
            map_update,
            |u| u.project_id.as_str(),
        )?;
        let sql = format!(
            "SELECT {PROJECT_SELECT_COLS}, {OVERVIEW_COLS} FROM projects
             WHERE archived = 0 ORDER BY name ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        // The overview columns follow the 12 project columns.
        let rows = stmt.query_map([], |row| {
            Ok((map_project_row(row)?, map_overview(row, 12)?))
        })?;
        rows.map(|row| -> Result<ProjectDetail> {
            let (project, overview) = row?;
            Ok(ProjectDetail {
                milestones: milestones.remove(&project.id).unwrap_or_default(),
                updates: updates.remove(&project.id).unwrap_or_default(),
                overview,
                project,
            })
        })
        .collect()
    }

    pub fn insert_project_update(&self, update: &ProjectUpdate) -> Result<()> {
        insert_update(&self.pool.write_conn(), update)?;
        Ok(())
    }
}

fn insert_milestone(conn: &Connection, m: &ProjectMilestone) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO project_milestones
         (id, project_id, name, description, target_date, sort_order, progress)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            m.id,
            m.project_id,
            m.name,
            m.description,
            m.target_date,
            m.sort_order,
            m.progress
        ],
    )?;
    Ok(())
}

fn map_milestone(row: &Row<'_>) -> rusqlite::Result<ProjectMilestone> {
    Ok(ProjectMilestone {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        description: row.get(3)?,
        target_date: row.get(4)?,
        sort_order: row.get(5)?,
        progress: row.get(6)?,
    })
}

fn map_update(row: &Row<'_>) -> rusqlite::Result<ProjectUpdate> {
    Ok(ProjectUpdate {
        id: row.get(0)?,
        project_id: row.get(1)?,
        body: row.get(2)?,
        health: health_from_row(row, 3)?,
        user_name: row.get(4)?,
        created_at: row.get(5)?,
        url: row.get(6)?,
    })
}

pub(super) fn replace_project_labels(conn: &Connection, labels: &[ProjectLabel]) -> Result<()> {
    conn.execute("DELETE FROM project_labels", [])?;
    let mut stmt = conn.prepare_cached(
        "INSERT INTO project_labels (id, name, color, is_group) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for label in labels {
        stmt.execute(params![label.id, label.name, label.color, label.is_group])?;
    }
    Ok(())
}

impl Storage {
    pub(crate) fn change_project_link(
        &self,
        project_id: &str,
        id: &str,
        replacement: Option<&ProjectLink>,
    ) -> Result<()> {
        let payload = replacement.map(serde_json::to_string).transpose()?;
        self.pool.write_conn().execute(
            "UPDATE projects SET external_links_json = (
                 SELECT CASE
                     WHEN ?3 IS NULL THEN json_remove(external_links_json, path)
                     ELSE json_set(external_links_json, path, json(?3))
                 END
                 FROM (SELECT COALESCE((SELECT '$[' || key || ']' FROM json_each(projects.external_links_json)
                       WHERE json_extract(value, '$.id') = ?2 LIMIT 1), '$[#]') AS path)
             ) WHERE id = ?1",
            params![project_id, id, payload],
        )?;
        Ok(())
    }

    pub(crate) fn upsert_project_label(&self, label: &ProjectLabel) -> Result<()> {
        self.pool.write_conn().execute(
            "INSERT OR REPLACE INTO project_labels (id, name, color, is_group) VALUES (?1, ?2, ?3, ?4)",
            params![label.id, label.name, label.color, label.is_group],
        )?;
        Ok(())
    }

    pub fn list_project_labels(&self) -> Result<Vec<ProjectLabel>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, name, color, is_group FROM project_labels ORDER BY name, id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ProjectLabel {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                is_group: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn set_project_labels(
        &self,
        project: &str,
        labels: &[(String, String)],
    ) -> Result<()> {
        let (ids, names): (Vec<_>, Vec<_>) = labels.iter().map(|(id, name)| (id, name)).unzip();
        self.pool.write_conn().execute(
            "UPDATE projects SET label_ids_json = ?2, label_names_json = ?3 WHERE id = ?1",
            params![
                project,
                serde_json::to_string(&ids)?,
                serde_json::to_string(&names)?
            ],
        )?;
        Ok(())
    }

    pub(crate) fn upsert_milestone(&self, milestone: &ProjectMilestone) -> Result<()> {
        Ok(insert_milestone(&self.pool.write_conn(), milestone)?)
    }

    pub(crate) fn get_milestone(&self, id: &str) -> Result<Option<ProjectMilestone>> {
        Ok(self.pool.read_conn()?.query_row(
            "SELECT id, project_id, name, description, target_date, sort_order, progress FROM project_milestones WHERE id = ?1",
            [id], map_milestone,
        ).optional()?)
    }

    pub(crate) fn delete_milestone(&self, id: &str) -> Result<()> {
        self.pool
            .write_conn()
            .execute("DELETE FROM project_milestones WHERE id = ?1", [id])?;
        Ok(())
    }

    pub(crate) fn get_project_update(&self, id: &str) -> Result<Option<ProjectUpdate>> {
        Ok(self.pool.read_conn()?.query_row(
            "SELECT id, project_id, body, health, user_name, created_at, url FROM project_updates WHERE id = ?1",
            [id], map_update,
        ).optional()?)
    }

    pub(crate) fn delete_project_update(&self, id: &str) -> Result<()> {
        self.pool
            .write_conn()
            .execute("DELETE FROM project_updates WHERE id = ?1", [id])?;
        Ok(())
    }
}
