//! Typed catalog and strict JSON Schemas for the 61 Linear MCP tools.

use bitefoundry_mcp::{McpToolDef, ToolAnnotations};
use serde_json::json;

use super::{catalog_extra, catalog_v03, catalog_v04};

/// Builds the complete MCP catalog for `BiteFoundry/linear`, read-only tools first.
pub fn tool_defs() -> Vec<McpToolDef> {
    let mut defs = Vec::with_capacity(61);
    defs.extend(workspace_read_tools());
    defs.extend(issue_read_tools());
    defs.extend(catalog_extra::extra_read_tools());
    defs.extend(catalog_v03::read_tools());
    defs.extend(catalog_v04::read_tools());
    defs.extend(issue_crud_write_tools());
    defs.extend(issue_workflow_write_tools());
    defs.extend(catalog_extra::extra_write_tools());
    defs.extend(catalog_v03::write_tools());
    defs.push(catalog_v04::create_issues());
    defs
}

fn workspace_read_tools() -> Vec<McpToolDef> {
    vec![
        McpToolDef::read_only(
            "whoami",
            "Return the currently authenticated Linear viewer, organization, and auth mode.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("Get Current Linear Viewer")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "list_teams",
            "List all teams in the Linear workspace with keys, names, and descriptions.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("List Teams")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "list_workflow_states",
            "List workflow states (Triage, Backlog, Todo, In Progress, In Review, Done, Canceled), optionally filtered by team key or ID.",
            json!({
                "type": "object",
                "properties": {
                    "team": { "type": "string", "description": "Optional team key (e.g. ENG) or team ID." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("List Workflow States")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "list_cycles",
            "List sprint cycles across teams or pass a team key or ID from list_teams. Unknown \
             teams fail. Returns { ok, count, cycles } with dates, active status and progress. Use \
             a cycle ID or number with move_issue_to_cycle to schedule an issue.",
            json!({
                "type": "object",
                "properties": {
                    "team": { "type": "string", "description": "Optional team key (e.g. ENG) or team ID." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("List Cycles")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "list_projects",
            "List workspace projects with state, progress, lead, and target dates.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("List Projects")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "list_labels",
            "List all issue labels or pass a team key or ID to include that team's labels and \
             workspace-wide labels. Unknown teams fail. Returns { ok, count, labels } with IDs, \
             names and colors. Use the ID with add_issue_label or remove_issue_label when names \
             overlap.",
            json!({
                "type": "object",
                "properties": {
                    "team": { "type": "string", "description": "Optional team key (e.g. ENG) or team ID." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("List Labels")
                .with_open_world(true),
        ),
    ]
}

fn issue_read_tools() -> Vec<McpToolDef> {
    vec![
        McpToolDef::read_only(
            "list_issues",
            "List Linear issues with optional filters for team, state, assignee, priority (0..4), cycle, project, label, or whether the viewer created them. Returns summary fields; use get_issue for description, comments, and relations.",
            json!({
                "type": "object",
                "properties": {
                    "team": { "type": "string", "description": "Team key (e.g. ENG) or ID." },
                    "state": { "type": "string", "description": "Workflow state name (e.g. In Progress) or type (started, completed)." },
                    "assignee": { "type": "string", "description": "Assignee name, email, or user ID." },
                    "priority": { "type": "integer", "minimum": 0, "maximum": 4, "description": "Linear priority (0=None, 1=Urgent, 2=High, 3=Medium, 4=Low)." },
                    "cycle": { "type": "string", "description": "Cycle ID, number (e.g. 14), or \"active\"." },
                    "project": { "type": "string", "description": "Project name or ID." },
                    "label": { "type": "string", "description": "Issue label name." },
                    "created_by_me": { "type": "boolean", "description": "Only issues created by the authenticated viewer." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50, "description": "Maximum issues to return (default 50)." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("List Issues")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "list_my_issues",
            "List issues assigned to the currently authenticated Linear viewer. Returns summary fields; use get_issue for description, comments, and relations.",
            json!({
                "type": "object",
                "properties": {
                    "team": { "type": "string", "description": "Optional team key (e.g. ENG) or ID." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50, "description": "Maximum issues to return (default 50)." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("List My Issues")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "list_triage",
            "List issues currently in the Triage workflow state. Returns summary fields; use get_issue for description, comments, and relations.",
            json!({
                "type": "object",
                "properties": {
                    "team": { "type": "string", "description": "Optional team key (e.g. ENG) or ID." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 50, "description": "Maximum triage issues to return (default 50)." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("List Triage Issues")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "get_issue",
            "Get full details of a Linear issue by identifier (e.g. ENG-12) or UUID, including Markdown description, sub-issues, comments, relations, attachments, and reactions.",
            json!({
                "type": "object",
                "required": ["issue"],
                "properties": {
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12, case-insensitive) or UUID." },
                    "refresh": { "type": "boolean", "description": "Re-read the issue from Linear first (default false)." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("Get Issue Detail")
                .with_open_world(true),
        ),
        McpToolDef::read_only(
            "search_issues",
            "Search locally cached issues with SQLite FTS5, exact identifier matching, and a \
             LIKE fallback for CJK or short tokens. An empty cache may trigger an initial \
             remote sync. Use search_remote for live API results or semantic_search to rank \
             matches by meaning.",
            json!({
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": { "type": "string", "description": "Search query string or issue identifier (e.g. ENG-12)." },
                    "team": { "type": "string", "description": "Optional team key (e.g. ENG) to scope results." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 25, "description": "Maximum search matches to return (default 25)." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("Search Issues")
                .with_open_world(false),
        ),
        McpToolDef::read_only(
            "get_rate_limit_status",
            "Check the latest observed Linear GraphQL request and complexity budgets without making \
             a new API call. Pass no arguments. Returns { ok, demo, rate_limit } with limits, \
             remaining amounts and request reset time in milliseconds. Unobserved fields are null. \
             Demo values are simulated.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
        .with_annotations(
            ToolAnnotations::read_only()
                .with_title("Get API Rate Limit Status")
                .with_open_world(false),
        ),
    ]
}

fn issue_crud_write_tools() -> Vec<McpToolDef> {
    vec![
        McpToolDef::write(
            "create_issue",
            "Create one issue with a team key or ID and a nonempty title. Set parent to make a sub-issue. \
             Returns { ok, issue } with the new identifier. Use create_issues for a batch of GraphQL inputs.",
            json!({
                "type": "object",
                "required": ["team", "title"],
                "properties": {
                    "team": { "type": "string", "description": "Target team key (e.g. ENG) or ID." },
                    "title": { "type": "string", "description": "Issue title." },
                    "description": { "type": "string", "description": "Optional Markdown description." },
                    "priority": { "type": "integer", "minimum": 0, "maximum": 4, "description": "Linear priority (0=None, 1=Urgent, 2=High, 3=Medium, 4=Low)." },
                    "state": { "type": "string", "description": "Optional workflow state name or ID." },
                    "assignee": { "type": "string", "description": "Optional assignee name, email, or user ID." },
                    "cycle": { "type": "string", "description": "Optional cycle ID, number, or \"active\"." },
                    "project": { "type": "string", "description": "Optional project name or ID." },
                    "parent": { "type": "string", "description": "Optional parent issue identifier or UUID." },
                    "labels": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional array of label names or IDs."
                    },
                    "estimate": { "type": "number", "description": "Optional numeric story-point estimate." },
                    "due_date": { "type": "string", "description": "Optional due date as YYYY-MM-DD." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::write()
                .with_title("Create Issue")
                .with_idempotent(false)
                .with_open_world(true),
        ),
        McpToolDef::write(
            "update_issue",
            "Change one or more fields on one issue and return { ok, issue }. Pass expected_updated_at \
             from a prior read to reject stale edits. Use update_issues for a shared patch across issues, \
             or transition_issue, assign_issue, move_issue_to_cycle or move_issue_to_project for one field.",
            json!({
                "type": "object",
                "required": ["issue"],
                "properties": {
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "title": { "type": "string", "description": "Updated issue title." },
                    "description": { "type": "string", "description": "Updated Markdown description." },
                    "priority": { "type": "integer", "minimum": 0, "maximum": 4, "description": "Linear priority (0..4)." },
                    "state": { "type": "string", "description": "Target workflow state name or ID." },
                    "assignee": { "type": "string", "description": "Target assignee name, email, or user ID." },
                    "cycle": { "type": "string", "description": "Target cycle ID, number, or \"active\"." },
                    "project": { "type": "string", "description": "Target project name or ID." },
                    "parent": { "type": "string", "description": "Target parent issue identifier or UUID." },
                    "labels": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Replacement array of label names or IDs."
                    },
                    "estimate": { "type": "number", "description": "Updated numeric estimate." },
                    "due_date": { "type": "string", "description": "Due date as YYYY-MM-DD, or \"none\" to clear it." },
                    "expected_updated_at": { "type": "string", "description": "updatedAt from an earlier read; if the issue changed since, the call fails with a conflict and writes nothing." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::write()
                .with_title("Update Issue")
                .with_idempotent(true)
                .with_open_world(true),
        ),
        McpToolDef::write(
            "add_comment",
            "Post a new Markdown comment on an issue identified by key or UUID. Returns \
             { ok, comment }. Use edit_comment with a comment ID to replace existing text.",
            json!({
                "type": "object",
                "required": ["issue", "body"],
                "properties": {
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "body": { "type": "string", "description": "Non-empty Markdown comment body." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::write()
                .with_title("Add Issue Comment")
                .with_idempotent(false)
                .with_open_world(true),
        ),
        McpToolDef::destructive(
            "archive_issue",
            "Archive a Linear issue. Destructive operation — requires literal confirm: true.",
            json!({
                "type": "object",
                "required": ["issue", "confirm"],
                "properties": {
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "confirm": { "type": "boolean", "description": "Must be literal true to execute archive_issue." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::destructive()
                .with_title("Archive Issue")
                .with_idempotent(true)
                .with_open_world(true),
        )
        .with_requires_confirm(true),
    ]
}

fn issue_workflow_write_tools() -> Vec<McpToolDef> {
    vec![
        McpToolDef::write(
            "transition_issue",
            "Set only the workflow state of one issue and return { ok, issue }. Choose a state name, \
             type or ID from list_workflow_states for its team. Use update_issue to change other fields too.",
            json!({
                "type": "object",
                "required": ["issue", "state"],
                "properties": {
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "state": { "type": "string", "description": "Target workflow state name, type, or ID." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::write()
                .with_title("Transition Issue State")
                .with_idempotent(true)
                .with_open_world(true),
        ),
        McpToolDef::write(
            "assign_issue",
            "Set only the assignee of an issue by key or UUID. Identify the workspace member by \
             name, email or user ID. Unknown users and ambiguous partial names fail. Returns { ok, \
             issue }. Use update_issue to change other fields at the same time.",
            json!({
                "type": "object",
                "required": ["issue", "assignee"],
                "properties": {
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "assignee": { "type": "string", "description": "Assignee display name, email, or user ID." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::write()
                .with_title("Assign Issue")
                .with_idempotent(true)
                .with_open_world(true),
        ),
        McpToolDef::write(
            "move_issue_to_cycle",
            "Set only the cycle of one issue and return { ok, issue }. Use a cycle ID or number from \
             list_cycles for its team, or 'active' if a cycle is running. Use update_issue for multiple fields.",
            json!({
                "type": "object",
                "required": ["issue", "cycle"],
                "properties": {
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "cycle": { "type": "string", "description": "Target cycle ID, number, or \"active\"." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::write()
                .with_title("Move Issue To Cycle")
                .with_idempotent(true)
                .with_open_world(true),
        ),
        McpToolDef::write(
            "move_issue_to_project",
            "Set only the project of one issue and return { ok, issue }. Supply an existing project name \
             or ID from list_projects. Use update_issue to change other fields in the same call.",
            json!({
                "type": "object",
                "required": ["issue", "project"],
                "properties": {
                    "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                    "project": { "type": "string", "description": "Target project name or ID." }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(
            ToolAnnotations::write()
                .with_title("Move Issue To Project")
                .with_idempotent(true)
                .with_open_world(true),
        ),
    ]
}
