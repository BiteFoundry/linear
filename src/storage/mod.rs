//! Offline SQLite WAL + FTS5 local cache backed by `bitefoundry-sqlite`.

pub mod documents;
mod favorites;
pub mod inbox;
pub mod initiatives;
pub mod issue_extras;
mod issue_stage3;
pub mod issues;
pub mod projects;
pub mod schema;
pub(crate) mod schema_v12;
pub(crate) mod schema_v13;
pub(crate) mod schema_v14;
pub mod search;
pub(crate) mod view_prefs;
pub mod views;
pub mod workspace;

use std::{collections::HashMap, path::Path};

use anyhow::Result;
use bitefoundry_sqlite::{FtsTokenizer, SqlitePool};

/// Thread-safe handle to the local Linear SQLite cache.
#[derive(Clone, Debug)]
pub struct Storage {
    pub(crate) pool: SqlitePool,
    pub(crate) fts_tokenizer: FtsTokenizer,
}

impl Storage {
    /// Opens (or creates) a file-backed WAL SQLite cache at `path` and runs schema migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        match SqlitePool::open(path).and_then(Self::init) {
            Err(err) if bitefoundry_sqlite::is_corruption_error(&err) && path.exists() => {
                let backup = bitefoundry_sqlite::quarantine_corrupt_db(path).map_err(|_| err)?;
                eprintln!("Quarantined corrupt Linear cache at {}", backup.display());
                Self::init(SqlitePool::open(path)?)
            }
            result => result,
        }
    }

    /// Opens an isolated in-memory SQLite cache (for `--demo` and unit/integration tests).
    pub fn open_in_memory() -> Result<Self> {
        let pool = SqlitePool::open_in_memory()?;
        Self::init(pool)
    }

    fn init(pool: SqlitePool) -> Result<Self> {
        let fts_tokenizer = {
            let mut conn = pool.write_conn();
            schema::migrate_and_ensure_fts(&mut conn)?
        };
        Ok(Self {
            pool,
            fts_tokenizer,
        })
    }

    /// Active FTS5 tokenizer configured for `issues_fts` (`Trigram` or `Unicode61`).
    pub const fn fts_tokenizer(&self) -> FtsTokenizer {
        self.fts_tokenizer
    }

    /// Releases unused SQLite page-cache memory back to the OS.
    pub fn shrink_memory(&self) -> Result<()> {
        self.pool.shrink_memory()
    }
}

/// Runs `sql` over a whole table and groups the mapped rows by `key`, keeping their order.
fn group_rows<T>(
    conn: &rusqlite::Connection,
    sql: &str,
    map: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    key: fn(&T) -> &str,
) -> Result<HashMap<String, Vec<T>>> {
    let mut groups: HashMap<String, Vec<T>> = HashMap::new();
    for row in conn.prepare(sql)?.query_map([], map)? {
        let row = row?;
        groups.entry(key(&row).to_owned()).or_default().push(row);
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::Storage;
    use crate::{
        demo::{demo_issues, load_demo_storage},
        models::{LinearIssue, WorkspaceMetadata},
    };

    #[test]
    fn fts_title_match_returns_positive_score() -> anyhow::Result<()> {
        let storage = Storage::open_in_memory()?;
        let issue = LinearIssue {
            title: "Investigate latency".into(),
            due_date: Some("2026-12-31".into()),
            ..demo_issues().remove(0)
        };
        storage.upsert_issues_batch(&[issue])?;
        let hits = storage.search_issues("latency", None, 1)?;
        let hit = hits.first().expect("title matches latency");
        assert!(hit.score > 0.0, "FTS score was {}", hit.score);
        Ok(())
    }

    #[test]
    fn empty_workflow_states_skip_issue_updates() -> anyhow::Result<()> {
        let storage = load_demo_storage()?;
        storage.pool.write_conn().execute_batch(
            "CREATE TEMP TABLE issue_updates (issue_id TEXT);
             CREATE TEMP TRIGGER count_issue_updates AFTER UPDATE ON issues
             BEGIN INSERT INTO issue_updates VALUES (NEW.id); END;",
        )?;
        storage.upsert_workspace_metadata(&WorkspaceMetadata::default())?;
        let updates: i64 = storage.pool.write_conn().query_row(
            "SELECT COUNT(*) FROM issue_updates",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(updates, 0);
        Ok(())
    }
}
