//! Workspace metadata (teams, workflow states, cycles, projects, labels, users) and sync cursor
//! persistence.

use anyhow::{Context, Result};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use super::{projects::upsert_project_conn, Storage};
use crate::models::{
    workspace::MemberWorkload, EstimationType, LinearCycle, LinearLabel, LinearTeam, LinearUser,
    WorkflowState, WorkflowStateType, WorkspaceMetadata,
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
                "INSERT INTO teams (id, key, name, description, color, cycles_enabled,
                    triage_enabled, issue_estimation_type, issue_estimation_allow_zero,
                    issue_estimation_extended, default_issue_state_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(id) DO UPDATE SET
                   key = excluded.key,
                   name = excluded.name,
                   description = excluded.description,
                   color = excluded.color,
                   cycles_enabled = excluded.cycles_enabled,
                   triage_enabled = excluded.triage_enabled,
                   issue_estimation_type = excluded.issue_estimation_type,
                   issue_estimation_allow_zero = excluded.issue_estimation_allow_zero,
                   issue_estimation_extended = excluded.issue_estimation_extended,
                   default_issue_state_id = excluded.default_issue_state_id",
            )?;
            for t in &meta.teams {
                stmt.execute(params![
                    t.id,
                    t.key,
                    t.name,
                    t.description,
                    t.color,
                    t.cycles_enabled,
                    t.triage_enabled,
                    t.estimation_type.as_str(),
                    t.estimation_allow_zero,
                    t.estimation_extended,
                    t.default_issue_state_id
                ])?;
            }
        }

        upsert_workflow_states(&tx, &meta.workflow_states)?;

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO cycles (id, number, name, starts_at, ends_at, progress, is_active, team_id,
                    scope_history_json, completed_scope_history_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                   number = excluded.number,
                   name = excluded.name,
                   starts_at = excluded.starts_at,
                   ends_at = excluded.ends_at,
                   progress = excluded.progress,
                   is_active = excluded.is_active,
                   team_id = excluded.team_id,
                   scope_history_json = excluded.scope_history_json,
                   completed_scope_history_json = excluded.completed_scope_history_json",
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
                    c.team_id,
                    serde_json::to_string(&c.scope_history)?,
                    serde_json::to_string(&c.completed_scope_history)?
                ])?;
            }
        }

        if let Some(labels) = &meta.project_labels {
            super::projects::replace_project_labels(&tx, labels)?;
        }

        for p in &meta.projects {
            upsert_project_conn(&tx, p)?;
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
                "INSERT INTO users (id, name, display_name, email, active, url)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   display_name = excluded.display_name,
                   email = excluded.email,
                   active = excluded.active,
                   url = excluded.url",
            )?;
            for u in &meta.users {
                stmt.execute(params![
                    u.id,
                    u.name,
                    u.display_name,
                    u.email,
                    i32::from(u.active),
                    u.url
                ])?;
            }
        }

        if let Some(templates) = &meta.templates {
            super::issue_stage3::replace_templates(&tx, templates)?;
        }
        tx.commit()
            .context("Failed to commit workspace metadata transaction")?;
        Ok(())
    }

    /// Whether any team is cached, without reading them.
    pub fn has_teams(&self) -> Result<bool> {
        let conn = self.pool.read_conn()?;
        Ok(conn.query_row("SELECT EXISTS (SELECT 1 FROM teams)", [], |r| r.get(0))?)
    }

    pub fn list_teams(&self) -> Result<Vec<LinearTeam>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, key, name, description, color, cycles_enabled, triage_enabled,
                issue_estimation_type, issue_estimation_allow_zero, issue_estimation_extended,
                default_issue_state_id FROM teams ORDER BY key ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LinearTeam {
                id: row.get(0)?,
                key: row.get(1)?,
                name: row.get(2)?,
                description: row.get(3)?,
                color: row.get(4)?,
                cycles_enabled: row.get(5)?,
                triage_enabled: row.get(6)?,
                estimation_type: EstimationType::from_wire(row.get_ref(7)?.as_str()?),
                estimation_allow_zero: row.get(8)?,
                estimation_extended: row.get(9)?,
                default_issue_state_id: row.get(10)?,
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
                "SELECT id, number, name, starts_at, ends_at, progress, is_active, team_id,
                        scope_history_json, completed_scope_history_json
                 FROM cycles WHERE team_id = ?1 ORDER BY number DESC",
            )?;
            let rows = stmt.query_map([tid], map_cycle)?;
            for row in rows {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare_cached(
                "SELECT id, number, name, starts_at, ends_at, progress, is_active, team_id,
                        scope_history_json, completed_scope_history_json
                 FROM cycles ORDER BY is_active DESC, number DESC",
            )?;
            let rows = stmt.query_map([], map_cycle)?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub(crate) fn upsert_label(&self, label: &LinearLabel) -> Result<()> {
        self.pool.write_conn().execute(
            "INSERT INTO labels (id, name, color, team_id) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color,
                 team_id = excluded.team_id",
            params![label.id, label.name, label.color, label.team_id],
        )?;
        Ok(())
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

    pub(crate) fn cached_members_workload(&self) -> Result<Vec<MemberWorkload>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT u.id, u.name, u.display_name, u.active, COALESCE(open.count, 0) FROM users u
             LEFT JOIN (SELECT assignee_id, COUNT(*) AS count FROM issues
                 WHERE archived = 0 AND state_type NOT IN ('completed', 'canceled') GROUP BY assignee_id
             ) open ON open.assignee_id = u.id ORDER BY u.display_name, u.id",
        )?;
        let members = stmt.query_map([], |row| {
            Ok(MemberWorkload {
                id: row.get(0)?,
                name: row.get(1)?,
                display_name: row.get(2)?,
                active: row.get(3)?,
                cached_open_issues: row.get::<_, i64>(4)? as usize,
            })
        })?;
        Ok(members.collect::<rusqlite::Result<_>>()?)
    }

    pub fn list_users(&self) -> Result<Vec<LinearUser>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(
            "SELECT id, name, display_name, email, active, url FROM users ORDER BY display_name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LinearUser {
                id: row.get(0)?,
                name: row.get(1)?,
                display_name: row.get(2)?,
                email: row.get(3)?,
                active: row.get::<_, i32>(4)? != 0,
                url: row.get(5)?,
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

fn upsert_workflow_states(tx: &Transaction<'_>, states: &[WorkflowState]) -> Result<()> {
    if states.is_empty() {
        return Ok(());
    }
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
    for state in states {
        stmt.execute(params![
            state.id,
            state.name,
            state.state_type.as_str(),
            state.color,
            state.position,
            state.team_id
        ])?;
    }
    tx.execute(
        "UPDATE issues SET state_type = (
             SELECT w.state_type FROM workflow_states w WHERE w.id = issues.state_id
         ) WHERE state_id IN (SELECT id FROM workflow_states)",
        [],
    )?;
    Ok(())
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
        scope_history: serde_json::from_str(row.get_ref(8)?.as_str()?).unwrap_or_default(),
        completed_scope_history: serde_json::from_str(row.get_ref(9)?.as_str()?)
            .unwrap_or_default(),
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
