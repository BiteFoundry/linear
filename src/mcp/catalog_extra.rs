//! MCP tool definitions added in v0.2.0: inbox, projects, documents, initiatives, saved views,
//! and the issue tools beyond single-issue edits (8 read-only + 10 write).

use bitefoundry_mcp::{McpToolDef, ToolAnnotations};
use serde_json::{json, Value};

/// A strict object schema: only `properties` are accepted, and `required` must be present.
pub(super) fn object(required: &[&str], properties: Value) -> Value {
    json!({
        "type": "object",
        "required": required,
        "properties": properties,
        "additionalProperties": false
    })
}

pub(super) fn read(name: &str, title: &str, description: &str, schema: Value) -> McpToolDef {
    McpToolDef::read_only(name, description, schema).with_annotations(
        ToolAnnotations::read_only()
            .with_title(title)
            .with_open_world(true),
    )
}

pub(super) fn write(
    name: &str,
    title: &str,
    idempotent: bool,
    description: &str,
    schema: Value,
) -> McpToolDef {
    McpToolDef::write(name, description, schema).with_annotations(
        ToolAnnotations::write()
            .with_title(title)
            .with_idempotent(idempotent)
            .with_open_world(true),
    )
}

/// A tool that removes something: it only runs with a literal `confirm: true`.
pub(super) fn destructive(name: &str, title: &str, description: &str, schema: Value) -> McpToolDef {
    McpToolDef::destructive(name, description, schema)
        .with_annotations(
            ToolAnnotations::destructive()
                .with_title(title)
                .with_idempotent(true)
                .with_open_world(true),
        )
        .with_requires_confirm(true)
}

pub(super) fn extra_read_tools() -> Vec<McpToolDef> {
    vec![
        read(
            "list_inbox",
            "List Inbox Notifications",
            "List the viewer's Linear inbox notifications, newest first, with the issue or project each one is about.",
            object(&[], json!({
                "unread": { "type": "boolean", "description": "Only unread notifications (default false)." },
                "include_snoozed": { "type": "boolean", "description": "Include snoozed notifications (default false)." }
            })),
        ),
        read(
            "get_project",
            "Get Project Detail",
            "Fetch one project by name or ID. Returns { ok, project, milestones, updates } with recent \
             status posts. Use list_projects to browse projects or find the ID if names overlap.",
            object(&["project"], json!({
                "project": { "type": "string", "description": "Project name or ID." }
            })),
        ),
        read(
            "list_documents",
            "List Documents",
            "List Linear documents (without their content), most recently updated first, optionally only those of one project.",
            object(&[], json!({
                "project": { "type": "string", "description": "Optional project name or ID." }
            })),
        ),
        read(
            "get_document",
            "Get Document",
            "Get a Linear document with its Markdown content, by title, slug ID, or ID.",
            object(&["document"], json!({
                "document": { "type": "string", "description": "Document title, slug ID, or ID." }
            })),
        ),
        read(
            "search_documents",
            "Search Documents",
            "Search locally cached documents with SQLite LIKE. Each query term must appear \
             in the title or content. An empty cache may trigger an initial remote sync. \
             Returns matches with snippets. Use search_issues for cached issues.",
            object(&["query"], json!({
                "query": { "type": "string", "description": "Search text." },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20, "description": "Maximum matches to return (default 20)." }
            })),
        ),
        read(
            "list_initiatives",
            "List Initiatives",
            "List workspace initiatives without filters. Returns { ok, count, initiatives } with status, \
             health, owner, target date and grouped project IDs. Pass a project ID to get_project for details.",
            object(&[], json!({})),
        ),
        read(
            "list_custom_views",
            "List Saved Views",
            "List saved workspace views with their IDs, names, model types and sharing status. \
             Takes no arguments and rejects filters. Returns { ok, count, views }. Pass the ID of a \
             view whose model_name is 'Issue' to get_view_issues to fetch its matching issues.",
            object(&[], json!({})),
        ),
        read(
            "get_view_issues",
            "List Issues Of A Saved View",
            "Return { ok, count, issues } for a saved view by name or ID from list_custom_views. \
             Linear returns up to 100 matching issues. Set refresh to true to bypass cached results \
             after the first fetch. Unknown views and views for other model types fail.",
            object(&["view"], json!({
                "view": { "type": "string", "description": "Saved view name or ID." },
                "refresh": { "type": "boolean", "description": "Ask Linear again instead of using the last result (default false)." }
            })),
        ),
    ]
}

