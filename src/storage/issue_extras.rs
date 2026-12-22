//! Cache for what an opened issue carries beyond its fields: relations, attachments,
//! reactions, and comment threads.

use std::collections::HashMap;

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};

use super::{
    group_rows,
    issues::{
        get_issue_by_id_conn, map_comment_row, refresh_issue_fts, upsert_comments_conn,
        COMMENT_SELECT_COLS,
    },
    Storage,
};
use crate::models::{
    IssueAttachment, IssueDetail, IssueReaction, IssueRelation, IssueRelationKind, LinearComment,
};

pub(super) type IssueExtras = (Vec<IssueRelation>, Vec<IssueAttachment>, Vec<IssueReaction>);

type ByIssue<T> = HashMap<String, Vec<T>>;
type ExtrasByIssue = (
    ByIssue<IssueRelation>,
    ByIssue<IssueAttachment>,
    ByIssue<IssueReaction>,
    ByIssue<String>,
);

impl Storage {
    /// Replace complete collections and merge partial pages with unseen cached rows.
    pub fn store_issue_detail(&self, detail: &IssueDetail) -> Result<()> {
        self.upsert_issue_with_subscribers(&detail.issue)?;
        self.upsert_issues_batch(&detail.sub_issues)?;
        let issue_id = detail.issue.id.as_str();

        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start issue detail transaction")?;
        let complete = |name: &str| !detail.truncated_collections.iter().any(|c| c == name);
        let truncated = serde_json::to_string(&detail.truncated_collections)?;
        tx.execute(
            "UPDATE issues SET truncated_collections = ?2 WHERE id = ?1",
            [issue_id, &truncated],
        )?;
        if complete("children") {
            let ids: Vec<_> = detail.sub_issues.iter().map(|i| &i.id).collect();
            tx.execute(
                "UPDATE issues SET parent_id = NULL, parent_identifier = NULL, sub_issue_sort_order = NULL
                 WHERE parent_id = ?1 AND archived = 0 AND id NOT IN (SELECT value FROM json_each(?2))",
                params![issue_id, serde_json::to_string(&ids)?],
            )?;
        }
        for name in ["comments", "relations", "attachments"] {
            if complete(name) {
                let sql = format!("DELETE FROM issue_{name} WHERE issue_id = ?1");
                tx.execute(&sql, [issue_id])?;
            }
        }
        tx.execute(
            "DELETE FROM issue_reactions WHERE issue_id = ?1 AND (comment_id IS NULL OR ?2)",
            params![issue_id, complete("comments")],
        )?;
        upsert_comments_conn(&tx, issue_id, &detail.comments)?;
        for relation in &detail.relations {
            insert_relation(&tx, relation)?;
        }
        for attachment in &detail.attachments {
            insert_attachment(&tx, attachment)?;
        }
        for reaction in &detail.reactions {
            insert_reaction(&tx, reaction)?;
        }
        tx.commit()
            .context("Failed to commit issue detail transaction")?;
        Ok(())
    }

    pub fn insert_issue_relation(&self, relation: &IssueRelation) -> Result<()> {
        insert_relation(&self.pool.write_conn(), relation)
    }

    /// Removes a relation from both issues it connects; `false` when it was not cached.
    pub fn delete_issue_relation(&self, id: &str) -> Result<bool> {
        self.delete_by_id("issue_relations", id)
    }

    pub fn insert_issue_attachment(&self, attachment: &IssueAttachment) -> Result<()> {
        insert_attachment(&self.pool.write_conn(), attachment)
    }

    pub(crate) fn find_attachments(&self, column: &str, key: &str) -> Result<Vec<IssueAttachment>> {
        let conn = self.pool.read_conn()?;
        list_attachments(&conn, column, key)
    }

    pub fn delete_issue_attachment(&self, id: &str) -> Result<bool> {
        self.delete_by_id("issue_attachments", id)
    }

    pub fn insert_issue_reaction(&self, reaction: &IssueReaction) -> Result<()> {
        insert_reaction(&self.pool.write_conn(), reaction)
    }

