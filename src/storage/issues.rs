//! Transactional issue & comment persistence, identifier/UUID resolution, and filtered queries.

use anyhow::{ensure, Context, Result};
use rusqlite::{
    params, params_from_iter, types::Value as SqlValue, Connection, OptionalExtension,
    TransactionBehavior,
};

use super::{
    issue_extras::{list_extras_conn, IssueExtras},
    Storage,
};
use crate::models::{IssueDetail, IssueFilter, LinearComment, LinearIssue, WorkflowStateType};

pub(super) const COMMENT_SELECT_COLS: &str =
    "id, issue_id, body, user_id, user_name, created_at, updated_at, parent_id, edited_at,
     resolved_at, resolving_user_name";

pub(crate) const ISSUE_SELECT_COLS: &str = "
    id, identifier, title, description, priority, estimate,
    state_id, state_name, state_type, team_id, team_key,
    assignee_id, assignee_name, cycle_id, cycle_name,
    project_id, project_name, parent_id, parent_identifier,
    label_ids_json, label_names_json, url, archived,
    created_at, updated_at, due_date, branch_name, sort_order,
    creator_id, creator_name, project_milestone_id, project_milestone_name, snoozed_until_at,
    subscriber_ids_json, subscriber_names_json, sub_issue_sort_order,
    sla_started_at, sla_medium_risk_at, sla_high_risk_at,
    sla_breaches_at, sla_type, completed_at, canceled_at
";

impl Storage {
    /// Atomically upserts a batch of issues and refreshes their `issues_fts` index rows.
    pub fn upsert_issues_batch(&self, issues: &[LinearIssue]) -> Result<usize> {
        self.upsert_issues(issues, false)
    }

    pub(crate) fn upsert_issues(&self, issues: &[LinearIssue], subscribers: bool) -> Result<usize> {
        self.write_issues_batch(issues, subscribers, true)
    }

    pub(crate) fn insert_issues_batch(&self, issues: &[LinearIssue]) -> Result<usize> {
        self.write_issues_batch(issues, false, false)
    }

