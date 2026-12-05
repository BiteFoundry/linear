//! Offline SQLite FTS5 search with CJK/short-token `LIKE` fallback, case-insensitive
//! identifier resolution, and UTF-8 safe contextual snippets.

use std::collections::HashSet;

use anyhow::Result;
use bitefoundry_sqlite::{
    build_contextual_snippet, build_fts5_query, contains_cjk, escape_like,
    should_use_like_fallback, FtsTokenizer,
};
use rusqlite::{params_from_iter, types::Value as SqlValue, Connection, Row};

use super::{
    issues::{map_issue_row, ISSUE_SELECT_COLS},
    Storage,
};
use crate::models::{IssueSearchHit, LinearIssue};

const SNIPPET_MAX_CHARS: usize = 140;

impl Storage {
    /// Searches cached issues offline using:
    /// 1. Direct case-insensitive identifier match (e.g. `eng-12` -> `ENG-12`),
    /// 2. FTS5 (`trigram` / `unicode61`) full-text search across identifier, title, description,
    ///    comments, and labels,
    /// 3. Automatic `LIKE` fallback for short tokens (< 3 chars under trigram) and, under
    ///    `unicode61`, CJK/Korean compound queries.
    pub fn search_issues(
        &self,
        raw_query: &str,
        team_key: Option<&str>,
        limit: usize,
    ) -> Result<Vec<IssueSearchHit>> {
        self.search_cached_issues(raw_query, team_key, limit, false)
    }

    pub(crate) fn search_cached_issues(
        &self,
        raw_query: &str,
        team_key: Option<&str>,
        limit: usize,
        include_archived: bool,
    ) -> Result<Vec<IssueSearchHit>> {
        let query = raw_query.trim();
        let cap = limit.clamp(1, 200);
        if query.is_empty() {
            return Ok(Vec::new());
        }

        let conn = self.pool.read_conn()?;
        let mut hits: Vec<IssueSearchHit> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        // 1. Exact identifier match (case-insensitive) always ranks first.
        if let Some((exact, comments)) =
            find_exact_identifier(&conn, query, team_key, include_archived)?
        {
            let snippet = build_issue_snippet(&exact, &comments, query);
            seen.insert(exact.id.clone());
            hits.push(IssueSearchHit {
                issue: exact,
                snippet,
                score: 100.0,
            });
            if hits.len() >= cap {
                return Ok(hits);
            }
        }

        // 2. FTS5 search unless tokenizer requires LIKE fallback.
        let use_like = should_use_like_fallback(query, self.fts_tokenizer);
        if !use_like {
            if let Some(fts_expr) = build_fts5_query(query) {
                let fts_hits =
                    search_via_fts5(&conn, &fts_expr, query, team_key, cap, include_archived)?;
                for hit in fts_hits {
                    if seen.insert(hit.issue.id.clone()) {
                        hits.push(hit);
                        if hits.len() >= cap {
                            return Ok(hits);
                        }
                    }
                }
            }
        }

        // 3. LIKE fallback for short queries, when FTS5 had 0 matches, or for CJK compound
        //    queries that `unicode61` cannot split into words.
        let cjk_unsplit = contains_cjk(query) && self.fts_tokenizer == FtsTokenizer::Unicode61;
        if use_like || hits.is_empty() || cjk_unsplit {
            let like_hits = search_via_like(&conn, query, team_key, cap, include_archived)?;
            for hit in like_hits {
                if seen.insert(hit.issue.id.clone()) {
                    hits.push(hit);
                    if hits.len() >= cap {
                        break;
                    }
                }
            }
        }

        Ok(hits)
    }
}

fn find_exact_identifier(
    conn: &Connection,
    query: &str,
    team_key: Option<&str>,
    include_archived: bool,
) -> Result<Option<(LinearIssue, String)>> {
    let mut sql = format!(
        "SELECT {cols}, COALESCE(f.comments_text, '') AS comments_text
         FROM issues i LEFT JOIN issues_fts f ON f.rowid = i.rowid
         WHERE i.identifier_lower = ?1 AND (i.archived = 0 OR ?2)",
        cols = prefixed_issue_cols("i")
    );
    let mut vals = vec![
        SqlValue::Text(query.to_ascii_lowercase()),
        SqlValue::from(include_archived),
    ];
    if let Some(team) = team_key.map(str::trim).filter(|s| !s.is_empty()) {
        sql.push_str(" AND lower(i.team_key) = lower(?3)");
        vals.push(SqlValue::Text(team.to_string()));
    }
    sql.push_str(" LIMIT 1");
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query_map(params_from_iter(vals), map_issue_with_comments)?;
    match rows.next() {
        Some(Ok(issue)) => Ok(Some(issue)),
        Some(Err(err)) => Err(err.into()),
        None => Ok(None),
    }
}

