//! Versioned SQLite schema migrations and FTS5 virtual table setup.

use anyhow::{Context, Result};
use bitefoundry_sqlite::{ensure_fts5_table, run_migrations, FtsTokenizer, MigrationFn};
use rusqlite::{Connection, Transaction};

/// Name of the FTS5 virtual table indexing Linear issues.
pub const ISSUES_FTS_TABLE: &str = "issues_fts";

pub(super) const MIGRATIONS: &[(i64, MigrationFn)] = &[
    (1, migrate_v1),
    (2, migrate_v2),
    (3, migrate_v3),
    (4, migrate_v4),
    (5, migrate_v5),
    (6, migrate_v6),
    (7, migrate_v7),
    (8, migrate_v8),
    (9, migrate_v9),
    (10, migrate_v10),
    (11, migrate_v11),
    (12, super::schema_v12::migrate_v12),
    (13, super::schema_v13::migrate_v13),
    (14, super::schema_v14::migrate_v14),
    (15, migrate_v15),
];

fn migrate_v15(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE issues ADD COLUMN truncated_collections TEXT NOT NULL DEFAULT '[]'",
    )?;
    Ok(())
}

/// Runs all pending schema migrations and ensures the `issues_fts` FTS5 table exists.
pub fn migrate_and_ensure_fts(conn: &mut Connection) -> Result<FtsTokenizer> {
    let _ver = run_migrations(conn, MIGRATIONS)?;
    let tokenizer = ensure_fts5_table(
        conn,
        ISSUES_FTS_TABLE,
        &[
            "issue_id UNINDEXED",
            "identifier",
            "title",
            "description",
            "comments_text",
            "labels_text",
        ],
        None,
        None,
    )
    .context("Failed to initialize issues_fts FTS5 virtual table")?;
    Ok(tokenizer)
}

