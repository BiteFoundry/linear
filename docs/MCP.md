# Linear MCP Server & Local HTTP API (`:8794`)

`BiteFoundry/linear` exposes both a hardened stdio **Model Context Protocol (MCP)** server (`linear mcp`) powered by `bitefoundry-mcp` and a hardened loopback **HTTP JSON API** (`linear serve`, default `127.0.0.1:8794`) powered by `bitefoundry-serve`.

---

## MCP Quick Setup

### Claude Desktop / Cursor / Claude Code

```json
{
  "mcpServers": {
    "linear": {
      "command": "linear",
      "args": ["mcp"],
      "env": {
        "LINEAR_API_KEY": "lin_api_..."
      }
    }
  }
}
```

### Read-Only Mode (`--read-only`)

Pass `--read-only` to expose the **31 read-only tools** in `tools/list` and reject any `tools/call` targeting the **30 write tools**.

```sh
linear mcp --read-only
```

### Safety & Transport Guarantees

- **Bounded Stdio Framing**: Enforces an 8 MiB (`MAX_RPC_LINE_BYTES`) line cap; oversized frames receive JSON-RPC `INVALID_REQUEST` (`-32600`) and the server recovers cleanly on the next line.
- **Lazy Backend Initialization**: `initialize`, `ping`, `tools/list`, notifications, `--read-only` rejections, and missing `confirm: true` rejections never initialize SQLite, OS keyring, or HTTP clients.
- **Destructive Confirmation Gate** requires the JSON boolean `"confirm": true` for `archive_issue`, `unlink_issues`, `archive_notification`, `delete_issue`, `archive_all_notifications`, and `delete_milestone`. All six tools declare `destructiveHint: true`.
- **Strict Schemas** require object arguments and reject unknown top-level keys. All 61 tools expose the behavioral annotations `title`, `readOnlyHint`, `destructiveHint`, `idempotentHint`, and `openWorldHint`.
- **Output Budgeting**: When a list response exceeds `--max-output-chars` (default `32000`), the server trims array items when possible and uses the same valid JSON in `content[0].text` and `structuredContent`. The `truncated` field reports omitted items. If a response cannot be trimmed this way, the server truncates the text with an omission marker and drops `structuredContent`.

---

## Available Tools (61)

| Total | Read-only | Write | Destructive (included in write) |
| ---: | ---: | ---: | ---: |
| 61 | 31 | 30 | 6 |

### Tool Reference