    fn write_issues_batch(
        &self,
        issues: &[LinearIssue],
        subscribers: bool,
        replace_existing: bool,
    ) -> Result<usize> {
        if issues.is_empty() {
            return Ok(0);
        }
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start issue batch upsert transaction")?;

        {
            let mut upsert_stmt = tx.prepare_cached(
                "INSERT INTO issues (
                    id, identifier, identifier_lower, title, description, priority, estimate,
                    state_id, state_name, state_type, team_id, team_key,
                    assignee_id, assignee_name, cycle_id, cycle_name,
                    project_id, project_name, parent_id, parent_identifier,
                    label_ids_json, label_names_json, url, archived,
                    created_at, updated_at, due_date, branch_name, sort_order,
                    creator_id, creator_name, project_milestone_id, project_milestone_name,
                    snoozed_until_at, subscriber_ids_json, subscriber_names_json, sub_issue_sort_order,
                    sla_started_at, sla_medium_risk_at, sla_high_risk_at,
                    sla_breaches_at, sla_type, completed_at, canceled_at
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                    ?8, ?9, ?10, ?11, ?12,
                    ?13, ?14, ?15, ?16,
                    ?17, ?18, ?19, ?20,
                    ?21, ?22, ?23, ?24,
                    ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36,
                    ?37, ?38, ?39, ?40, ?41, ?42, ?43, ?44
                )
                ON CONFLICT(id) DO UPDATE SET
                    identifier = excluded.identifier,
                    identifier_lower = excluded.identifier_lower,
                    title = excluded.title,
                    description = excluded.description,
                    priority = excluded.priority,
                    estimate = excluded.estimate,
                    state_id = excluded.state_id,
                    state_name = excluded.state_name,
                    state_type = excluded.state_type,
                    team_id = excluded.team_id,
                    team_key = excluded.team_key,
                    assignee_id = excluded.assignee_id,
                    assignee_name = excluded.assignee_name,
                    cycle_id = excluded.cycle_id,
                    cycle_name = excluded.cycle_name,
                    project_id = excluded.project_id,
                    project_name = excluded.project_name,
                    parent_id = excluded.parent_id,
                    parent_identifier = excluded.parent_identifier,
                    label_ids_json = excluded.label_ids_json,
                    label_names_json = excluded.label_names_json,
                    url = excluded.url,
                    archived = excluded.archived,
                    created_at = excluded.created_at,
                    updated_at = excluded.updated_at,
                    due_date = excluded.due_date,
                    branch_name = excluded.branch_name,
                    sort_order = excluded.sort_order,
                    creator_id = excluded.creator_id,
                    creator_name = excluded.creator_name,
                    project_milestone_id = excluded.project_milestone_id,
                    project_milestone_name = excluded.project_milestone_name,
                    snoozed_until_at = excluded.snoozed_until_at,
                    sub_issue_sort_order = excluded.sub_issue_sort_order,
                    sla_started_at = excluded.sla_started_at,
                    sla_medium_risk_at = excluded.sla_medium_risk_at,
                    sla_high_risk_at = excluded.sla_high_risk_at,
                    sla_breaches_at = excluded.sla_breaches_at,
                    sla_type = excluded.sla_type,
                    completed_at = excluded.completed_at,
                    canceled_at = excluded.canceled_at,
                    subscriber_ids_json = CASE WHEN ?45 THEN excluded.subscriber_ids_json ELSE issues.subscriber_ids_json END,
                    subscriber_names_json = CASE WHEN ?45 THEN excluded.subscriber_names_json ELSE issues.subscriber_names_json END
                WHERE ?46",
            )?;

            for issue in issues {
                let label_ids_json =
                    serde_json::to_string(&issue.label_ids).unwrap_or_else(|_| "[]".to_string());
                let label_names_json =
                    serde_json::to_string(&issue.label_names).unwrap_or_else(|_| "[]".to_string());
                let changed = upsert_stmt.execute(params![
                    issue.id,
                    issue.identifier,
                    issue.identifier.to_ascii_lowercase(),
                    issue.title,
                    issue.description,
                    issue.priority,
                    issue.estimate,
                    issue.state_id,
                    issue.state_name,
                    issue.state_type.as_str(),
                    issue.team_id,
                    issue.team_key,
                    issue.assignee_id,
                    issue.assignee_name,
                    issue.cycle_id,
                    issue.cycle_name,
                    issue.project_id,
                    issue.project_name,
                    issue.parent_id,
                    issue.parent_identifier,
                    label_ids_json,
                    label_names_json,
                    issue.url,
                    i32::from(issue.archived),
                    issue.created_at,
                    issue.updated_at,
                    issue.due_date,
                    issue.branch_name,
                    issue.sort_order,
                    issue.creator_id,
                    issue.creator_name,
                    issue.project_milestone_id,
                    issue.project_milestone_name,
                    issue.snoozed_until_at,
                    serde_json::to_string(&issue.subscriber_ids)?,
                    serde_json::to_string(&issue.subscriber_names)?,
                    issue.sub_issue_sort_order,
                    issue.sla_started_at,
                    issue.sla_medium_risk_at,
                    issue.sla_high_risk_at,
                    issue.sla_breaches_at,
                    issue.sla_type,
                    issue.completed_at,
                    issue.canceled_at,
                    subscribers,
                    replace_existing,
                ])?;
                ensure!(changed == 1, "Issue ID already exists: {}", issue.id);
                refresh_issue_fts(&tx, issue)?;
            }
        }