fn migrate_v1(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS teams (
            id          TEXT PRIMARY KEY,
            key         TEXT NOT NULL,
            name        TEXT NOT NULL,
            description TEXT,
            color       TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_teams_key ON teams (lower(key));

        CREATE TABLE IF NOT EXISTS workflow_states (
            id         TEXT PRIMARY KEY,
            name       TEXT NOT NULL,
            state_type TEXT NOT NULL,
            color      TEXT NOT NULL,
            position   REAL NOT NULL DEFAULT 0.0,
            team_id    TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_workflow_states_team ON workflow_states (team_id, position);

        CREATE TABLE IF NOT EXISTS cycles (
            id        TEXT PRIMARY KEY,
            number    INTEGER NOT NULL,
            name      TEXT,
            starts_at TEXT,
            ends_at   TEXT,
            progress  REAL NOT NULL DEFAULT 0.0,
            is_active INTEGER NOT NULL DEFAULT 0,
            team_id   TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_cycles_team ON cycles (team_id, number DESC);

        CREATE TABLE IF NOT EXISTS projects (
            id          TEXT PRIMARY KEY,
            name        TEXT NOT NULL,
            state       TEXT NOT NULL,
            progress    REAL NOT NULL DEFAULT 0.0,
            target_date TEXT,
            lead_name   TEXT,
            description TEXT
        );

        CREATE TABLE IF NOT EXISTS labels (
            id      TEXT PRIMARY KEY,
            name    TEXT NOT NULL,
            color   TEXT NOT NULL,
            team_id TEXT
        );

        CREATE TABLE IF NOT EXISTS users (
            id           TEXT PRIMARY KEY,
            name         TEXT NOT NULL,
            display_name TEXT NOT NULL,
            email        TEXT,
            active       INTEGER NOT NULL DEFAULT 1
        );

        CREATE TABLE IF NOT EXISTS issues (
            id                TEXT PRIMARY KEY,
            identifier        TEXT NOT NULL,
            identifier_lower  TEXT NOT NULL,
            title             TEXT NOT NULL,
            description       TEXT,
            priority          INTEGER NOT NULL DEFAULT 0,
            estimate          REAL,
            state_id          TEXT NOT NULL,
            state_name        TEXT NOT NULL,
            state_type        TEXT NOT NULL,
            team_id           TEXT NOT NULL,
            team_key          TEXT NOT NULL,
            assignee_id       TEXT,
            assignee_name     TEXT,
            cycle_id          TEXT,
            cycle_name        TEXT,
            project_id        TEXT,
            project_name      TEXT,
            parent_id         TEXT,
            parent_identifier TEXT,
            label_ids_json    TEXT NOT NULL DEFAULT '[]',
            label_names_json  TEXT NOT NULL DEFAULT '[]',
            url               TEXT,
            archived          INTEGER NOT NULL DEFAULT 0,
            created_at        TEXT NOT NULL,
            updated_at        TEXT NOT NULL
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_issues_identifier_lower ON issues (identifier_lower);
        CREATE INDEX IF NOT EXISTS idx_issues_team_key ON issues (lower(team_key));
        CREATE INDEX IF NOT EXISTS idx_issues_updated_at ON issues (updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_issues_state_id ON issues (state_id);
        CREATE INDEX IF NOT EXISTS idx_issues_cycle_id ON issues (cycle_id);
        CREATE INDEX IF NOT EXISTS idx_issues_project_id ON issues (project_id);
        CREATE INDEX IF NOT EXISTS idx_issues_parent_id ON issues (parent_id);

        CREATE TABLE IF NOT EXISTS issue_comments (
            id         TEXT PRIMARY KEY,
            issue_id   TEXT NOT NULL,
            body       TEXT NOT NULL,
            user_id    TEXT,
            user_name  TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_issue_comments_issue ON issue_comments (issue_id, created_at ASC);

        CREATE TABLE IF NOT EXISTS sync_cursors (
            key        TEXT PRIMARY KEY,
            value      TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        "#,
    )
    .context("Failed to execute Linear SQLite v1 schema migration")?;
    Ok(())
}

fn migrate_v2(tx: &Transaction<'_>) -> Result<()> {
    // Issues cached by v1 lack the new columns, and the delta sync only refetches issues
    // updated after its cursor, so the cursor is dropped to refill them on the next sync.
    tx.execute_batch(
        r#"
        ALTER TABLE issues ADD COLUMN due_date TEXT;
        ALTER TABLE issues ADD COLUMN branch_name TEXT;
        ALTER TABLE issues ADD COLUMN sort_order REAL NOT NULL DEFAULT 0.0;
        DELETE FROM sync_cursors WHERE key = 'issues_updated_at';
        "#,
    )
    .context("Failed to execute Linear SQLite v2 schema migration")?;
    Ok(())
}

fn migrate_v3(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        r#"
        CREATE TABLE notifications (
            id                TEXT PRIMARY KEY,
            notification_type TEXT NOT NULL,
            read_at           TEXT,
            snoozed_until_at  TEXT,
            created_at        TEXT NOT NULL,
            updated_at        TEXT NOT NULL,
            actor_name        TEXT,
            issue_id          TEXT,
            issue_identifier  TEXT,
            issue_title       TEXT,
            comment_id        TEXT,
            comment_body      TEXT,
            project_id        TEXT,
            project_name      TEXT
        );
        CREATE INDEX idx_notifications_created ON notifications (created_at DESC);
        "#,
    )
    .context("Failed to execute Linear SQLite v3 schema migration")?;
    Ok(())
}

fn migrate_v4(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        r#"
        ALTER TABLE issue_comments ADD COLUMN parent_id TEXT;
        ALTER TABLE issue_comments ADD COLUMN edited_at TEXT;

        -- One row per side of a relation, so each issue reads it from its own point of view.
        CREATE TABLE issue_relations (
            id               TEXT NOT NULL,
            issue_id         TEXT NOT NULL,
            kind             TEXT NOT NULL,
            other_issue_id   TEXT NOT NULL,
            other_identifier TEXT NOT NULL,
            other_title      TEXT NOT NULL,
            PRIMARY KEY (issue_id, id)
        );

        CREATE TABLE issue_attachments (
            id          TEXT PRIMARY KEY,
            issue_id    TEXT NOT NULL,
            title       TEXT NOT NULL,
            subtitle    TEXT,
            url         TEXT NOT NULL,
            source_type TEXT,
            created_at  TEXT NOT NULL
        );
        CREATE INDEX idx_issue_attachments_issue ON issue_attachments (issue_id, created_at);

        CREATE TABLE issue_reactions (
            id         TEXT PRIMARY KEY,
            issue_id   TEXT NOT NULL,
            comment_id TEXT,
            emoji      TEXT NOT NULL,
            user_id    TEXT,
            user_name  TEXT
        );
        CREATE INDEX idx_issue_reactions_issue ON issue_reactions (issue_id);
        "#,
    )
    .context("Failed to execute Linear SQLite v4 schema migration")?;
    Ok(())
}

fn migrate_v5(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        r#"
        ALTER TABLE projects ADD COLUMN status_name TEXT;
        ALTER TABLE projects ADD COLUMN health TEXT;
        ALTER TABLE projects ADD COLUMN start_date TEXT;
        ALTER TABLE projects ADD COLUMN url TEXT;

        CREATE TABLE project_milestones (
            id          TEXT PRIMARY KEY,
            project_id  TEXT NOT NULL,
            name        TEXT NOT NULL,
            description TEXT,
            target_date TEXT,
            sort_order  REAL NOT NULL DEFAULT 0.0,
            progress    REAL NOT NULL DEFAULT 0.0
        );
        CREATE INDEX idx_project_milestones_project ON project_milestones (project_id, sort_order);

        CREATE TABLE project_updates (
            id         TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            body       TEXT NOT NULL,
            health     TEXT,
            user_name  TEXT,
            created_at TEXT NOT NULL,
            url        TEXT
        );
        CREATE INDEX idx_project_updates_project ON project_updates (project_id, created_at DESC);
        "#,
    )
    .context("Failed to execute Linear SQLite v5 schema migration")?;
    Ok(())
}

fn migrate_v6(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        r#"
        CREATE TABLE documents (
            id              TEXT PRIMARY KEY,
            title           TEXT NOT NULL,
            content         TEXT NOT NULL DEFAULT '',
            icon            TEXT,
            slug_id         TEXT NOT NULL,
            url             TEXT NOT NULL,
            project_id      TEXT,
            project_name    TEXT,
            initiative_id   TEXT,
            initiative_name TEXT,
            creator_name    TEXT,
            created_at      TEXT NOT NULL,
            updated_at      TEXT NOT NULL
        );
        CREATE INDEX idx_documents_updated ON documents (updated_at DESC);

        CREATE TABLE initiatives (
            id               TEXT PRIMARY KEY,
            name             TEXT NOT NULL,
            description      TEXT,
            status           TEXT NOT NULL,
            health           TEXT,
            target_date      TEXT,
            owner_name       TEXT,
            url              TEXT,
            project_ids_json TEXT NOT NULL DEFAULT '[]'
        );

        CREATE TABLE custom_views (
            id          TEXT PRIMARY KEY,
            name        TEXT NOT NULL,
            description TEXT,
            icon        TEXT,
            color       TEXT,
            shared      INTEGER NOT NULL DEFAULT 0,
            model_name  TEXT NOT NULL,
            team_id     TEXT,
            owner_name  TEXT
        );

        -- The issues Linear last returned for a view, in its order.
        CREATE TABLE custom_view_issues (
            view_id  TEXT NOT NULL,
            issue_id TEXT NOT NULL,
            position INTEGER NOT NULL,
            PRIMARY KEY (view_id, issue_id)
        );
        "#,
    )
    .context("Failed to execute Linear SQLite v6 schema migration")?;
    Ok(())
}

fn migrate_v7(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE teams ADD COLUMN cycles_enabled INTEGER NOT NULL DEFAULT 1;
         ALTER TABLE teams ADD COLUMN triage_enabled INTEGER NOT NULL DEFAULT 1;
         ALTER TABLE teams ADD COLUMN issue_estimation_type TEXT NOT NULL DEFAULT 'notUsed';
         ALTER TABLE teams ADD COLUMN issue_estimation_allow_zero INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE teams ADD COLUMN issue_estimation_extended INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE teams ADD COLUMN default_issue_state_id TEXT;
         ALTER TABLE issues ADD COLUMN creator_id TEXT;
         ALTER TABLE issues ADD COLUMN creator_name TEXT;
         ALTER TABLE issues ADD COLUMN project_milestone_id TEXT;
         ALTER TABLE issues ADD COLUMN project_milestone_name TEXT;
         ALTER TABLE issues ADD COLUMN snoozed_until_at TEXT;
         ALTER TABLE issues ADD COLUMN subscriber_ids_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE issues ADD COLUMN subscriber_names_json TEXT NOT NULL DEFAULT '[]';
         DELETE FROM sync_cursors WHERE key = 'issues_updated_at';",
    )?;
    Ok(())
}

fn migrate_v8(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE notifications ADD COLUMN subject_kind TEXT;
         ALTER TABLE notifications ADD COLUMN subject_id TEXT;
         ALTER TABLE notifications ADD COLUMN subject_title TEXT;
         ALTER TABLE notifications ADD COLUMN subject_url TEXT;
         DELETE FROM sync_cursors WHERE key = 'inbox_synced_at';",
    )?;
    Ok(())
}