    pub fn delete_issue_reaction(&self, id: &str) -> Result<bool> {
        self.delete_by_id("issue_reactions", id)
    }

    pub fn get_comment(&self, id: &str) -> Result<Option<LinearComment>> {
        let conn = self.pool.read_conn()?;
        let sql = format!("SELECT {COMMENT_SELECT_COLS} FROM issue_comments WHERE id = ?1");
        Ok(conn
            .query_row(&sql, [id.trim()], map_comment_row)
            .optional()?)
    }

    /// Every cached comment, relation, attachment, and reaction, grouped by issue id: one
    /// query per table, each in the order the per-issue reads use.
    pub(crate) fn all_comments_and_extras(
        &self,
    ) -> Result<(ByIssue<LinearComment>, ExtrasByIssue)> {
        let conn = self.pool.read_conn()?;
        let comments = group_rows(
            &conn,
            &format!("SELECT {COMMENT_SELECT_COLS} FROM issue_comments ORDER BY created_at ASC"),
            map_comment_row,
            |c| c.issue_id.as_str(),
        )?;
        let relations = group_rows(
            &conn,
            "SELECT id, issue_id, kind, other_issue_id, other_identifier, other_title
             FROM issue_relations ORDER BY kind, other_identifier",
            map_relation_row,
            |r| r.issue_id.as_str(),
        )?;
        let attachments = group_rows(
            &conn,
            "SELECT id, issue_id, title, subtitle, url, source_type, created_at, metadata_json
             FROM issue_attachments ORDER BY created_at, id",
            map_attachment_row,
            |a| a.issue_id.as_str(),
        )?;
        let reactions = group_rows(
            &conn,
            "SELECT id, issue_id, comment_id, emoji, user_id, user_name
             FROM issue_reactions ORDER BY rowid",
            map_reaction_row,
            |r| r.issue_id.as_str(),
        )?;
        let mut truncated = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT id, truncated_collections FROM issues WHERE truncated_collections <> '[]'",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let names: String = row.get(1)?;
            truncated.insert(row.get(0)?, serde_json::from_str(&names)?);
        }
        Ok((comments, (relations, attachments, reactions, truncated)))
    }

    pub(crate) fn upsert_comment_with_reactions(
        &self,
        comment: &LinearComment,
        reactions: &[IssueReaction],
    ) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        upsert_comments_conn(&tx, &comment.issue_id, std::slice::from_ref(comment))?;
        tx.execute(
            "DELETE FROM issue_reactions WHERE comment_id = ?1",
            [&comment.id],
        )?;
        for reaction in reactions {
            insert_reaction(&tx, reaction)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes a comment with its replies and their reactions; `false` when it was not cached.
    pub fn delete_comment(&self, id: &str) -> Result<bool> {
        let id = id.trim();
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .context("Failed to start comment delete transaction")?;
        let issue_id: Option<String> = tx
            .query_row(
                "SELECT issue_id FROM issue_comments WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(issue_id) = issue_id else {
            return Ok(false);
        };
        tx.execute(
            "DELETE FROM issue_reactions WHERE comment_id = ?1
                OR comment_id IN (SELECT id FROM issue_comments WHERE parent_id = ?1)",
            [id],
        )?;
        tx.execute(
            "DELETE FROM issue_comments WHERE id = ?1 OR parent_id = ?1",
            [id],
        )?;
        if let Some(issue) = get_issue_by_id_conn(&tx, &issue_id)? {
            refresh_issue_fts(&tx, &issue)?;
        }
        tx.commit()
            .context("Failed to commit comment delete transaction")?;
        Ok(true)
    }

    fn delete_by_id(&self, table: &str, id: &str) -> Result<bool> {
        let conn = self.pool.write_conn();
        let changed = conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id.trim()])?;
        Ok(changed > 0)
    }
}

fn insert_relation(conn: &Connection, r: &IssueRelation) -> Result<()> {
    conn.execute(
        "INSERT INTO issue_relations
            (id, issue_id, kind, other_issue_id, other_identifier, other_title)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(issue_id, id) DO UPDATE SET kind = excluded.kind, other_issue_id = excluded.other_issue_id,
            other_identifier = excluded.other_identifier, other_title = excluded.other_title",
        params![
            r.id,
            r.issue_id,
            r.kind.as_str(),
            r.other_issue_id,
            r.other_identifier,
            r.other_title,
        ],
    )?;
    Ok(())
}

