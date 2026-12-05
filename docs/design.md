# `BiteFoundry/linear` Architecture & Design

## Overview

`BiteFoundry/linear` is a single-binary Rust terminal client and AI agent toolkit for Linear built directly on the **BiteFoundry 11-Crate Starter Pack**, delivering CLI, local HTTP JSON API (`127.0.0.1:8794`), 61 MCP tools (stdio and `POST /mcp`), offline SQLite WAL + FTS5 search, realtime WebSocket subscriptions, 2-lane delta sync, single-instance IPC daemon, and a 60fps List/Kanban TUI.

## BiteFoundry Starter Pack Mapping

| Crate | Role in `BiteFoundry/linear` |
| :--- | :--- |
| `bitefoundry-runtime` | Corporate TLS extra-CA trust (`LINEAR_EXTRA_CA_PEM`), adaptive Tokio runtime, `JsonErrorEnvelope`, 429 exponential backoff + circuit breaker, single-instance IPC daemon, SHA-256 self-updater. |
| `bitefoundry-auth` | OS keyring (`bitefoundry-linear`) with 800ms D-Bus hang guard & `0600` atomic fallback, `LINEAR_*` external token broker, OAuth 2.0 PKCE loopback login. |
| `bitefoundry-sqlite` | 4-reader WAL `SqlitePool`, migrations, trigram → unicode61 FTS5 tokenizer selection, CJK `LIKE` fallback, UTF-8 safe contextual snippets. |
| `bitefoundry-mcp` | Bounded 8 MiB stdio JSON-RPC 2.0 loop, protocol negotiation, `LazyMcpHandler`, `--read-only` policy, literal `confirm: true` gate, UTF-8 output truncation. |
| `bitefoundry-serve` | Loopback-first Axum `0.8` hardening on `127.0.0.1:8794` — DNS-rebinding `Host` guard, `Sec-Fetch-Site` / `Origin` CSRF guard, constant-time 64-hex Bearer token auth. |
| `bitefoundry-theme` | `linear-dark` / `linear-light` semantic presets (`#5E6AD2` Linear indigo) and live Theme Picker (`t`). |
| `bitefoundry-tui-mouse` | `HitMap`, divider/scrollbar drags, text selection + OSC52 copy, Day-1 native Kanban/sidebar drag-and-drop. |
| `bitefoundry-tui-chrome` | `SafeCursorBackend`, 0% idle `EventReader`, `FramePacer`, `ActionRegistry` + `which-key`, `Ctrl+K` `PaletteState`, confirm/help/context/list modals. |
| `bitefoundry-media` | Issue attachment image decoding & `pixel_layer` reconciler (`PixelLayerTracker`, `flush_kitty_cleanup_if_used`). |
| `bitefoundry-html` | Markdown issue/comment `rich_ast` parsing and interactive HTML preview. |
| `bitefoundry-tui-preview` | Interactive HTML/Markdown reader (`H`) with raw source copy (`y`). |

## Core Architecture

### 1. Authentication & Header Rule (`src/auth/`)

Linear enforces a strict `Authorization` header convention:

- **Personal API Key (`lin_api_...`)**: sent raw as `Authorization: lin_api_...` (prepending `Bearer ` causes HTTP `401`).
- **OAuth 2.0 Access Token**: sent as `Authorization: Bearer <token>`.

Resolution precedence:
1. Explicit override / `LINEAR_API_KEY`
2. `ExternalTokenBroker` (`LINEAR_ACCESS_TOKEN`, `LINEAR_TOKEN_FILE`, `LINEAR_TOKEN_REFRESH_CMD`)
3. `KeyringTokenStore` uses the OS keyring (`bitefoundry-linear`) and automatically falls back to `credentials.json` in the config directory when the keyring is unavailable or disabled. On Linux the default is `~/.config/linear/credentials.json`. The file uses mode `0600` on Unix. `linear doctor` shows the active store.

Non-TTY and `--json` invocations never open a browser or block on stdin prompts; missing credentials fail fast with canonical error code `"not_authenticated"` (`JsonErrorEnvelope` on `stdout`, exit code `1`).

### 2. GraphQL Client & 2-Lane Delta Sync (`src/linear/`, `src/sync/`, `src/storage/`)