| # | Tool | Mode | Confirmation | Description |
| :---: | :--- | :---: | :---: | :--- |
| 1 | `whoami` | Read-only | — | Return the authenticated Linear viewer and workspace organization. |
| 2 | `list_teams` | Read-only | — | List all teams in the workspace with keys, names, and descriptions. |
| 3 | `list_workflow_states` | Read-only | — | List workflow states (optional `team` filter). |
| 4 | `list_cycles` | Read-only | — | List sprint cycles with active flag and progress (optional `team` filter). |
| 5 | `list_projects` | Read-only | — | List workspace projects with state, progress, lead, and target date. |
| 6 | `list_labels` | Read-only | — | List workspace or team issue labels (optional `team` filter). |
| 7 | `list_issues` | Read-only | — | List issues filtered by `team`, `state`, `assignee`, `priority`, `cycle`, `project`, `label`, `created_by_me` (boolean), or `limit`. Returns summary fields. Use `get_issue` for description, comments, and relations. |
| 8 | `list_my_issues` | Read-only | — | List issues assigned to the authenticated viewer. Returns summary fields. Use `get_issue` for description, comments, and relations. |
| 9 | `list_triage` | Read-only | — | List issues currently in Triage state. Returns summary fields. Use `get_issue` for description, comments, and relations. |
| 10 | `get_issue` | Read-only | — | Fetch full issue detail (description, sub-issues, comments, relations, attachments, reactions) by key (`ENG-12`) or UUID; `refresh: true` re-reads it from Linear. |
| 11 | `search_issues` | Read-only | — | Offline SQLite FTS5 + CJK/short-token LIKE search with snippets. |
| 12 | `get_rate_limit_status` | Read-only | — | Return latest observed Linear API request & complexity rate-limit headers. |
| 13 | `list_inbox` | Read-only | — | List inbox notifications, newest first (`unread`, `include_snoozed`). |
| 14 | `get_project` | Read-only | — | Fetch a project with its milestones and recent status updates, by name or ID. |
| 15 | `list_documents` | Read-only | — | List documents without their content (optional `project` filter). |
| 16 | `get_document` | Read-only | — | Fetch a document with its Markdown content, by title, slug ID, or ID. |
| 17 | `search_documents` | Read-only | — | Search cached documents by title and content, with the text around each hit. |
| 18 | `list_initiatives` | Read-only | — | List initiatives with status, health, owner, target date, and project IDs. |
| 19 | `list_custom_views` | Read-only | — | List the saved (custom) views of the workspace. |
| 20 | `get_view_issues` | Read-only | — | List the issues a saved view selects, by view name or ID (`refresh: true` asks Linear again). |
| 21 | `create_issue` | Write | — | Create a new issue in a team with optional metadata, labels, `parent` (sub-issue), and `due_date`. |
| 22 | `update_issue` | Write | — | Patch fields on an existing issue (title, description, priority, state, assignee, cycle, project, parent, labels, estimate, due date). |
| 23 | `transition_issue` | Write | — | Move an issue to a target workflow state by name, type, or ID. |
| 24 | `assign_issue` | Write | — | Assign an issue to a workspace member by name, email, or user ID. |
| 25 | `move_issue_to_cycle` | Write | — | Assign an issue to a cycle by ID, cycle number, or `"active"`. |
| 26 | `move_issue_to_project` | Write | — | Assign an issue to a project by name or ID. |
| 27 | `add_comment` | Write | — | Post a Markdown comment on an issue. |
| 28 | `archive_issue` | Destructive | `confirm: true` | Archive an issue (requires literal `"confirm": true`). |
| 29 | `update_issues` | Write | — | Apply the same change to several issues at once (`issues: ["ENG-1", "ENG-2"]`). |
| 30 | `unarchive_issue` | Write | — | Restore an archived issue. |
| 31 | `link_issues` | Write | — | Relate two issues (`kind`: `blocks`, `blocked_by`, `duplicate_of`, `duplicated_by`, `related`). |
| 32 | `unlink_issues` | Destructive | `confirm: true` | Remove a relation by `relation_id` (requires literal `"confirm": true`). |
| 33 | `attach_link` | Write | — | Attach a web link (pull request, design, document) to an issue. |
| 34 | `mark_notification_read` | Write | — | Mark an inbox notification read, or unread with `read: false`. |
| 35 | `archive_notification` | Destructive | `confirm: true` | Archive an inbox notification (requires literal `"confirm": true`). |
| 36 | `post_project_update` | Write | — | Post a project status update with optional `health` (`on_track`, `at_risk`, `off_track`). |
| 37 | `create_document` | Write | — | Create a document with a `title` and optional Markdown `content`. Pass exactly one target, either `project` (name or ID) or `issue` (identifier or UUID). |
| 38 | `update_document` | Write | — | Change a document's title or replace its Markdown content. |
| 39 | `search_remote` | Read-only | — | Search Linear for issues (including archived issues and comment matches), projects, and documents. Pass `query`, optionally `scope` (`all`, `issues`, `projects`, or `documents`) and `limit` per kind (default 25). |
| 40 | `get_branch_issue` | Read-only | — | Find the issue linked to the current Git branch in the server's working directory, or pass an explicit `branch`. |
| 41 | `subscribe_issue` | Write | — | Subscribe the viewer to an `issue` or unsubscribe with `subscribed: false`. |
| 42 | `add_issue_label` | Write | — | Add a single `label` by name or ID to an `issue`. |
| 43 | `remove_issue_label` | Write | — | Remove a single `label` by name or ID from an `issue`. |
| 44 | `mark_all_notifications_read` | Write | — | Mark all active inbox notifications read. |
| 45 | `create_milestone` | Write | — | Create a milestone in a `project` with a `name` and optional `target_date` (YYYY-MM-DD) and `description`. |
| 46 | `update_milestone` | Write | — | Update a `milestone` by ID. Pass a `name`, `target_date` (YYYY-MM-DD or `none` to clear), or `description`. |
| 47 | `delete_issue` | Destructive | `confirm: true` | Move an `issue` to the trash. |
| 48 | `archive_all_notifications` | Destructive | `confirm: true` | Archive all active inbox notifications. |
| 49 | `delete_milestone` | Destructive | `confirm: true` | Delete a `milestone` by ID. |
| 50 | `find_issues_by_url` | Read-only | — | Find issues with an attachment matching `url` (PR, MR, or external link). Set `include_archived` to include archived issues. The `issues` and `attachments` arrays use the same order. |
| 51 | `semantic_search` | Read-only | — | Return ranked `hits` for `query`. Optional `types` can contain `issue`, `project`, `initiative`, or `document` (all when omitted or empty). `limit` defaults to 20 and `include_archived` defaults to false. |
| 52 | `suggest_issue_filter` | Read-only | — | Generate a Linear `IssueFilter` from `prompt`, optionally scoped by `team` (key, name, or ID) or `project` (name or ID). Returns `filter` and `log_id` by default. Set `execute: true` or pass `limit` to return matching `issues` (default limit 25). Explicit `execute: false` returns the suggestion. |
| 53 | `list_agent_sessions` | Read-only | — | List agent `sessions`. `limit` defaults to 20 and `include_archived` defaults to false. |
| 54 | `get_agent_session` | Read-only | — | Fetch a `session` by `id_or_slug`, with nested activities (`activities_limit`, default 20). |
| 55 | `list_release_pipelines` | Read-only | — | List release `pipelines` (`include_archived`, default false). |
| 56 | `list_releases` | Read-only | — | List `releases`, optionally filtered by `pipeline` ID (`include_archived`, default false). |
| 57 | `get_release` | Read-only | — | Fetch a `release` by `id_or_slug`, with linked issues. |
| 58 | `list_release_notes` | Read-only | — | List release `notes`, optionally filtered by `pipeline` and `release` IDs (`include_archived`, default false). |
| 59 | `create_issues` | Write | — | Create 1–50 issues in a single transaction. Supply `issues` as an ordered array of `IssueCreateInput` objects with `teamId` and a `title` or a template that supplies one. To link issues created in the same batch, place the parent first and reference its supplied `id` in the child's `parentId`. [Linear GraphQL schema](https://studio.apollographql.com/public/Linear-API/variant/current/schema/reference/inputs/IssueCreateInput) |
| 60 | `update_project` | Write | — | Change a `project`'s `name`, `description`, `lead`, `status`, `target_date`, or `start_date` (`"none"` removes the lead or clears a date). |
| 61 | `edit_comment` | Write | — | Replace the Markdown `body` of an issue `comment` (ID from `get_issue`). |