fn list_attachments(conn: &Connection, column: &str, value: &str) -> Result<Vec<IssueAttachment>> {
    let sql = format!(
        "SELECT id, issue_id, title, subtitle, url, source_type, created_at, metadata_json
         FROM issue_attachments WHERE {column} = ?1 ORDER BY created_at, id"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let attachments = stmt.query_map([value], map_attachment_row)?;
    Ok(attachments.collect::<rusqlite::Result<_>>()?)
}

fn map_attachment_row(row: &Row<'_>) -> rusqlite::Result<IssueAttachment> {
    Ok(IssueAttachment {
        id: row.get(0)?,
        issue_id: row.get(1)?,
        title: row.get(2)?,
        subtitle: row.get(3)?,
        url: row.get(4)?,
        source_type: row.get(5)?,
        created_at: row.get(6)?,
        metadata_json: row.get(7)?,
    })
}

fn insert_attachment(conn: &Connection, a: &IssueAttachment) -> Result<()> {
    conn.execute(
        "INSERT INTO issue_attachments
            (id, issue_id, title, subtitle, url, source_type, created_at, metadata_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET issue_id = excluded.issue_id, title = excluded.title,
            subtitle = excluded.subtitle, url = excluded.url, source_type = excluded.source_type,
            created_at = excluded.created_at, metadata_json = excluded.metadata_json",
        params![
            a.id,
            a.issue_id,
            a.title,
            a.subtitle,
            a.url,
            a.source_type,
            a.created_at,
            a.metadata_json,
        ],
    )?;
    Ok(())
}

fn insert_reaction(conn: &Connection, r: &IssueReaction) -> Result<()> {
    conn.execute(
        "INSERT INTO issue_reactions
            (id, issue_id, comment_id, emoji, user_id, user_name)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET issue_id = excluded.issue_id, comment_id = excluded.comment_id,
            emoji = excluded.emoji, user_id = excluded.user_id, user_name = excluded.user_name",
        params![
            r.id,
            r.issue_id,
            r.comment_id,
            r.emoji,
            r.user_id,
            r.user_name,
        ],
    )?;
    Ok(())
}

/// Loads an issue's cached relations, attachments, and reactions.
pub(super) fn list_extras_conn(conn: &Connection, issue_id: &str) -> Result<IssueExtras> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, issue_id, kind, other_issue_id, other_identifier, other_title
         FROM issue_relations WHERE issue_id = ?1 ORDER BY kind, other_identifier",
    )?;
    let relations = stmt
        .query_map([issue_id], map_relation_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let attachments = list_attachments(conn, "issue_id", issue_id)?;

    let mut stmt = conn.prepare_cached(
        "SELECT id, issue_id, comment_id, emoji, user_id, user_name
         FROM issue_reactions WHERE issue_id = ?1 ORDER BY rowid",
    )?;
    let reactions = stmt
        .query_map([issue_id], map_reaction_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok((relations, attachments, reactions))
}

fn map_relation_row(row: &Row<'_>) -> rusqlite::Result<IssueRelation> {
    let kind: String = row.get(2)?;
    Ok(IssueRelation {
        id: row.get(0)?,
        issue_id: row.get(1)?,
        kind: IssueRelationKind::parse(&kind).unwrap_or(IssueRelationKind::Related),
        other_issue_id: row.get(3)?,
        other_identifier: row.get(4)?,
        other_title: row.get(5)?,
    })
}

fn map_reaction_row(row: &Row<'_>) -> rusqlite::Result<IssueReaction> {
    Ok(IssueReaction {
        id: row.get(0)?,
        issue_id: row.get(1)?,
        comment_id: row.get(2)?,
        emoji: row.get(3)?,
        user_id: row.get(4)?,
        user_name: row.get(5)?,
    })
}
