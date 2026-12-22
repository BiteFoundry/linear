use anyhow::Result;
use rusqlite::Transaction;

/// Renumbers `issues_fts` so each row's `rowid` is its issue's `rowid`, letting a refresh
/// replace the row by `rowid` instead of scanning for `issue_id`.
pub(super) fn migrate_v13(tx: &Transaction<'_>) -> Result<()> {
    // A new cache creates `issues_fts` after the migrations run, so there is nothing to renumber.
    let has_fts: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'issues_fts')",
        [],
        |row| row.get(0),
    )?;
    if has_fts {
        tx.execute_batch(
            "DELETE FROM issues_fts;
             INSERT INTO issues_fts
                 (rowid, issue_id, identifier, title, description, comments_text, labels_text)
             SELECT i.rowid, i.id, i.identifier, i.title, COALESCE(i.description, ''),
                 (SELECT COALESCE(group_concat(body, ' '), '') FROM issue_comments
                  WHERE issue_id = i.id),
                 (SELECT COALESCE(group_concat(value, ' '), '') FROM json_each(i.label_names_json))
             FROM issues i;",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{demo::seed_demo_storage, storage::Storage};

    #[test]
    fn v12_cache_opens_as_v13_with_identical_search_results() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linear.db");
        // Identifier, title, comment-only, and short-token (`LIKE`) queries.
        let queries = ["eng-2", "trigram", "watermark", "PK", "on"];
        let search =
            |storage: &Storage| queries.map(|q| storage.search_issues(q, None, 20).unwrap());

        let storage = Storage::open(&path).unwrap();
        seed_demo_storage(&storage).unwrap();
        let expected = search(&storage);
        assert!(expected.iter().all(|hits| !hits.is_empty()));
        assert!(expected[2][0].snippet.contains("watermark"));

        // Back to the v12 layout: the same index rows under rowids of their own.
        storage
            .pool
            .write_conn()
            .execute_batch(
                "CREATE TEMP TABLE v12_fts AS SELECT issue_id, identifier, title, description,
                     comments_text, labels_text FROM issues_fts;
                 DELETE FROM issues_fts;
                 INSERT INTO issues_fts
                     (rowid, issue_id, identifier, title, description, comments_text, labels_text)
                 SELECT rowid + 1000, * FROM v12_fts;
                 DROP TABLE v12_fts;
                 ALTER TABLE issues DROP COLUMN truncated_collections;
                 PRAGMA user_version = 12;",
            )
            .unwrap();
        drop(storage);

        let storage = Storage::open(&path).unwrap();
        let conn = storage.pool.read_conn().unwrap();
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        let counts: (i64, i64, i64) = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM issues), (SELECT COUNT(*) FROM issues_fts),
                     (SELECT COUNT(*) FROM issues i
                      JOIN issues_fts f ON f.rowid = i.rowid AND f.issue_id = i.id)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        drop(conn);
        assert_eq!(version, 15);
        assert_eq!((counts.1, counts.2), (counts.0, counts.0));
        assert_eq!(search(&storage), expected);
    }
}