pub(super) fn extra_write_tools() -> Vec<McpToolDef> {
    vec![
        write(
            "update_issues",
            "Update Several Issues",
            true,
            "Apply the same patch to one or more issue IDs or keys. Supply at least one field. \
             Returns { ok, count, issues } in input order with duplicates removed. Earlier batches remain \
             applied if a later one fails. expected_updated_at is unsupported. Use update_issue for conflict checks.",
            object(&["issues"], json!({
                "issues": {
                    "type": "array",
                    "items": { "type": "string" },
                    "minItems": 1,
                    "description": "Issue identifiers (e.g. ENG-12) or UUIDs."
                },
                "state": { "type": "string", "description": "Target workflow state name or ID." },
                "priority": { "type": "integer", "minimum": 0, "maximum": 4, "description": "Linear priority (0..4)." },
                "assignee": { "type": "string", "description": "Target assignee name, email, or user ID." },
                "cycle": { "type": "string", "description": "Target cycle ID, number, or \"active\"." },
                "project": { "type": "string", "description": "Target project name or ID." },
                "labels": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Replacement array of label names or IDs."
                },
                "estimate": { "type": "number", "description": "Numeric estimate." },
                "due_date": { "type": "string", "description": "Due date as YYYY-MM-DD, or \"none\" to clear it." }
            })),
        ),
        write(
            "unarchive_issue",
            "Restore Archived Issue",
            true,
            "Undo archive_issue for an issue and the sub-issues archived with it. Pass the issue \
             key or UUID. Use the UUID if the key is absent from the local cache. An unknown issue \
             fails. Returns { ok, id, identifier, archived: false } for the restored issue.",
            object(&["issue"], json!({
                "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." }
            })),
        ),
        write(
            "link_issues",
            "Link Two Issues",
            false,
            "Create a relation between distinct issues and return { ok, relation }. Read kind from issue \
             to other (e.g. issue blocks other). With duplicate_of, Linear moves issue to Duplicate. \
             Self-links fail. Use unlink_issues with the returned relation ID to remove the link.",
            object(&["issue", "other"], json!({
                "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                "other": { "type": "string", "description": "The other issue's identifier or UUID." },
                "kind": {
                    "type": "string",
                    "enum": ["blocks", "blocked_by", "duplicate_of", "duplicated_by", "related"],
                    "default": "related",
                    "description": "How `issue` relates to `other` (default related)."
                }
            })),
        ),
        destructive(
            "unlink_issues",
            "Remove Issue Relation",
            "Remove a relation between two issues by relation ID (see get_issue). Destructive operation — requires literal confirm: true.",
            object(&["relation_id", "confirm"], json!({
                "relation_id": { "type": "string", "description": "Relation ID from get_issue's relations." },
                "confirm": { "type": "boolean", "description": "Must be literal true to execute unlink_issues." }
            })),
        ),
        write(
            "attach_link",
            "Attach Link To Issue",
            false,
            "Attach a web URL to an issue by key or UUID and return { ok, attachment }. The URL \
             must start with http:// or https://. Omit title to let Linear derive it. Use \
             link_issues to express a dependency between two Linear issues.",
            object(&["issue", "url"], json!({
                "issue": { "type": "string", "description": "Issue identifier (e.g. ENG-12) or UUID." },
                "url": { "type": "string", "description": "Link to attach (http:// or https://)." },
                "title": { "type": "string", "description": "Optional title; Linear derives one from the URL when omitted." }
            })),
        ),
        write(
            "mark_notification_read",
            "Mark Notification Read",
            true,
            "Set one notification from list_inbox to read (default) or unread (read=false). \
             Returns { ok, notification }. Use mark_all_notifications_read for the whole inbox \
             or archive_notification to remove an item from the inbox.",
            object(&["notification"], json!({
                "notification": { "type": "string", "description": "Notification ID from list_inbox." },
                "read": { "type": "boolean", "default": true, "description": "false marks it unread (default true)." }
            })),
        ),
        destructive(
            "archive_notification",
            "Archive Notification",
            "Archive an inbox notification, removing it from the inbox. Destructive operation — requires literal confirm: true.",
            object(&["notification", "confirm"], json!({
                "notification": { "type": "string", "description": "Notification ID from list_inbox." },
                "confirm": { "type": "boolean", "description": "Must be literal true to execute archive_notification." }
            })),
        ),
        write(
            "post_project_update",
            "Post Project Status Update",
            false,
            "Publish a nonempty Markdown status post to a project by name or ID. Supplying health also \
             sets the project's health. Returns { ok, update }. Use update_project to edit project fields.",
            object(&["project", "body"], json!({
                "project": { "type": "string", "description": "Project name or ID." },
                "body": { "type": "string", "description": "Non-empty Markdown body of the update." },
                "health": {
                    "type": "string",
                    "enum": ["on_track", "at_risk", "off_track"],
                    "description": "Optional health; it becomes the project's health."
                }
            })),
        ),
        write(
            "create_document",
            "Create Document",
            false,
            "Create a document with a nonempty title and optional Markdown content. Supply exactly \
             one project (name or ID) or issue (key or UUID). Providing both or neither fails. \
             Returns { ok, document }. Use update_document to edit an existing document.",
            {
                let mut schema = object(&["title"], json!({
                    "title": { "type": "string", "description": "Document title." },
                    "project": { "type": "string", "description": "Project name or ID." },
                    "issue": { "type": "string", "description": "Issue identifier or UUID." },
                    "content": { "type": "string", "description": "Optional Markdown content." }
                }));
                schema["oneOf"] = json!([{ "required": ["project"] }, { "required": ["issue"] }]);
                schema
            },
        ),
        write(
            "update_document",
            "Update Document",
            true,
            "Rename an existing document, replace its entire Markdown content, or both. Supply title or \
             content. A stale expected_updated_at rejects the edit. Returns { ok, document }. \
             Use create_document to start a new document.",
            object(&["document"], json!({
                "document": { "type": "string", "description": "Document title, slug ID, or ID." },
                "title": { "type": "string", "description": "New title." },
                "content": { "type": "string", "description": "New Markdown content, replacing the current one." },
                "expected_updated_at": { "type": "string", "description": "updatedAt from an earlier read; if the document changed since, the call fails with a conflict and writes nothing." }
            })),
        ),
        write(
            "update_project",
            "Update Project",
            true,
            "Change at least one field of a project by name or ID. Set name, description, lead, \
             status or dates (YYYY-MM-DD). Use 'none' to clear the lead or a date. A stale \
             expected_updated_at rejects the edit. Returns { ok, project }. Use post_project_update \
             for a status message.",
            object(&["project"], json!({
                "project": { "type": "string", "description": "Project name or ID." },
                "name": { "type": "string", "description": "New name." },
                "description": { "type": "string", "description": "New Markdown description." },
                "lead": { "type": "string", "description": "Lead's name, email, or user ID, or \"none\"." },
                "status": { "type": "string", "description": "Status name, ID, or category (e.g. started, completed)." },
                "target_date": { "type": "string", "description": "Target date as YYYY-MM-DD, or \"none\"." },
                "start_date": { "type": "string", "description": "Start date as YYYY-MM-DD, or \"none\"." },
                "expected_updated_at": { "type": "string", "description": "updatedAt from an earlier read; if the project changed since, the call fails with a conflict and writes nothing." }
            })),
        ),
        write(
            "edit_comment",
            "Edit Comment",
            true,
            "Replace the entire Markdown body of an existing comment. Use a comment ID from \
             get_issue. An uncached ID or blank body fails. Returns { ok, comment } with the edited \
             text. Use add_comment to post a separate comment.",
            object(&["comment", "body"], json!({
                "comment": { "type": "string", "description": "Comment ID from get_issue." },
                "body": { "type": "string", "description": "New non-empty Markdown body." }
            })),
        ),
    ]
}
