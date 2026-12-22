//! Curated MCP tools for v0.4.0.

use bitefoundry_mcp::McpToolDef;
use serde_json::json;

use super::catalog_extra::{object, read, write};
use crate::service::batch::BATCH_LIMIT;

pub(super) fn read_tools() -> Vec<McpToolDef> {
    let archived = json!({ "type": "boolean", "default": false, "description": "Include archived items in results." });
    let limit = json!({ "type": "integer", "minimum": 0, "default": 20, "description": "Maximum number of items to return." });
    vec![
        read(
            "find_issues_by_url",
            "Find Issues By URL",
            "Match a pull request, merge request or external URL against issue attachments. \
             Returns { count, issues, attachments } and excludes archived issues by default. \
             Use search_issues for cached text or search_remote for live workspace text.",
            object(
                &["url"],
                json!({
                    "url": { "type": "string", "description": "Full URL of the attachment to match." }, "include_archived": archived
                }),
            ),
        ),
        read(
            "semantic_search",
            "Search Linear Semantically",
            "Enter natural-language text in query to rank results by semantic relevance. \
             Use types to select any of issue, project, initiative, document (default all). \
             Set limit for total hits (default 20) and include_archived to include archived \
             items (default false). Use search_issues or search_documents for cached text \
             matches, or search_remote for live text results grouped by type.",
            object(
                &["query"],
                json!({
                    "query": { "type": "string", "description": "Natural-language description of what to find." },
                    "types": { "type": "array", "description": "Resource types to search. Omit to search all types.", "items": { "enum": ["issue", "project", "initiative", "document"] } },
                    "limit": limit, "include_archived": archived
                }),
            ),
        ),
        read(
            "suggest_issue_filter",
            "Suggest Issue Filter",
            "Generate a Linear IssueFilter from a natural-language prompt, optionally scoped \
             by team or project. Supplying limit runs the filter immediately unless you set \
             execute=false to preview the suggestion. Without limit, the tool previews the \
             filter unless you set execute=true to fetch up to 25 issues.",
            object(
                &["prompt"],
                json!({
                    "prompt": { "type": "string", "description": "Describe which issues the filter should match." },
                    "team": { "type": "string", "description": "Team key, name, or ID." },
                    "project": { "type": "string", "description": "Project name or ID." },
                    "execute": { "type": "boolean", "description": "Fetch matching issues (true) or preview the filter (false). Defaults to true when limit is supplied." },
                    "limit": { "type": "integer", "minimum": 0, "description": "Maximum matching issues when executed. Defaults to 25." }
                }),
            ),
        ),
        read(
            "list_agent_sessions",
            "List Agent Sessions",
            "List agent sessions with optional include_archived (default false). Returns \
             { count, sessions } for the first page only, truncated at limit (default 20). \
             Use get_agent_session for one session and its nested activities.",
            object(&[], json!({ "limit": limit, "include_archived": archived })),
        ),
        read(
            "get_agent_session",
            "Get Agent Session",
            "Get one agent session by id_or_slug (UUID or slug). Set activities_limit to cap \
             the number of nested activities returned (default 20). Use list_agent_sessions \
             to find session IDs.",
            object(
                &["id_or_slug"],
                json!({
                    "id_or_slug": { "type": "string", "description": "Agent session UUID or slug." }, "activities_limit": limit
                }),
            ),
        ),
        read(
            "list_release_pipelines",
            "List Release Pipelines",
            "List release pipelines and their IDs. Set include_archived to include archived \
             pipelines (default false). Returns { count, pipelines }. Use list_releases to \
             browse releases by pipeline or get_release for one release and its linked issues.",
            object(&[], json!({ "include_archived": archived })),
        ),
        read(
            "list_releases",
            "List Releases",
            "List releases across all pipelines or set pipeline to a pipeline ID from \
             list_release_pipelines. Set include_archived to include archived releases (default \
             false). Automatically collects pages of 50 into { count, releases }. Use \
             get_release for linked issues.",
            object(
                &[],
                json!({ "pipeline": { "type": "string", "description": "Restrict releases to this pipeline ID." }, "include_archived": archived }),
            ),
        ),
        read(
            "get_release",
            "Get Release",
            "Get one release by id_or_slug (UUID or slug). Returns { release } with the first \
             50 linked issues. Use list_releases to find releases across pipelines.",
            object(
                &["id_or_slug"],
                json!({ "id_or_slug": { "type": "string", "description": "Release UUID or slug." } }),
            ),
        ),
        read(
            "list_release_notes",
            "List Release Notes",
            "List release note metadata without document bodies. Filter by pipeline ID from \
             list_release_pipelines or release ID from list_releases. If supplied together, both \
             must match. Archived notes are excluded by default. Set include_archived to boolean \
             true to include them. String flags fail. Collects all pages of 50 into { count, notes } \
             with IDs, slugs, titles and timestamps.",
            object(
                &[],
                json!({
                    "pipeline": { "type": "string", "description": "Filter notes by pipeline ID." },
                    "release": { "type": "string", "description": "Filter notes by release ID." },
                    "include_archived": archived
                }),
            ),
        ),
    ]
}

pub(super) fn create_issues() -> McpToolDef {
    write(
        "create_issues",
        "Create Issues In A Batch",
        false,
        "Create 1 to 50 issues in a single Linear transaction. Each object uses GraphQL IssueCreateInput field names.",
        object(&["issues"], json!({
            "issues": {
                "type": "array", "minItems": 1, "maxItems": BATCH_LIMIT,
                "description": "IssueCreateInput objects in creation order, with parents before their children.",
                "items": {
                    "type": "object",
                    "required": ["teamId"],
                    "properties": {
                        "teamId": { "type": "string", "description": "Target team's ID from list_teams." },
                        "title": { "type": ["string", "null"], "description": "Optional when a template supplies the title." },
                        "templateId": { "type": ["string", "null"], "description": "Issue template ID." },
                        "id": { "type": ["string", "null"], "description": "Supply an ID for a parent referenced later in the batch." },
                        "parentId": { "type": ["string", "null"], "description": "Existing issue ID or the ID of an earlier input." }
                    }
                }
            }
        })),
    )
}