fn search_via_fts5(
    conn: &Connection,
    fts_expr: &str,
    raw_query: &str,
    team_key: Option<&str>,
    limit: usize,
    include_archived: bool,
) -> Result<Vec<IssueSearchHit>> {
    let mut sql = format!(
        "SELECT {cols}, bm25(issues_fts) AS rank, issues_fts.comments_text AS comments_text
         FROM issues_fts
         JOIN issues i ON i.id = issues_fts.issue_id
         WHERE issues_fts MATCH ? AND (i.archived = 0 OR ?)",
        cols = prefixed_issue_cols("i")
    );
    let mut vals = vec![
        SqlValue::Text(fts_expr.to_string()),
        SqlValue::from(include_archived),
    ];
    if let Some(team) = team_key.map(str::trim).filter(|s| !s.is_empty()) {
        sql.push_str(" AND lower(i.team_key) = lower(?)");
        vals.push(SqlValue::Text(team.to_string()));
    }
    sql.push_str(" ORDER BY rank ASC, i.updated_at DESC LIMIT ?");
    vals.push(SqlValue::Integer(limit as i64));

    let mut stmt = conn.prepare(&sql)?;
    let mut hits = Vec::new();
    let rows = stmt.query_map(params_from_iter(vals), |row| {
        let issue = map_issue_row(row)?;
        let rank: f64 = row.get(25).unwrap_or(0.0);
        Ok((issue, rank, row.get::<_, String>("comments_text")?))
    })?;
    for row in rows {
        let (issue, rank, comments) = row?;
        let snippet = build_issue_snippet(&issue, &comments, raw_query);
        hits.push(IssueSearchHit {
            issue,
            snippet,
            score: -rank,
        });
    }
    Ok(hits)
}

fn search_via_like(
    conn: &Connection,
    raw_query: &str,
    team_key: Option<&str>,
    limit: usize,
    include_archived: bool,
) -> Result<Vec<IssueSearchHit>> {
    let tokens: Vec<&str> = raw_query.split_whitespace().collect();
    if tokens.is_empty() {
        return Ok(Vec::new());
    }

    let mut clauses = vec!["(i.archived = 0 OR ?)".to_string()];
    let mut vals = vec![SqlValue::from(include_archived)];

    if let Some(team) = team_key.map(str::trim).filter(|s| !s.is_empty()) {
        clauses.push("lower(i.team_key) = lower(?)".to_string());
        vals.push(SqlValue::Text(team.to_string()));
    }

    for tok in tokens {
        let escaped = escape_like(tok);
        let pattern = format!("%{escaped}%");
        clauses.push(
            r"(
                i.identifier_lower LIKE lower(?) ESCAPE '\'
                OR lower(i.title) LIKE lower(?) ESCAPE '\'
                OR lower(COALESCE(i.description, '')) LIKE lower(?) ESCAPE '\'
                OR lower(i.label_names_json) LIKE lower(?) ESCAPE '\'
                OR EXISTS (
                    SELECT 1 FROM issue_comments c
                    WHERE c.issue_id = i.id AND lower(c.body) LIKE lower(?) ESCAPE '\'
                )
            )"
            .to_string(),
        );
        for _ in 0..5 {
            vals.push(SqlValue::Text(pattern.clone()));
        }
    }

    vals.push(SqlValue::Integer(limit as i64));
    let sql = format!(
        "SELECT {cols}, COALESCE(f.comments_text, '') AS comments_text
         FROM issues i LEFT JOIN issues_fts f ON f.rowid = i.rowid
         WHERE {where_clause}
         ORDER BY i.updated_at DESC, i.identifier ASC
         LIMIT ?",
        cols = prefixed_issue_cols("i"),
        where_clause = clauses.join(" AND ")
    );

    let mut stmt = conn.prepare(&sql)?;
    let issues = stmt
        .query_map(params_from_iter(vals), map_issue_with_comments)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(issues
        .into_iter()
        .map(|(issue, comments)| {
            let snippet = build_issue_snippet(&issue, &comments, raw_query);
            IssueSearchHit {
                issue,
                snippet,
                score: 1.0,
            }
        })
        .collect())
}

/// Maps the issue columns of `i` followed by its indexed `comments_text`.
fn map_issue_with_comments(row: &Row<'_>) -> rusqlite::Result<(LinearIssue, String)> {
    Ok((map_issue_row(row)?, row.get("comments_text")?))
}

/// Snippet over the title, description, labels, and `comments` (the issue's `comments_text`).
fn build_issue_snippet(issue: &LinearIssue, comments: &str, query: &str) -> String {
    let mut parts: Vec<String> = vec![issue.title.clone()];
    if let Some(ref desc) = issue.description {
        if !desc.trim().is_empty() {
            parts.push(desc.clone());
        }
    }
    if !issue.label_names.is_empty() {
        parts.push(issue.label_names.join(" "));
    }
    if !comments.trim().is_empty() {
        parts.push(comments.to_string());
    }
    let haystack = parts.join(" — ");
    build_contextual_snippet(&haystack, query, SNIPPET_MAX_CHARS)
}

pub(super) fn prefixed_issue_cols(alias: &str) -> String {
    ISSUE_SELECT_COLS
        .split(',')
        .map(|c| format!("{alias}.{}", c.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}
