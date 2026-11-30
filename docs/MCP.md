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

Pass `--read-only` to expose only the **12 read-only tools** in `tools/list` and reject any `tools/call` targeting the 8 mutating tools:

```sh
linear mcp --read-only
```

### Zero-Login Demo Mode (`--demo`)

Test any MCP client completely offline against the deterministic 20-issue workspace without touching keychain or network:

```sh
linear --demo mcp
```

### Safety & Transport Guarantees

- **Bounded Stdio Framing**: Enforces an 8 MiB (`MAX_RPC_LINE_BYTES`) line cap; oversized frames receive JSON-RPC `INVALID_REQUEST` (`-32600`) and the server recovers cleanly on the next line.
- **Lazy Backend Initialization**: `initialize`, `ping`, `tools/list`, notifications, `--read-only` rejections, and missing `confirm: true` rejections never initialize SQLite, OS keyring, or HTTP clients.
- **Destructive Confirmation Gate**: `archive_issue` declares `destructiveHint: true` and `requires_confirm: true` — calls without literal `"confirm": true` are rejected before execution.
- **Strict Schemas**: All 20 tools declare `"type": "object"`, `"additionalProperties": false`, and full MCP 2025 behavioral annotations (`title`, `readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`).
- **Output Budgeting**: Responses exceeding `--max-output-chars` (default `32000`) are truncated on a UTF-8 character boundary.

---

## Available Tools (20)

| # | Tool | Mode | Confirmation | Description |
| :---: | :--- | :---: | :---: | :--- |
| 1 | `whoami` | Read-only | — | Return the authenticated Linear viewer and workspace organization. |
| 2 | `list_teams` | Read-only | — | List all teams in the workspace with keys, names, and descriptions. |
| 3 | `list_workflow_states` | Read-only | — | List workflow states (optional `team` filter). |
| 4 | `list_cycles` | Read-only | — | List sprint cycles with active flag and progress (optional `team` filter). |
| 5 | `list_projects` | Read-only | — | List workspace projects with state, progress, lead, and target date. |
| 6 | `list_labels` | Read-only | — | List workspace or team issue labels (optional `team` filter). |
| 7 | `list_issues` | Read-only | — | List issues filtered by `team`, `state`, `assignee`, `priority`, `cycle`, `project`, `label`, `limit`. |
| 8 | `list_my_issues` | Read-only | — | List issues assigned to the authenticated viewer. |
| 9 | `list_triage` | Read-only | — | List issues currently in Triage state. |
| 10 | `get_issue` | Read-only | — | Fetch full issue detail (description, sub-issues, comments) by key (`ENG-12`) or UUID. |
| 11 | `search_issues` | Read-only | — | Offline SQLite FTS5 + CJK/short-token LIKE search with snippets. |
| 12 | `get_rate_limit_status` | Read-only | — | Return latest observed Linear API request & complexity rate-limit headers. |
| 13 | `create_issue` | Write | — | Create a new issue in a team with optional metadata and labels. |
| 14 | `update_issue` | Write | — | Patch fields on an existing issue (title, description, priority, state, assignee, cycle, project, parent, labels, estimate). |
| 15 | `transition_issue` | Write | — | Move an issue to a target workflow state by name, type, or ID. |
| 16 | `assign_issue` | Write | — | Assign an issue to a workspace member by name, email, or user ID. |
| 17 | `move_issue_to_cycle` | Write | — | Assign an issue to a cycle by ID, cycle number, or `"active"`. |
| 18 | `move_issue_to_project` | Write | — | Assign an issue to a project by name or ID. |
| 19 | `add_comment` | Write | — | Post a Markdown comment on an issue. |
| 20 | `archive_issue` | Destructive | `confirm: true` | Archive an issue (requires literal `"confirm": true`). |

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
- **Constant-Time Auth**: All `/api/v1/*` routes enforce constant-time `Authorization: Bearer <token>` validation; `GET /health` is exempt for liveness checks.

### Endpoints

| Method | Path | Auth | Description |
| :--- | :--- | :---: | :--- |
| `GET` | `/health` | No | Liveness probe returning service name, version, and demo flag. |
| `GET` | `/api/v1/whoami` | Bearer | Current viewer & organization context. |
| `GET` | `/api/v1/teams` | Bearer | List workspace teams. |
| `GET` | `/api/v1/states` | Bearer | List workflow states (`?team=ENG`). |
| `GET` | `/api/v1/cycles` | Bearer | List sprint cycles (`?team=ENG`). |
| `GET` | `/api/v1/projects` | Bearer | List workspace projects. |
| `GET` | `/api/v1/labels` | Bearer | List labels (`?team=ENG`). |
| `GET` | `/api/v1/rate-limit` | Bearer | Latest observed Linear API rate-limit headers. |
| `GET` | `/api/v1/issues` | Bearer | List or search issues (`?team=&state=&cycle=&project=&priority=&q=&limit=`). |
| `GET` | `/api/v1/issues/{id}` | Bearer | Get issue detail with comments and sub-issues. |
| `POST` | `/api/v1/issues` | Bearer | Create a new issue (`Content-Type: application/json`). |
| `PATCH` | `/api/v1/issues/{id}` | Bearer | Update an existing issue (`Content-Type: application/json`). |
| `POST` | `/api/v1/issues/{id}/comments` | Bearer | Add a Markdown comment (`{"body": "..."}`). |
| `POST` | `/api/v1/issues/{id}/archive` | Bearer | Archive an issue. |
| `POST` | `/api/v1/sync` | Bearer | Trigger metadata bootstrap + incremental delta sync. |
