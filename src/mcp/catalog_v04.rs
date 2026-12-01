//! Curated MCP tools for v0.4.0.

use bitefoundry_mcp::McpToolDef;
use serde_json::json;

use super::catalog_extra::{object, read, write};
use crate::service::batch::BATCH_LIMIT;

pub(super) fn read_tools() -> Vec<McpToolDef> {
    let archived = json!({ "type": "boolean", "default": false });
    let limit = json!({ "type": "integer", "minimum": 0, "default": 20 });
    vec![
        read(
            "find_issues_by_url",
            "Find Issues By URL",
            "Find Linear issues with an attachment matching a pull request, merge request, or external URL.",
            object(&["url"], json!({
                "url": { "type": "string" }, "include_archived": archived
            })),
        ),
        read(
            "semantic_search",
            "Search Linear Semantically",
            "Search Linear issues, projects, initiatives, and documents in relevance order.",
            object(&["query"], json!({
                "query": { "type": "string" },
                "types": { "type": "array", "items": { "enum": ["issue", "project", "initiative", "document"] } },
                "limit": limit, "include_archived": archived
            })),
        ),
        read(
            "suggest_issue_filter",
            "Suggest Issue Filter",
            "Generate a Linear IssueFilter from a natural-language prompt. Set execute to true or provide a limit to return matching issues. Set execute to false to return the filter only.",
            object(&["prompt"], json!({
                "prompt": { "type": "string" },
                "team": { "type": "string", "description": "Team key, name, or ID." },
                "project": { "type": "string", "description": "Project name or ID." },
                "execute": { "type": "boolean" },
                "limit": { "type": "integer", "minimum": 0, "description": "Maximum matching issues when executed. Defaults to 25." }
            })),
        ),
        read(
            "list_agent_sessions",
            "List Agent Sessions",
            "List Linear Agent Sessions.",
            object(&[], json!({ "limit": limit, "include_archived": archived })),
        ),
        read(
            "get_agent_session",
            "Get Agent Session",
            "Get an Agent Session and its nested activities.",
            object(&["id_or_slug"], json!({
                "id_or_slug": { "type": "string" }, "activities_limit": limit
            })),
        ),
        read(
            "list_release_pipelines",
            "List Release Pipelines",
            "List Linear release pipelines.",
            object(&[], json!({ "include_archived": archived })),
        ),
        read(
            "list_releases",
            "List Releases",
            "List Linear releases, optionally filtered by pipeline ID.",
            object(&[], json!({ "pipeline": { "type": "string" }, "include_archived": archived })),
        ),
        read(
            "get_release",
            "Get Release",
            "Get a Linear release and its linked issues.",
            object(&["id_or_slug"], json!({ "id_or_slug": { "type": "string" } })),
        ),
        read(
            "list_release_notes",
            "List Release Notes",
            "List Linear release notes, optionally filtered by pipeline or release ID.",
            object(&[], json!({
                "pipeline": { "type": "string" }, "release": { "type": "string" },
                "include_archived": archived
            })),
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
                "items": {
                    "type": "object",
                    "required": ["teamId"],
                    "properties": {
                        "teamId": { "type": "string" },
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
