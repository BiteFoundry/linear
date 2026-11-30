//! Workspace metadata (teams, workflow states, cycles, projects, labels, users) and sync cursor
//! persistence.

use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use super::Storage;
use crate::models::{
    LinearCycle, LinearLabel, LinearProject, LinearTeam, LinearUser, WorkflowState,
    WorkflowStateType, WorkspaceMetadata,
};

impl Storage {
    /// Atomically replaces all cached workspace metadata tables inside a single transaction.
    pub fn upsert_workspace_metadata(&self, meta: &WorkspaceMetadata) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start workspace metadata transaction")?;

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO teams (id, key, name, description, color)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                   key = excluded.key,
                   name = excluded.name,
                   description = excluded.description,
                   color = excluded.color",
            )?;
            for t in &meta.teams {
                stmt.execute(params![t.id, t.key, t.name, t.description, t.color])?;
            }
        }

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO workflow_states (id, name, state_type, color, position, team_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   state_type = excluded.state_type,
                   color = excluded.color,
                   position = excluded.position,
                   team_id = excluded.team_id",
            )?;
            for s in &meta.workflow_states {
                stmt.execute(params![
                    s.id,
                    s.name,
                    s.state_type.as_str(),
                    s.color,
                    s.position,
                    s.team_id
                ])?;
            }
        }

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO cycles (id, number, name, starts_at, ends_at, progress, is_active, team_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                   number = excluded.number,
                   name = excluded.name,
                   starts_at = excluded.starts_at,
                   ends_at = excluded.ends_at,
                   progress = excluded.progress,
                   is_active = excluded.is_active,
                   team_id = excluded.team_id",
            )?;
            for c in &meta.cycles {
                stmt.execute(params![
                    c.id,
                    c.number,
                    c.name,
                    c.starts_at,
                    c.ends_at,
                    c.progress,
                    i32::from(c.is_active),
                    c.team_id
                ])?;
            }
        }

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO projects (id, name, state, progress, target_date, lead_name, description)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   state = excluded.state,
                   progress = excluded.progress,
                   target_date = excluded.target_date,
                   lead_name = excluded.lead_name,
                   description = excluded.description",
            )?;
            for p in &meta.projects {
                stmt.execute(params![
                    p.id,
                    p.name,
                    p.state,
                    p.progress,
                    p.target_date,
                    p.lead_name,
                    p.description
                ])?;
            }
        }

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO labels (id, name, color, team_id)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   color = excluded.color,
                   team_id = excluded.team_id",
            )?;
            for l in &meta.labels {
                stmt.execute(params![l.id, l.name, l.color, l.team_id])?;
            }
        }

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO users (id, name, display_name, email, active)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   display_name = excluded.display_name,
                   email = excluded.email,
                   active = excluded.active",
            )?;
            for u in &meta.users {
                stmt.execute(params![
                    u.id,
                    u.name,
                    u.display_name,
                    u.email,
                    i32::from(u.active)
                ])?;
            }
        }

        tx.commit()
            .context("Failed to commit workspace metadata transaction")?;
        Ok(())
    }

    pub fn list_teams(&self) -> Result<Vec<LinearTeam>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, key, name, description, color FROM teams ORDER BY key ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LinearTeam {
                id: row.get(0)?,
                key: row.get(1)?,
                name: row.get(2)?,
                description: row.get(3)?,
                color: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn list_workflow_states(&self, team_id: Option<&str>) -> Result<Vec<WorkflowState>> {
        let conn = self.pool.read_conn()?;
        let mut out = Vec::new();
        if let Some(tid) = team_id {
            let mut stmt = conn.prepare_cached(
                "SELECT id, name, state_type, color, position, team_id
                 FROM workflow_states WHERE team_id = ?1 ORDER BY position ASC, name ASC",
            )?;
            let rows = stmt.query_map([tid], map_workflow_state)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare_cached(
                "SELECT id, name, state_type, color, position, team_id
                 FROM workflow_states ORDER BY team_id ASC, position ASC, name ASC",
            )?;
            let rows = stmt.query_map([], map_workflow_state)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn list_cycles(&self, team_id: Option<&str>) -> Result<Vec<LinearCycle>> {
        let conn = self.pool.read_conn()?;
        let mut out = Vec::new();
        if let Some(tid) = team_id {
            let mut stmt = conn.prepare_cached(
                "SELECT id, number, name, starts_at, ends_at, progress, is_active, team_id
                 FROM cycles WHERE team_id = ?1 ORDER BY number DESC",
            )?;
            let rows = stmt.query_map([tid], map_cycle)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare_cached(
                "SELECT id, number, name, starts_at, ends_at, progress, is_active, team_id
                 FROM cycles ORDER BY is_active DESC, number DESC",
            )?;
            let rows = stmt.query_map([], map_cycle)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn list_projects(&self) -> Result<Vec<LinearProject>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, name, state, progress, target_date, lead_name, description
             FROM projects ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LinearProject {
                id: row.get(0)?,
                name: row.get(1)?,
                state: row.get(2)?,
                progress: row.get(3)?,
                target_date: row.get(4)?,
                lead_name: row.get(5)?,
                description: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn list_labels(&self, team_id: Option<&str>) -> Result<Vec<LinearLabel>> {
        let conn = self.pool.read_conn()?;
        let mut out = Vec::new();
        if let Some(tid) = team_id {
            let mut stmt = conn.prepare_cached(
                "SELECT id, name, color, team_id FROM labels
                 WHERE team_id = ?1 OR team_id IS NULL ORDER BY name ASC",
            )?;
            let rows = stmt.query_map([tid], map_label)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = conn
                .prepare_cached("SELECT id, name, color, team_id FROM labels ORDER BY name ASC")?;
            let rows = stmt.query_map([], map_label)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn list_users(&self) -> Result<Vec<LinearUser>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, name, display_name, email, active FROM users ORDER BY display_name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LinearUser {
                id: row.get(0)?,
                name: row.get(1)?,
                display_name: row.get(2)?,
                email: row.get(3)?,
                active: row.get::<_, i32>(4)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Reads a persisted sync cursor value by key (e.g. `"issues_updated_at"`).
    pub fn get_sync_cursor(&self, key: &str) -> Result<Option<String>> {
        let conn = self.pool.read_conn()?;
        let val = conn
            .query_row(
                "SELECT value FROM sync_cursors WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val)
    }

    /// Persists a sync cursor key/value atomically.
    pub fn set_sync_cursor(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.pool.write_conn();
        let now = chrono::Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO sync_cursors (key, value, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now],
        )?;
        Ok(())
    }
}

fn map_workflow_state(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkflowState> {
    let raw_type: String = row.get(2)?;
    Ok(WorkflowState {
        id: row.get(0)?,
        name: row.get(1)?,
        state_type: WorkflowStateType::from_str_lossy(&raw_type),
        color: row.get(3)?,
        position: row.get(4)?,
        team_id: row.get(5)?,
    })
}

fn map_cycle(row: &rusqlite::Row<'_>) -> rusqlite::Result<LinearCycle> {
    Ok(LinearCycle {
        id: row.get(0)?,
        number: row.get(1)?,
        name: row.get(2)?,
        starts_at: row.get(3)?,
        ends_at: row.get(4)?,
        progress: row.get(5)?,
        is_active: row.get::<_, i32>(6)? != 0,
        team_id: row.get(7)?,
    })
}

fn map_label(row: &rusqlite::Row<'_>) -> rusqlite::Result<LinearLabel> {
    Ok(LinearLabel {
        id: row.get(0)?,
        name: row.get(1)?,
        color: row.get(2)?,
        team_id: row.get(3)?,
    })
}
