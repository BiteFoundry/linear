use anyhow::Result;
use rusqlite::Transaction;

/// Indexes the child rows looked up by something other than `issue_id`: reactions by comment,
/// replies by parent comment, and relations by id. A relation has a row for each of its two
/// issues under the `(issue_id, id)` key, so the `id` index is not unique.
pub(super) fn migrate_v14(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_issue_reactions_comment_id ON issue_reactions (comment_id);
         CREATE INDEX IF NOT EXISTS idx_issue_comments_parent_id ON issue_comments (parent_id);
         CREATE INDEX IF NOT EXISTS idx_issue_relations_id ON issue_relations (id);",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::storage::Storage;

    #[test]
    fn v14_indexes_child_lookups_and_keeps_relation_ids_shared() {
        let storage = Storage::open_in_memory().unwrap();
        let conn = storage.pool.write_conn();
        let mut stmt = conn
            .prepare(
                "SELECT sql FROM sqlite_master WHERE name IN ('idx_issue_reactions_comment_id',
                     'idx_issue_comments_parent_id', 'idx_issue_relations_id')",
            )
            .unwrap();
        let indexes = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(indexes.len(), 3);
        assert!(
            indexes.iter().all(|sql| !sql.contains("UNIQUE")),
            "{indexes:?}"
        );
        // Both sides of one relation keep its id.
        conn.execute_batch(
            "INSERT INTO issue_relations VALUES
                 ('rel-1', 'iss-a', 'blocks', 'iss-b', 'ENG-2', 'B'),
                 ('rel-1', 'iss-b', 'blocked_by', 'iss-a', 'ENG-1', 'A');",
        )
        .unwrap();
    }
}
