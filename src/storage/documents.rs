//! Document cache and offline document search.

use anyhow::{Context, Result};
use bitefoundry_sqlite::{build_contextual_snippet, escape_like};
use rusqlite::{params, params_from_iter, types::Value as SqlValue, OptionalExtension, Row};

use super::Storage;
use crate::models::{DocumentSearchHit, LinearDocument};

const DOCUMENT_COLS: &str = "id, title, icon, slug_id, url, project_id, project_name, \
     initiative_id, initiative_name, creator_name, created_at, updated_at, archived, issue_id";
const SNIPPET_MAX_CHARS: usize = 140;

/// Maps [`DOCUMENT_COLS`] followed by one more column: the content, or `NULL` to leave it out.
fn map_document_row(row: &Row<'_>) -> rusqlite::Result<LinearDocument> {
    Ok(LinearDocument {
        id: row.get(0)?,
        title: row.get(1)?,
        icon: row.get(2)?,
        slug_id: row.get(3)?,
        url: row.get(4)?,
        project_id: row.get(5)?,
        project_name: row.get(6)?,
        initiative_id: row.get(7)?,
        initiative_name: row.get(8)?,
        creator_name: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        archived: row.get(12)?,
        issue_id: row.get(13)?,
        content: row.get(14)?,
    })
}

impl Storage {
    pub fn upsert_documents(&self, documents: &[LinearDocument]) -> Result<()> {
        let mut conn = self.pool.write_conn();
        let tx = conn
            .transaction()
            .context("Failed to start document upsert transaction")?;
        {
            let mut stmt = tx.prepare_cached(&format!(
                "INSERT OR REPLACE INTO documents ({DOCUMENT_COLS}, content)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)"
            ))?;
            for d in documents {
                stmt.execute(params![
                    d.id,
                    d.title,
                    d.icon,
                    d.slug_id,
                    d.url,
                    d.project_id,
                    d.project_name,
                    d.initiative_id,
                    d.initiative_name,
                    d.creator_name,
                    d.created_at,
                    d.updated_at,
                    d.archived,
                    d.issue_id,
                    d.content.as_deref().unwrap_or_default(),
                ])?;
            }
        }
        tx.commit()
            .context("Failed to commit document upsert transaction")?;
        Ok(())
    }

    pub fn delete_document(&self, id: &str) -> Result<()> {
        self.pool
            .write_conn()
            .execute("DELETE FROM documents WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn archived_documents(&self) -> Result<Vec<LinearDocument>> {
        let conn = self.pool.read_conn()?;
        let sql = format!(
            "SELECT {DOCUMENT_COLS}, content FROM documents WHERE archived = 1 ORDER BY title"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([], map_document_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Lists cached documents without their content, most recently updated first, optionally
    /// only those of one project and/or one issue.
    pub fn list_documents(
        &self,
        project_id: Option<&str>,
        issue_id: Option<&str>,
    ) -> Result<Vec<LinearDocument>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {DOCUMENT_COLS}, NULL FROM documents
             WHERE archived = 0 AND (?1 IS NULL OR project_id = ?1)
                 AND (?2 IS NULL OR issue_id = ?2)
             ORDER BY updated_at DESC, title ASC"
        ))?;
        let rows = stmt
            .query_map([project_id, issue_id], map_document_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Counts the cached documents that are not archived.
    pub fn count_documents(&self) -> Result<usize> {
        let conn = self.pool.read_conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM documents WHERE archived = 0",
            [],
            |r| r.get(0),
        )?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Lists cached documents with their content, most recently updated first.
    pub(crate) fn list_documents_with_content(&self) -> Result<Vec<LinearDocument>> {
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {DOCUMENT_COLS}, content FROM documents WHERE archived = 0
             ORDER BY updated_at DESC, title ASC"
        ))?;
        let rows = stmt.query_map([], map_document_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Returns a cached document with its content, by ID or slug ID.
    pub fn get_document(&self, id_or_slug: &str) -> Result<Option<LinearDocument>> {
        let conn = self.pool.read_conn()?;
        let sql =
            format!("SELECT {DOCUMENT_COLS}, content FROM documents WHERE archived = 0 AND (id = ?1 OR slug_id = ?1)");
        Ok(conn
            .query_row(&sql, [id_or_slug.trim()], map_document_row)
            .optional()?)
    }

    /// Finds documents whose title or content contains every word of `raw_query`
    /// (case-insensitive for ASCII). Title matches come first, then the most recently updated.
    pub fn search_documents(
        &self,
        raw_query: &str,
        limit: usize,
    ) -> Result<Vec<DocumentSearchHit>> {
        let query = raw_query.trim();
        Ok(self
            .find_documents(query, limit, false)?
            .into_iter()
            .map(|mut document| {
                let content = document.content.take().unwrap_or_default();
                DocumentSearchHit {
                    snippet: build_contextual_snippet(&content, query, SNIPPET_MAX_CHARS),
                    document,
                }
            })
            .collect())
    }

    pub(crate) fn find_documents(
        &self,
        raw_query: &str,
        limit: usize,
        include_archived: bool,
    ) -> Result<Vec<LinearDocument>> {
        let query = raw_query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let mut clauses = Vec::new();
        let mut vals = vec![SqlValue::from(include_archived)];
        for token in query.split_whitespace() {
            clauses.push(r"(title LIKE ? ESCAPE '\' OR content LIKE ? ESCAPE '\')");
            let pattern = format!("%{}%", escape_like(token));
            vals.push(SqlValue::Text(pattern.clone()));
            vals.push(SqlValue::Text(pattern));
        }
        vals.push(SqlValue::Text(format!("%{}%", escape_like(query))));
        vals.push(SqlValue::Integer(limit.clamp(1, 200) as i64));
        let sql = format!(
            r"SELECT {DOCUMENT_COLS}, content FROM documents
              WHERE (archived = 0 OR ?) AND {}
              ORDER BY (title LIKE ? ESCAPE '\') DESC, updated_at DESC, title ASC
              LIMIT ?",
            clauses.join(" AND ")
        );
        let conn = self.pool.read_conn()?;
        let mut stmt = conn.prepare(&sql)?;
        let documents = stmt
            .query_map(params_from_iter(vals), map_document_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(documents)
    }
}
