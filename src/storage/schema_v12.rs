use anyhow::Result;
use rusqlite::Transaction;

pub(super) fn migrate_v12(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE issues ADD COLUMN sub_issue_sort_order REAL;
         ALTER TABLE issues ADD COLUMN sla_started_at TEXT;
         ALTER TABLE issues ADD COLUMN sla_medium_risk_at TEXT;
         ALTER TABLE issues ADD COLUMN sla_high_risk_at TEXT;
         ALTER TABLE issues ADD COLUMN sla_breaches_at TEXT;
         ALTER TABLE issues ADD COLUMN sla_type TEXT;
         ALTER TABLE issues ADD COLUMN completed_at TEXT;
         ALTER TABLE issues ADD COLUMN canceled_at TEXT;
         ALTER TABLE issue_attachments ADD COLUMN metadata_json TEXT;
         ALTER TABLE documents ADD COLUMN issue_id TEXT;
         CREATE INDEX idx_documents_issue_id ON documents (issue_id);
         CREATE TABLE view_prefs (
             workspace_id TEXT NOT NULL,
             viewer_id TEXT NOT NULL,
             view_key TEXT NOT NULL,
             sort TEXT NOT NULL,
             grouping TEXT NOT NULL,
             layout TEXT NOT NULL,
             PRIMARY KEY (workspace_id, viewer_id, view_key)
         );
         DELETE FROM sync_cursors
         WHERE key IN ('issues_updated_at', 'documents_updated_at', 'knowledge_synced_at');",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use bitefoundry_sqlite::run_migrations;
    use rusqlite::Connection;

    use crate::storage::{
        schema::{migrate_and_ensure_fts, MIGRATIONS},
        Storage,
    };

    #[test]
    fn upgrades_v11_and_backfills_issue_fields_without_losing_cached_issues() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linear.db");
        let mut conn = Connection::open(&path).unwrap();
        run_migrations(&mut conn, &MIGRATIONS[..11]).unwrap();
        conn.execute_batch(
            "INSERT INTO issues (
                id, identifier, identifier_lower, title, state_id, state_name,
                state_type, team_id, team_key, created_at, updated_at)
             VALUES ('issue', 'ENG-1', 'eng-1', 'Keep me', 'todo', 'Todo',
                'unstarted', 'team', 'ENG', '2026-01-01', '2026-01-02');
             INSERT INTO sync_cursors (key, value, updated_at) VALUES
                ('issues_updated_at', 'old', '2026-01-02'),
                ('documents_updated_at', 'old', '2026-01-02'),
                ('knowledge_synced_at', 'old', '2026-01-02'),
                ('inbox_synced_at', 'keep', '2026-01-02');",
        )
        .unwrap();
        migrate_and_ensure_fts(&mut conn).unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 13);
        conn.prepare("SELECT metadata_json FROM issue_attachments")
            .unwrap();
        conn.prepare("SELECT issue_id FROM documents INDEXED BY idx_documents_issue_id")
            .unwrap();
        drop(conn);

        let storage = Storage::open(&path).unwrap();
        for key in [
            "issues_updated_at",
            "documents_updated_at",
            "knowledge_synced_at",
        ] {
            assert_eq!(storage.get_sync_cursor(key).unwrap(), None);
        }
        assert_eq!(
            storage
                .get_sync_cursor("inbox_synced_at")
                .unwrap()
                .as_deref(),
            Some("keep")
        );
        let mut issue = storage.get_issue("ENG-1").unwrap().unwrap();
        assert_eq!(issue.title, "Keep me");
        assert_eq!(issue.sub_issue_sort_order, None);
        assert_eq!(issue.sla_breaches_at, None);
        issue.sub_issue_sort_order = Some(-3.25);
        issue.sla_started_at = Some("2026-01-01T00:00:00Z".into());
        issue.sla_medium_risk_at = Some("2026-01-02T00:00:00Z".into());
        issue.sla_high_risk_at = Some("2026-01-03T00:00:00Z".into());
        issue.sla_breaches_at = Some("2026-01-04T00:00:00Z".into());
        issue.sla_type = Some("all".into());
        issue.completed_at = Some("2026-01-02T17:00:00Z".into());
        issue.canceled_at = Some("2026-01-05T00:00:00Z".into());
        storage
            .upsert_issues_batch(std::slice::from_ref(&issue))
            .unwrap();
        assert_eq!(storage.get_issue("ENG-1").unwrap().unwrap(), issue);
    }
}
