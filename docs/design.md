# `BiteFoundry/linear` Architecture & Design

## Overview

`BiteFoundry/linear` is a single-binary Rust terminal client and AI agent toolkit for Linear built directly on the **BiteFoundry 11-Crate Starter Pack**, delivering CLI, local HTTP JSON API (`127.0.0.1:8794`), 20 safe stdio MCP tools, offline SQLite WAL + FTS5 search, 2-lane delta sync, single-instance IPC daemon, and a 60fps List/Kanban TUI (Wave L-3).

## BiteFoundry Starter Pack Mapping

| Crate | Role in `BiteFoundry/linear` |
| :--- | :--- |
| `bitefoundry-runtime` | Corporate TLS extra-CA trust (`LINEAR_EXTRA_CA_PEM`), adaptive Tokio runtime, `JsonErrorEnvelope`, 429 exponential backoff + circuit breaker, single-instance IPC daemon, SHA-256 self-updater. |
| `bitefoundry-auth` | OS keyring (`bitefoundry-linear`) with 800ms D-Bus hang guard & `0600` atomic fallback, `LINEAR_*` external token broker, OAuth 2.0 PKCE loopback login. |
| `bitefoundry-sqlite` | 4-reader WAL `SqlitePool`, migrations, trigram → unicode61 FTS5 tokenizer selection, CJK `LIKE` fallback, UTF-8 safe contextual snippets. |
| `bitefoundry-mcp` | Bounded 8 MiB stdio JSON-RPC 2.0 loop, protocol negotiation, `LazyMcpHandler`, `--read-only` policy, literal `confirm: true` gate, UTF-8 output truncation. |
| `bitefoundry-serve` | Loopback-first Axum `0.8` hardening on `127.0.0.1:8794` — DNS-rebinding `Host` guard, `Sec-Fetch-Site` / `Origin` CSRF guard, constant-time 64-hex Bearer token auth. |
| `bitefoundry-theme` *(L-3)* | `linear-dark` / `linear-light` semantic presets and theme picker. |
| `bitefoundry-tui-mouse` *(L-3)* | `HitMap`, divider/scrollbar drags, text selection + OSC52 copy, native Kanban/sidebar drag-and-drop. |
| `bitefoundry-tui-chrome` *(L-3)* | `SafeCursorBackend`, 0% idle `EventReader`, `FramePacer`, `ActionRegistry` + `which-key`, `Ctrl+K` `PaletteState`, confirm/help/context modals. |
| `bitefoundry-media` *(L-3)* | Issue attachment image decoding & pixel-layer reconciler. |
| `bitefoundry-html` *(L-3)* | Markdown issue/comment AST parsing and HTML preview. |
| `bitefoundry-tui-preview` *(L-3)* | Interactive image and HTML preview modals. |

## Core Architecture

### 1. Authentication & Header Rule (`src/auth/`)

Linear enforces a strict `Authorization` header convention:

- **Personal API Key (`lin_api_...`)**: sent raw as `Authorization: lin_api_...` (prepending `Bearer ` causes HTTP `401`).
- **OAuth 2.0 Access Token**: sent as `Authorization: Bearer <token>`.

Resolution precedence:
1. Explicit override / `LINEAR_API_KEY`
2. `ExternalTokenBroker` (`LINEAR_ACCESS_TOKEN`, `LINEAR_TOKEN_FILE`, `LINEAR_TOKEN_REFRESH_CMD`)
3. `KeyringTokenStore` (`bitefoundry-linear` service + `0600` atomic fallback)

Non-TTY and `--json` invocations never open a browser or block on stdin prompts; missing credentials fail fast with canonical error code `"not_authenticated"` (`JsonErrorEnvelope` on `stdout`, exit code `1`).

### 2. GraphQL Client & 2-Lane Delta Sync (`src/linear/`, `src/sync/`, `src/storage/`)

- **Single GraphQL Endpoint**: `POST https://api.linear.app/graphql` (overridable via `LINEAR_API_URL` or `config.toml`).
- **Rate-Limit Telemetry**: Captures `X-RateLimit-Requests-Limit`, `X-RateLimit-Requests-Remaining`, `X-RateLimit-Requests-Reset`, `X-RateLimit-Complexity-Limit`, and `X-RateLimit-Complexity-Remaining` on every response.
- **Lane 1 (Bootstrap)**: Fetches `teams`, `workflowStates`, `cycles`, `projects`, `issueLabels`, and `users` and commits them transactionally into SQLite.
- **Lane 2 (Incremental Delta)**: Paginates `issues(filter: { updatedAt: { gte: $cursor } }, orderBy: updatedAt, first: 100, after: $after)` and advances the persisted `issues_updated_at` watermark monotonically.
- **Offline FTS5 Search**: Indexes `identifier`, `title`, `description`, aggregated `comments_text`, and `labels_text`. Exact case-insensitive identifier matches (`eng-12` → `ENG-12`) rank first, followed by BM25 FTS5 matches and automatic CJK/short-token `LIKE` fallback.

### 3. Unified Domain Service (`src/service/`)

`LinearService` sits beneath CLI (`src/cli/`), local HTTP API (`src/serve/`), and MCP (`src/mcp/`):
- Resolves human-friendly keys/names (team key, state name/type, cycle number/`"active"`, project name, user display name/email, label names) case-insensitively.
- Runs identically in **Live** mode (GraphQL + persistent WAL SQLite) and **`--demo`** mode (deterministic 20-issue in-memory SQLite fixture with full CRUD support and zero network/keychain I/O).

### 4. Security Model

- `#![forbid(unsafe_code)]` and `#![cfg_attr(not(test), deny(clippy::unwrap_used))]` crate-wide.
- **HTTP (`127.0.0.1:8794`)**: Loopback bind by default, auto-generated 32-byte CSPRNG Bearer token, non-loopback keyless bind forbidden, DNS-rebinding `Host` check, `Sec-Fetch-Site: cross-site` & foreign `Origin` rejection.
- **MCP**: 8 MiB max RPC line cap, strict `"additionalProperties": false` schemas, lazy init, `--read-only` hiding & blocking all 8 write tools, literal `confirm: true` gate for `archive_issue`.
- **CLI Destructive Guard**: `linear issues archive <ID>` refuses to run without `--confirm`.

### 5. Planned TUI UX & Keybindings (Wave L-3)

- **3-Pane Layout**: Left Rail (`My Issues`, `Triage`, `Active Cycle`, Teams, Projects) · Center (`1` List ↔ `2` Kanban Board) · Right Inspector (Markdown, sub-issues, comments, metadata).
- **Linear-Native Keybindings**: `c` create issue · `s` state · `p` priority · `a` assignee · `l` label · `Shift+C` cycle · `Shift+P` project · `Ctrl+K` command palette · `/` instant offline FTS5 search · `e` `$EDITOR` · `z` pane zoom · `J`/`K` preview scroll · `Shift+Y` archive confirm · `q`/`Ctrl+C` quit.
- **Native Drag-and-Drop**: Drag Kanban cards across state columns or issue rows onto sidebar Cycles/Projects/Triage with 0ms optimistic UI updates and clean rollback on error.
