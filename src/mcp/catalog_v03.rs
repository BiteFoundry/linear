//! Curated MCP tools for v0.3.0.

use bitefoundry_mcp::McpToolDef;
use serde_json::json;

use super::catalog_extra::{destructive, object, read, write};

pub(super) fn read_tools() -> Vec<McpToolDef> {
    vec![
        read(
            "search_remote",
            "Search Linear Workspace",
            "Search the workspace through Linear's live GraphQL API. Results are grouped by \
             issues (including archived issues and comment matches), projects, and documents. \
             Use search_issues for cached issues or semantic_search for a single list ranked \
             by meaning.",
            object(&["query"], json!({
                "query": { "type": "string", "description": "Search text." },
                "scope": { "type": "string", "enum": ["all", "issues", "projects", "documents"], "default": "all", "description": "Search one resource type or all three." },
                "limit": { "type": "integer", "minimum": 0, "default": 25, "description": "Maximum results per kind (0 uses the default of 25)." }
            })),
        ),
        read(
            "get_branch_issue",
            "Get Issue For Git Branch",
            "Return { issue } for a Git branch. Omit branch to detect it in the server's working directory. Detection fails on detached HEAD. A branch with no linked issue also fails. Use get_issue for a known issue key.",
            object(&[], json!({
                "branch": { "type": "string", "description": "Git branch name." }
            })),
        ),
    ]
}

pub(super) fn write_tools() -> Vec<McpToolDef> {
    vec![
        write(
            "subscribe_issue",
            "Set Issue Subscription",
            true,
            "Subscribe the viewer to an issue, or unsubscribe with subscribed: false.",
            object(
                &["issue"],
                json!({
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "subscribed": { "type": "boolean", "default": true, "description": "Subscribe the viewer by default or set false to unsubscribe." }
                }),
            ),
        ),
        write(
            "add_issue_label",
            "Add Issue Label",
            true,
            "Add one existing label to an issue by key or UUID, preserving its other labels. Supply \
             a label ID or case-insensitive name from list_labels for the issue's team. Unavailable \
             labels fail. Returns { ok, issue }. Use remove_issue_label to undo the addition.",
            object(
                &["issue", "label"],
                json!({
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "label": { "type": "string", "description": "Issue label name or ID." }
                }),
            ),
        ),
        write(
            "remove_issue_label",
            "Remove Issue Label",
            true,
            "Detach one label from an issue by key or UUID, keeping its other labels and the label \
             definition. Supply an ID or case-insensitive name from list_labels. Labels unavailable \
             to the issue's team fail. Returns { ok, issue }. Use add_issue_label to reapply it.",
            object(
                &["issue", "label"],
                json!({
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "label": { "type": "string", "description": "Issue label name or ID." }
                }),
            ),
        ),
        write(
            "mark_all_notifications_read",
            "Mark Inbox Read",
            true,
            "Mark every unread notification in the active inbox as read without archiving it. Takes \
             no arguments and returns { ok: true }. If a group update fails, earlier groups may \
             already be read. Use mark_notification_read to change just one notification.",
            object(&[], json!({})),
        ),
        write(
            "create_milestone",
            "Create Project Milestone",
            false,
            "Create a named milestone in a project and return { ok, milestone }. Names are \
             not deduplicated, so retries can create duplicates. Use update_milestone or \
             delete_milestone with the milestone ID to change or remove an existing milestone.",
            object(
                &["project", "name"],
                json!({
                    "project": { "type": "string", "description": "Project name or ID." },
                    "name": { "type": "string", "description": "Milestone name." },
                    "target_date": { "type": "string", "description": "Target date as YYYY-MM-DD." },
                    "description": { "type": "string", "description": "Milestone description." }
                }),
            ),
        ),
        write(
            "update_milestone",
            "Update Project Milestone",
            true,
            "Edit a milestone by ID from get_project and return { ok, milestone }. Change its name, \
             description or target date (YYYY-MM-DD). Set target_date to 'none' to clear the date. \
             Use create_milestone to add a milestone or delete_milestone to remove it.",
            object(
                &["milestone"],
                json!({
                    "milestone": { "type": "string", "description": "Milestone ID from get_project." },
                    "name": { "type": "string", "description": "New milestone name." },
                    "target_date": { "type": "string", "description": "Target date as YYYY-MM-DD, or 'none' to clear it." },
                    "description": { "type": "string", "description": "New milestone description." }
                }),
            ),
        ),
        destructive(
            "delete_issue",
            "Move Issue To Trash",
            "Move one issue to Linear's trash. Requires literal confirm: true. Returns { ok, id, \
             identifier, deleted }. For reversible removal via unarchive_issue, use archive_issue instead.",
            object(
                &["issue", "confirm"],
                json!({
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "confirm": { "type": "boolean", "description": "Must be literal true." }
                }),
            ),
        ),
        destructive(
            "archive_all_notifications",
            "Archive Inbox",
            "Archive all active inbox notifications. Requires literal confirm: true.",
            object(
                &["confirm"],
                json!({
                    "confirm": { "type": "boolean", "description": "Must be literal true." }
                }),
            ),
        ),
        destructive(
            "delete_milestone",
            "Delete Project Milestone",
            "Delete one project milestone by ID from get_project. Requires literal confirm: true. \
             Missing or string confirmation fails. Returns { ok, id, deleted: true }. Use \
             update_milestone to change the name or target date while keeping the milestone.",
            object(
                &["milestone", "confirm"],
                json!({
                    "milestone": { "type": "string", "description": "Milestone ID from get_project." },
                    "confirm": { "type": "boolean", "description": "Must be literal true." }
                }),
            ),
        ),
    ]
}