`update_issue`, `update_document`, and `update_project` accept `expected_updated_at`, the `updated_at` value from an earlier read. The server first reads the record's current `updatedAt` from Linear; if it differs, the call fails with a `conflict` error and writes nothing. Linear mutations take no such precondition, so a change that lands between that read and the write goes unnoticed.

---

## Local HTTP API (`127.0.0.1:8794`)

Start the local HTTP JSON server on port `8794`:

```sh
linear serve --host 127.0.0.1 --port 8794
```

### Security Model (`bitefoundry-serve`)

- **Loopback-First**: Defaults to `127.0.0.1:8794`. Without `--token`, generates a random 64-hex-character Bearer token for the session (printed once to `stderr`).
- **Non-Loopback Protection**: Binding to a non-loopback IP (e.g. `0.0.0.0`) **always** requires an explicit `--token` (or `LINEAR_SERVE_TOKEN`); `--allow-keyless` is rejected on non-loopback binds.
- **DNS-Rebinding Protection**: Rejects non-loopback `Host` headers with `403 Forbidden` unless explicitly permitted via `--allowed-host`.
- **CSRF Protection**: Rejects browser requests carrying `Sec-Fetch-Site: cross-site` or unlisted `Origin` headers with `403 Forbidden` unless allowed via `--allow-origin`.
- **Constant-Time Auth**: All `/api/v1/*` routes and `/mcp` enforce constant-time `Authorization: Bearer <token>` validation; `GET /health` is exempt for liveness checks.

### MCP over HTTP (`POST /mcp`)

`linear serve` also answers Streamable HTTP MCP clients at `POST /mcp`, behind the same Bearer token, `Host`, and `Origin` checks. `tools/list` shows the 31 read-only tools and write calls are rejected unless the server starts with `--mcp-allow-write`. `--mcp-max-output-chars` caps each tool response (default `32000`).

```sh
linear serve --mcp-allow-write
```

### Endpoints