        tx.commit()
            .context("Failed to commit issue batch upsert transaction")?;
        Ok(issues.len())
    }

    /// Upserts comments for an issue and updates its FTS5 document with the aggregated comment text.
    pub fn upsert_comments(&self, issue_id: &str, comments: &[LinearComment]) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start comment upsert transaction")?;
        upsert_comments_conn(&tx, issue_id, comments)?;
        tx.commit()
            .context("Failed to commit comment upsert transaction")?;
        Ok(())
    }

    /// Looks up a single issue by exact UUID OR case-insensitive identifier (`ENG-123` / `eng-123`).
    pub fn get_issue(&self, id_or_identifier: &str) -> Result<Option<LinearIssue>> {
        let key = id_or_identifier.trim();
        if key.is_empty() {
            return Ok(None);
        }
        let conn = self.pool.read_conn()?;
        let sql = format!(
            "SELECT {ISSUE_SELECT_COLS} FROM issues
             WHERE id = ?1 OR identifier_lower = ?2 LIMIT 1"
        );
        let row = conn
            .query_row(&sql, params![key, key.to_ascii_lowercase()], map_issue_row)
            .optional()?;
        Ok(row)
    }

    pub(crate) fn neighbor_issue_rank(
        &self,
        excluded: &str,
        parent: Option<&str>,
        anchor: f64,
        after: bool,
    ) -> Result<Option<f64>> {
        let column = if parent.is_some() {
            "sub_issue_sort_order"
        } else {
            "sort_order"
        };
        let (aggregate, side) = if after { ("MIN", ">") } else { ("MAX", "<") };
        let sql = format!(
            "SELECT {aggregate}({column}) FROM issues
             WHERE archived = 0 AND id != ?1 AND (?2 IS NULL OR parent_id = ?2)
               AND {column} {side} ?3"
        );
        Ok(self
            .pool
            .read_conn()?
            .query_row(&sql, params![excluded, parent, anchor], |r| r.get(0))?)
    }

    /// Loads an issue together with its cached comments and sub-issues.
    pub fn get_issue_detail(&self, id_or_identifier: &str) -> Result<Option<IssueDetail>> {
        let Some(issue) = self.get_issue(id_or_identifier)? else {
            return Ok(None);
        };
        let conn = self.pool.read_conn()?;
        let comments = list_comments_conn(&conn, &issue.id)?;
        let sub_sql = format!(
            "SELECT {ISSUE_SELECT_COLS} FROM issues
             WHERE parent_id = ?1 AND archived = 0
             ORDER BY sub_issue_sort_order ASC NULLS LAST, priority ASC, updated_at DESC"
        );
        let mut stmt = conn.prepare_cached(&sub_sql)?;
        let sub_issues = stmt
            .query_map([&issue.id], map_issue_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let (relations, attachments, reactions) = list_extras_conn(&conn, &issue.id)?;
        Ok(Some(IssueDetail {
            issue,
            comments,
            sub_issues,
            relations,
            attachments,
            reactions,
        }))
    }

    /// Loads an issue's cached comments and its relations, attachments, and reactions.
    pub(crate) fn get_issue_comments_and_extras(
        &self,
        issue_id: &str,
    ) -> Result<(Vec<LinearComment>, IssueExtras)> {
        let conn = self.pool.read_conn()?;
        let comments = list_comments_conn(&conn, issue_id)?;
        Ok((comments, list_extras_conn(&conn, issue_id)?))
    }

    /// Queries cached issues using optional team, state, assignee, cycle, project, and label filters.
    pub fn list_issues_filtered(&self, filter: &IssueFilter) -> Result<Vec<LinearIssue>> {
        let conn = self.pool.read_conn()?;
        let mut clauses: Vec<String> = Vec::new();
        let mut values: Vec<SqlValue> = Vec::new();

        if !filter.include_archived {
            clauses.push("archived = 0".to_string());
        }
        if let Some(ref team_key) = filter.team_key {
            let trimmed = team_key.trim();
            if !trimmed.is_empty() {
                clauses.push("lower(team_key) = lower(?)".to_string());
                values.push(SqlValue::Text(trimmed.to_string()));
            }
        }
        if let Some(state_type) = filter.state_type {
            clauses.push("state_type = ?".to_string());
            values.push(SqlValue::Text(state_type.as_str().to_string()));
        }
        if let Some(now) = &filter.triage_visible_at {
            clauses.push(
                "(snoozed_until_at IS NULL OR julianday(snoozed_until_at) <= julianday(?))"
                    .to_string(),
            );
            values.push(SqlValue::Text(now.clone()));
        }
        if let Some(ref state_id) = filter.state_id {
            clauses.push("state_id = ?".to_string());
            values.push(SqlValue::Text(state_id.clone()));
        }
        if let Some(ref assignee_id) = filter.assignee_id {
            clauses.push("assignee_id = ?".to_string());
            values.push(SqlValue::Text(assignee_id.clone()));
        }
        if let Some(id) = &filter.creator_id {
            clauses.push("creator_id = ?".to_string());
            values.push(SqlValue::Text(id.clone()));
        }
        if let Some(id) = &filter.subscriber_id {
            clauses.push(
                "EXISTS (SELECT 1 FROM json_each(subscriber_ids_json) WHERE value = ?)".to_string(),
            );
            values.push(SqlValue::Text(id.clone()));
        }
        if let Some(priority) = filter.priority {
            clauses.push("priority = ?".to_string());
            values.push(SqlValue::Integer(i64::from(priority)));
        }
        if let Some(ref cycle_id) = filter.cycle_id {
            clauses.push("cycle_id = ?".to_string());
            values.push(SqlValue::Text(cycle_id.clone()));
        }
        if let Some(ref project_id) = filter.project_id {
            clauses.push("project_id = ?".to_string());
            values.push(SqlValue::Text(project_id.clone()));
        }
        if let Some(ref label_name) = filter.label_name {
            let escaped = bitefoundry_sqlite::escape_like(label_name.trim());
            clauses.push(r"lower(label_names_json) LIKE lower(?) ESCAPE '\'".to_string());
            values.push(SqlValue::Text(format!("%\"{escaped}\"%")));
        }

        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let limit = filter.limit.clamp(1, 500) as i64;
        values.push(SqlValue::Integer(limit));

        let sql = format!(
            "SELECT {ISSUE_SELECT_COLS} FROM issues {where_sql}
             ORDER BY updated_at DESC, identifier ASC LIMIT ?"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(values), map_issue_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Returns total count of non-archived cached issues.
    pub fn count_issues(&self) -> Result<usize> {
        let conn = self.pool.read_conn()?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM issues WHERE archived = 0", [], |r| {
                r.get(0)
            })?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    pub(crate) fn upsert_issue_with_subscribers(&self, issue: &LinearIssue) -> Result<()> {
        self.upsert_issues(std::slice::from_ref(issue), true)?;
        Ok(())
    }

    /// Sets the archived flag of a cached issue; returns whether a row matched.
    pub fn set_issue_archived(&self, id_or_identifier: &str, archived: bool) -> Result<bool> {
        let mut conn = self.pool.write_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = id_or_identifier.trim();
        let changed = tx.execute(
            "UPDATE issues SET archived = ?3 WHERE id = ?1 OR identifier_lower = ?2",
            params![key, key.to_ascii_lowercase(), i32::from(archived)],
        )?;
        tx.commit()?;
        Ok(changed > 0)
    }
}

pub(crate) fn map_issue_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LinearIssue> {
    let raw_state_type: String = row.get(8)?;
    let label_ids_json: String = row.get(19)?;
    let label_names_json: String = row.get(20)?;
    let label_ids: Vec<String> = serde_json::from_str(&label_ids_json).unwrap_or_default();
    let label_names: Vec<String> = serde_json::from_str(&label_names_json).unwrap_or_default();

    Ok(LinearIssue {
        id: row.get(0)?,
        identifier: row.get(1)?,
        title: row.get(2)?,
        description: row.get(3)?,
        priority: row.get(4)?,
        estimate: row.get(5)?,
        state_id: row.get(6)?,
        state_name: row.get(7)?,
        state_type: WorkflowStateType::from_str_lossy(&raw_state_type),
        team_id: row.get(9)?,
        team_key: row.get(10)?,
        assignee_id: row.get(11)?,
        assignee_name: row.get(12)?,
        cycle_id: row.get(13)?,
        cycle_name: row.get(14)?,
        project_id: row.get(15)?,
        project_name: row.get(16)?,
        parent_id: row.get(17)?,
        parent_identifier: row.get(18)?,
        label_ids,
        label_names,
        url: row.get(21)?,
        archived: row.get::<_, i32>(22)? != 0,
        created_at: row.get(23)?,
        updated_at: row.get(24)?,
        due_date: row.get(25)?,
        branch_name: row.get(26)?,
        sort_order: row.get(27)?,
        sub_issue_sort_order: row.get(35)?,
        sla_started_at: row.get(36)?,
        sla_medium_risk_at: row.get(37)?,
        sla_high_risk_at: row.get(38)?,
        sla_breaches_at: row.get(39)?,
        sla_type: row.get(40)?,
        completed_at: row.get(41)?,
        canceled_at: row.get(42)?,
        creator_id: row.get(28)?,
        creator_name: row.get(29)?,
        project_milestone_id: row.get(30)?,
        project_milestone_name: row.get(31)?,
        snoozed_until_at: row.get(32)?,
        subscriber_ids: serde_json::from_str(row.get_ref(33)?.as_str()?).unwrap_or_default(),
        subscriber_names: serde_json::from_str(row.get_ref(34)?.as_str()?).unwrap_or_default(),
    })
}

/// Upserts comments and refreshes the issue's FTS row, inside the caller's transaction.
pub(super) fn upsert_comments_conn(
    conn: &Connection,
    issue_id: &str,
    comments: &[LinearComment],
) -> Result<()> {
    {
        let mut stmt = conn.prepare_cached(
            "INSERT INTO issue_comments
                (id, issue_id, body, user_id, user_name, created_at, updated_at, parent_id, edited_at,
                 resolved_at, resolving_user_name)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
               body = excluded.body,
               user_id = excluded.user_id,
               user_name = excluded.user_name,
               updated_at = excluded.updated_at,
               parent_id = excluded.parent_id,
               edited_at = excluded.edited_at,
               resolved_at = excluded.resolved_at,
               resolving_user_name = excluded.resolving_user_name",
        )?;
        for c in comments {
            stmt.execute(params![
                c.id,
                issue_id,
                c.body,
                c.user_id,
                c.user_name,
                c.created_at,
                c.updated_at,
                c.parent_id,
                c.edited_at,
                c.resolved_at,
                c.resolving_user_name,
            ])?;
        }
    }
    if let Some(issue) = get_issue_by_id_conn(conn, issue_id)? {
        refresh_issue_fts(conn, &issue)?;
    }
    Ok(())
}

pub(super) fn get_issue_by_id_conn(
    conn: &Connection,
    issue_id: &str,
) -> Result<Option<LinearIssue>> {
    let sql = format!("SELECT {ISSUE_SELECT_COLS} FROM issues WHERE id = ?1 LIMIT 1");
    Ok(conn.query_row(&sql, [issue_id], map_issue_row).optional()?)
}

fn list_comments_conn(conn: &Connection, issue_id: &str) -> Result<Vec<LinearComment>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COMMENT_SELECT_COLS}
         FROM issue_comments WHERE issue_id = ?1 ORDER BY created_at ASC"
    ))?;
    let rows = stmt
        .query_map([issue_id], map_comment_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub(super) fn map_comment_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LinearComment> {
    Ok(LinearComment {
        id: row.get(0)?,
        issue_id: row.get(1)?,
        body: row.get(2)?,
        user_id: row.get(3)?,
        user_name: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        parent_id: row.get(7)?,
        edited_at: row.get(8)?,
        resolved_at: row.get(9)?,
        resolving_user_name: row.get(10)?,
    })
}

pub(super) fn refresh_issue_fts(conn: &Connection, issue: &LinearIssue) -> Result<()> {
    let comments_text: String = conn
        .query_row(
            "SELECT COALESCE(group_concat(body, ' '), '') FROM issue_comments WHERE issue_id = ?1",
            [&issue.id],
            |r| r.get(0),
        )
        .unwrap_or_default();
    let labels_text = issue.label_names.join(" ");

    conn.execute("DELETE FROM issues_fts WHERE issue_id = ?1", [&issue.id])?;
    conn.execute(
        "INSERT INTO issues_fts (issue_id, identifier, title, description, comments_text, labels_text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            issue.id,
            issue.identifier,
            issue.title,
            issue.description.as_deref().unwrap_or(""),
            comments_text,
            labels_text,
        ],
    )?;
    Ok(())
}