- **Single GraphQL Endpoint**: `POST https://api.linear.app/graphql` (overridable via `LINEAR_API_URL` or `config.toml`).
- **Rate-Limit Telemetry**: Captures `X-RateLimit-Requests-Limit`, `X-RateLimit-Requests-Remaining`, `X-RateLimit-Requests-Reset`, `X-RateLimit-Complexity-Limit`, and `X-RateLimit-Complexity-Remaining` on every response.
- **Lane 1 (Bootstrap)**: Fetches `teams`, `workflowStates`, `cycles`, `projects`, `issueLabels`, and `users` and commits them transactionally into SQLite.
- **Lane 2 (Incremental Delta)**: Paginates `issues(filter: { updatedAt: { gte: $cursor } }, orderBy: updatedAt, first: 100, after: $after)` and advances the persisted `issues_updated_at` watermark monotonically.
- **Realtime WebSocket Subscriptions** use `graphql-transport-ws` to apply issue, comment, inbox, project, document, and cycle events to SQLite and refresh the TUI. After reconnecting, a delta sync catches up on missed changes.
- **SQLite Schema v12** stores sub-issue order, SLA timestamps and type, attachment metadata, issue-linked documents, and workspace and viewer view preferences. The migration resets the issue and document sync cursors to backfill the new fields.
- **Offline FTS5 Search**: Indexes `identifier`, `title`, `description`, aggregated `comments_text`, and `labels_text`. Exact case-insensitive identifier matches (`eng-12` → `ENG-12`) rank first, followed by BM25 FTS5 matches and automatic CJK/short-token `LIKE` fallback.

### 3. Unified Domain Service (`src/service/`)

`LinearService` sits beneath CLI (`src/cli/`), local HTTP API (`src/serve/`), and MCP (`src/mcp/`):
- Resolves human-friendly keys/names (team key, state name/type, cycle number/`"active"`, project name, user display name/email, label names) case-insensitively.
- Runs identically in **Live** mode (GraphQL + persistent WAL SQLite) and **`--demo`** mode (deterministic 20-issue in-memory SQLite fixture with full CRUD support and zero network/keychain I/O).

### 4. Security Model

- `#![forbid(unsafe_code)]` and `#![cfg_attr(not(test), deny(clippy::unwrap_used))]` crate-wide.
- **HTTP (`127.0.0.1:8794`)** continues to serve the existing route set with loopback bind by default, an auto-generated 32-byte CSPRNG Bearer token, a DNS-rebinding `Host` check, and rejection of cross-site fetches and foreign origins. Non-loopback binds require a token.
- **MCP** uses an 8 MiB RPC line cap, strict `"additionalProperties": false` input object schemas, and lazy initialization. `--read-only` lists 31 tools and hides and blocks all 30 write tools. The six destructive tools require literal `confirm: true`.
- **CLI Destructive Guard**: `linear issues archive <ID>` refuses to run without `--confirm`.

### 5. 60fps TUI Architecture & Keybindings (`src/tui/`, `src/ui/`)

- **3-Pane Layout**: Left Rail (`My Issues`, `Triage`, `Active Cycle`, Teams, Projects, `All Issues`) · Center (`1` List ↔ `2` Kanban Board) · Right Inspector (Markdown via `rich_ast`, `FrameLruCache` + `SegmentedLineStream`, sub-issues, comments, metadata).
- **Linear-Native Keybindings**: `c` create issue · `s` state · `p` priority · `a` assignee · `l` label · `Shift+C` cycle · `Shift+P` project · `m` comment · `Shift+M` comment reply/edit/delete/react · `Shift+S` sub-issue · `Shift+R` relations · `Shift+D` due date · `Shift+E` estimate · `Shift+A` attachments · `v` open the first web image in the issue description or its first web attachment · `+` react · `y b` branch name · `Space` multi-select (`Ctrl+A` all, `Esc` clear; status/priority/assignee/cycle/project/label/due/estimate/archive then apply to every marked issue) · saved Linear views in the rail (`SAVED VIEWS`, fetched when selected) · `g p` Projects view (health, progress, milestones, status updates; `u` posts an update) · `g d` Documents view (Markdown reader; `e` edits the document in `$EDITOR`) · `g n` Initiatives view (health, status, grouped projects) · `g v` cycle switcher (`[` / `]` previous / next cycle of the team) · `f` filter (status/priority/assignee/label; any value within a property, all across properties) · `o` sort · `Shift+O` group list · `Shift+F` reset view · `Ctrl+K` command palette · `/` instant offline search · `e` `$EDITOR` · `z` pane zoom · `J`/`K` preview scroll · `Shift+Y` archive confirm · `t` theme picker · `?` help · `q`/`Ctrl+C` quit.
- **Native Drag-and-Drop**: Drag Kanban cards across state columns or issue rows onto sidebar Cycles/Projects/Triage/My Issues with 0ms optimistic UI updates and clean rollback on error.
- **0.0% Idle CPU & DSR Resilience**: Uses `open_resilient_terminal` (`SafeCursorBackend`) and `next_loop_deadline` returning `None` when idle or unauthenticated.