fn migrate_v9(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE issue_comments ADD COLUMN resolved_at TEXT;
         ALTER TABLE issue_comments ADD COLUMN resolving_user_name TEXT;
         ALTER TABLE users ADD COLUMN url TEXT;
         CREATE TABLE templates (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             description TEXT,
             template_data_json TEXT NOT NULL,
             team_id TEXT,
             sort_order REAL NOT NULL DEFAULT 0.0
         );",
    )
    .context("Failed to migrate Linear cache to v9")
}

fn migrate_v11(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE projects ADD COLUMN content TEXT;
         ALTER TABLE projects ADD COLUMN members_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE projects ADD COLUMN external_links_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE projects ADD COLUMN label_ids_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE projects ADD COLUMN label_names_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE projects ADD COLUMN scope_history_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE projects ADD COLUMN completed_scope_history_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE projects ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE documents ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
         CREATE TABLE project_labels (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             color TEXT NOT NULL,
             is_group INTEGER NOT NULL DEFAULT 0
         );",
    )?;
    Ok(())
}

fn migrate_v10(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "ALTER TABLE cycles ADD COLUMN scope_history_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE cycles ADD COLUMN completed_scope_history_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE custom_views ADD COLUMN filter_data_json TEXT;
         CREATE TABLE favorites (
           id TEXT PRIMARY KEY, fav_type TEXT NOT NULL, sort_order REAL NOT NULL DEFAULT 0.0,
           label TEXT NOT NULL, issue_id TEXT, project_id TEXT, custom_view_id TEXT,
           document_id TEXT, cycle_id TEXT, team_id TEXT, url TEXT
         );
         DELETE FROM sync_cursors WHERE key IN ('knowledge_synced_at', 'issues_updated_at');",
    )
    .context("Failed to migrate Linear cache to v10")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v8_keeps_existing_inbox_and_invalidates_its_sync_cursor() {
        let mut conn = Connection::open_in_memory().unwrap();
        run_migrations(&mut conn, &MIGRATIONS[..7]).unwrap();
        conn.execute_batch(
            "INSERT INTO notifications (id, notification_type, created_at, updated_at, issue_title)
             VALUES ('old', 'issueMention', '', '', 'Retained title');
             INSERT INTO sync_cursors (key, value, updated_at)
             VALUES ('inbox_synced_at', 'old', ''), ('knowledge_synced_at', 'keep', '');",
        )
        .unwrap();
        run_migrations(&mut conn, &MIGRATIONS[..8]).unwrap();
        let (title, kind): (String, Option<String>) = conn
            .query_row(
                "SELECT issue_title, subject_kind FROM notifications WHERE id = 'old'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((title.as_str(), kind), ("Retained title", None));
        assert_eq!(
            conn.query_row("SELECT key FROM sync_cursors", [], |row| row
                .get::<_, String>(0))
                .unwrap(),
            "knowledge_synced_at"
        );
    }

    #[test]
    fn v11_preserves_cached_projects_and_documents() {
        let mut conn = Connection::open_in_memory().unwrap();
        run_migrations(&mut conn, &MIGRATIONS[..10]).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (id, name, state) VALUES ('proj-1', 'Kept', 'started');
             INSERT INTO documents (id, title, slug_id, url, created_at, updated_at)
             VALUES ('doc-1', 'Kept doc', 'doc-1', '', '', '');",
        )
        .unwrap();
        migrate_and_ensure_fts(&mut conn).unwrap();
        let overview = conn.query_row(
            "SELECT name, content, members_json, external_links_json, label_ids_json, label_names_json,
                    scope_history_json, completed_scope_history_json, archived FROM projects",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?,
                (2..8).map(|idx| row.get::<_, String>(idx)).collect::<rusqlite::Result<Vec<_>>>()?,
                row.get::<_, bool>(8)?)),
        ).unwrap();
        assert_eq!(
            overview,
            ("Kept".into(), None, vec!["[]".to_string(); 6], false)
        );
        let archived = conn
            .query_row(
                "SELECT archived FROM documents WHERE id = 'doc-1'",
                [],
                |row| row.get::<_, bool>(0),
            )
            .unwrap();
        assert!(!archived);
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM project_labels", [], |row| row
                .get::<_, u32>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    fn v10_keeps_existing_cycle_and_view_rows() {
        let mut conn = Connection::open_in_memory().unwrap();
        run_migrations(&mut conn, &MIGRATIONS[..9]).unwrap();
        conn.execute_batch(
            "INSERT INTO cycles (id, number, name, team_id) VALUES ('cycle-1', 1, 'Kept', 'team-1');
             INSERT INTO custom_views (id, name, model_name) VALUES ('view-1', 'Kept', 'Issue');
             INSERT INTO sync_cursors (key, value, updated_at)
             VALUES ('issues_updated_at', 'old', ''), ('knowledge_synced_at', 'old', '');",
        )
        .unwrap();
        migrate_and_ensure_fts(&mut conn).unwrap();
        let cycle: (String, String) = conn
            .query_row(
                "SELECT scope_history_json, completed_scope_history_json FROM cycles WHERE id = 'cycle-1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(cycle, ("[]".into(), "[]".into()));
        let view: (String, Option<String>) = conn
            .query_row(
                "SELECT name, filter_data_json FROM custom_views WHERE id = 'view-1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(view, ("Kept".into(), None));
        let favorites: u32 = conn
            .query_row("SELECT count(*) FROM favorites", [], |row| row.get(0))
            .unwrap();
        assert_eq!(favorites, 0);
        let cursors: u32 = conn
            .query_row("SELECT count(*) FROM sync_cursors", [], |row| row.get(0))
            .unwrap();
        assert_eq!(cursors, 0);
    }

    #[test]
    fn v7_upgrades_each_prior_version_and_preserves_unrelated_cursors() {
        for prior in 1..=6 {
            let mut conn = Connection::open_in_memory().unwrap();
            run_migrations(&mut conn, &MIGRATIONS[..prior]).unwrap();
            conn.execute_batch(
                "INSERT INTO teams (id, key, name) VALUES ('team-1', 'ENG', 'Engineering');
                 INSERT INTO issues (id, identifier, identifier_lower, title, state_id, state_name,
                     state_type, team_id, team_key, created_at, updated_at)
                 VALUES ('iss-1', 'ENG-1', 'eng-1', 'Kept', 'st-1', 'Todo', 'unstarted',
                     'team-1', 'ENG', '', '');
                 INSERT INTO sync_cursors (key, value, updated_at)
                     VALUES ('issues_updated_at', 'old', ''), ('other_cursor', 'kept', '');",
            )
            .unwrap();
            migrate_and_ensure_fts(&mut conn).unwrap();
            let settings = conn.query_row(
                "SELECT cycles_enabled, triage_enabled, issue_estimation_type, issue_estimation_allow_zero,
                    issue_estimation_extended, default_issue_state_id FROM teams",
                [],
                |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?, r.get::<_, String>(2)?,
                    r.get::<_, bool>(3)?, r.get::<_, bool>(4)?, r.get::<_, Option<String>>(5)?)),
            ).unwrap();
            assert_eq!(
                settings,
                (true, true, "notUsed".into(), false, false, None),
                "v{prior}"
            );
            let issue = conn
                .query_row(
                    "SELECT title, subscriber_ids_json, subscriber_names_json FROM issues",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    },
                )
                .unwrap();
            assert_eq!(issue, ("Kept".into(), "[]".into(), "[]".into()), "v{prior}");
            let cursor = conn
                .query_row("SELECT value FROM sync_cursors", [], |r| {
                    r.get::<_, String>(0)
                })
                .unwrap();
            let count = conn
                .query_row("SELECT count(*) FROM sync_cursors", [], |r| {
                    r.get::<_, u32>(0)
                })
                .unwrap();
            assert_eq!((count, cursor.as_str()), (1, "kept"), "v{prior}");
        }
    }

    #[test]
    fn v8_preserves_comments_and_adds_template_storage() {
        let mut conn = Connection::open_in_memory().expect("open");
        run_migrations(&mut conn, &MIGRATIONS[..7]).expect("v7");
        conn.execute_batch(
            "INSERT INTO issue_comments (id, issue_id, body, created_at, updated_at)
             VALUES ('cmt-1', 'iss-1', 'Kept', '2026-11-01', '2026-11-01');",
        )
        .unwrap();
        migrate_and_ensure_fts(&mut conn).expect("v8");
        migrate_and_ensure_fts(&mut conn).expect("reopen v8");
        let comment: (String, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT body, resolved_at, resolving_user_name FROM issue_comments",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(comment, ("Kept".into(), None, None));
        conn.execute(
            "INSERT INTO templates (id, name, template_data_json) VALUES ('tpl-1', 'Bug', '{}')",
            [],
        )
        .unwrap();
        let sort_order: f64 = conn
            .query_row("SELECT sort_order FROM templates", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sort_order, 0.0);
    }

    #[test]
    fn v1_cache_upgrades_to_latest_keeping_issues_and_comments_and_forcing_a_full_resync() {
        let mut conn = Connection::open_in_memory().expect("open");
        run_migrations(&mut conn, &[(1, migrate_v1)]).expect("v1");
        conn.execute_batch(
            r#"
            INSERT INTO issues (id, identifier, identifier_lower, title, state_id, state_name,
                state_type, team_id, team_key, created_at, updated_at)
            VALUES ('iss-1', 'ENG-1', 'eng-1', 'Kept', 'st-1', 'Todo', 'unstarted', 'team-1',
                'ENG', '2026-11-01T00:00:00Z', '2026-11-02T00:00:00Z');
            INSERT INTO sync_cursors (key, value, updated_at)
            VALUES ('issues_updated_at', '2026-11-02T00:00:00Z', '2026-11-02T00:00:00Z');
            INSERT INTO issue_comments (id, issue_id, body, created_at, updated_at)
            VALUES ('cmt-1', 'iss-1', 'Kept too', '2026-11-02T00:00:00Z', '2026-11-02T00:00:00Z');
            "#,
        )
        .expect("seed v1 rows");

        migrate_and_ensure_fts(&mut conn).expect("latest schema");

        let (title, due_date, sort_order): (String, Option<String>, f64) = conn
            .query_row(
                "SELECT title, due_date, sort_order FROM issues WHERE id = 'iss-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("issue survives");
        assert_eq!(title, "Kept");
        assert_eq!(due_date, None);
        assert!(sort_order.abs() < f64::EPSILON);
        let (body, parent_id): (String, Option<String>) = conn
            .query_row(
                "SELECT body, parent_id FROM issue_comments WHERE id = 'cmt-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("comment survives");
        assert_eq!((body.as_str(), parent_id), ("Kept too", None));
        let cursors: i64 = conn
            .query_row("SELECT COUNT(*) FROM sync_cursors", [], |r| r.get(0))
            .expect("count");
        assert_eq!(cursors, 0);
    }
}
