# linear (`@bitefoundry/linear`)

Fast, single-binary Rust terminal client & AI agent toolkit for [Linear](https://linear.app) — Issues, Cycles, Projects, Triage, Offline SQLite FTS5 search, local HTTP API (`:8794`), and MCP server.

## Quick Start

```sh
# Explore immediately with zero login using the built-in demo workspace
linear demo --json

# Check environment, TLS trust store, and credentials
linear doctor

# Verify current Linear identity (requires LINEAR_API_KEY or saved login)
linear whoami
```

## Authentication

- **Personal API Key (`lin_api_...`)**: set `LINEAR_API_KEY=lin_api_...` (sent as raw `Authorization: lin_api_...` without `Bearer ` prefix per Linear API rules) or store in the OS keyring.
- **OAuth 2.0 Bearer Token**: set `LINEAR_ACCESS_TOKEN`, `LINEAR_TOKEN_FILE`, or `LINEAR_TOKEN_REFRESH_CMD` (sent as `Authorization: Bearer <token>`).

## License

MIT — Copyright (c) 2026 BiteFoundry.