| Method | Path | Auth | Description |
| :--- | :--- | :---: | :--- |
| `GET` | `/health` | No | Liveness probe returning service name, version, and demo flag. |
| `POST` | `/mcp` | Bearer | Streamable HTTP MCP endpoint (read-only tools unless `--mcp-allow-write`). |
| `GET` | `/api/v1/whoami` | Bearer | Current viewer & organization context. |
| `GET` | `/api/v1/teams` | Bearer | List workspace teams. |
| `GET` | `/api/v1/states` | Bearer | List workflow states (`?team=ENG`). |
| `GET` | `/api/v1/cycles` | Bearer | List sprint cycles (`?team=ENG`). |
| `GET` | `/api/v1/projects` | Bearer | List workspace projects. |
| `POST` | `/api/v1/projects` | Bearer | Create a project (`{"name", "teams": ["ENG"], "status", "lead", "target_date", ...}`). |
| `GET` | `/api/v1/projects/{id}` | Bearer | Project detail with milestones and recent status updates. |
| `PATCH` | `/api/v1/projects/{id}` | Bearer | Update a project (`"none"` clears the lead or a date). |
| `GET` | `/api/v1/projects/{id}/updates` | Bearer | List a project's status updates, newest first. |
| `POST` | `/api/v1/projects/{id}/updates` | Bearer | Post a status update (`{"body": "...", "health": "on_track"}`). |
| `GET` | `/api/v1/labels` | Bearer | List labels (`?team=ENG`). |
| `GET` | `/api/v1/rate-limit` | Bearer | Latest observed Linear API rate-limit headers. |
| `GET` | `/api/v1/issues` | Bearer | List or search issues (`?team=&state=&cycle=&project=&priority=&q=&limit=`). |
| `GET` | `/api/v1/issues/{id}` | Bearer | Get issue detail with comments, sub-issues, relations, attachments, and reactions (`?refresh=true` re-reads it from Linear). |
| `POST` | `/api/v1/issues` | Bearer | Create a new issue (`Content-Type: application/json`; accepts `parent` and `due_date`). |
| `PATCH` | `/api/v1/issues/{id}` | Bearer | Update an existing issue (`Content-Type: application/json`; `"due_date": "none"` clears the date). |
| `POST` | `/api/v1/issues/batch` | Bearer | Apply the same change to several issues (`{"ids": ["ENG-1", "ENG-2"], "state": "Done"}`). |
| `POST` | `/api/v1/issues/{id}/comments` | Bearer | Add a Markdown comment (`{"body": "..."}`). |
| `POST` | `/api/v1/issues/{id}/archive` | Bearer | Archive an issue. |
| `POST` | `/api/v1/issues/{id}/unarchive` | Bearer | Restore an archived issue. |
| `GET` | `/api/v1/issues/{id}/relations` | Bearer | List an issue's relations. |
| `POST` | `/api/v1/issues/{id}/relations` | Bearer | Link to another issue (`{"kind": "blocks", "other": "ENG-2"}`; kinds: `blocks`, `blocked_by`, `duplicate_of`, `duplicated_by`, `related`). |
| `DELETE` | `/api/v1/issues/{id}/relations/{relation_id}` | Bearer | Remove a relation. |
| `GET` | `/api/v1/issues/{id}/attachments` | Bearer | List an issue's link attachments. |
| `POST` | `/api/v1/issues/{id}/attachments` | Bearer | Attach a web link (`{"url": "https://...", "title": "..."}`). |
| `DELETE` | `/api/v1/issues/{id}/attachments/{attachment_id}` | Bearer | Remove an attachment. |
| `POST` | `/api/v1/issues/{id}/reactions` | Bearer | Add an emoji reaction (`{"emoji": "+1"}`). |
| `GET` | `/api/v1/inbox` | Bearer | List notifications (`?unread=true&snoozed=true&refresh=true`). |
| `PATCH` | `/api/v1/inbox/{id}` | Bearer | Mark read or unread (`{"read": true}`), snooze (`{"snoozed_until": "<RFC 3339>"}`) or unsnooze (`null`). |
| `POST` | `/api/v1/inbox/{id}/archive` | Bearer | Archive a notification. |
| `GET` | `/api/v1/documents` | Bearer | List documents without content (`?project=`), or search them (`?q=&limit=`). |
| `POST` | `/api/v1/documents` | Bearer | Create a document in a project (`{"title", "project", "content"}`). |
| `GET` | `/api/v1/documents/{id}` | Bearer | Get a document with its Markdown content (`?refresh=true`). |
| `PATCH` | `/api/v1/documents/{id}` | Bearer | Change a document's title or replace its content. |
| `GET` | `/api/v1/initiatives` | Bearer | List initiatives. |
| `GET` | `/api/v1/initiatives/{id}` | Bearer | Get an initiative with the projects it groups. |
| `GET` | `/api/v1/views` | Bearer | List saved views. |
| `GET` | `/api/v1/views/{id}/issues` | Bearer | List the issues a saved view selects (`?refresh=true`). |
| `POST` | `/api/v1/sync` | Bearer | Trigger metadata bootstrap + incremental delta sync. |

The `PATCH` routes for issues, projects, and documents accept `expected_updated_at`. When the record's current `updatedAt` in Linear differs, they answer `409` with error code `conflict` and write nothing.
