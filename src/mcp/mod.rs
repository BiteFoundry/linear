//! Stdio JSON-RPC 2.0 Model Context Protocol (MCP) server (`linear mcp`, 20 safe tools),
//! powered by [`bitefoundry_mcp`].
//!
//! - **12 Read-Only tools**: `whoami`, `list_teams`, `list_workflow_states`, `list_cycles`,
//!   `list_projects`, `list_labels`, `list_issues`, `list_my_issues`, `list_triage`,
//!   `get_issue`, `search_issues`, `get_rate_limit_status`.
//! - **8 Write tools**: `create_issue`, `update_issue`, `transition_issue`, `assign_issue`,
//!   `move_issue_to_cycle`, `move_issue_to_project`, `add_comment`, `archive_issue`
//!   (`confirm: true`).
//! - Lazy backend initialization via [`LazyMcpHandler`] ensures `initialize`, `ping`, `tools/list`,
//!   and policy rejections never touch keychain, SQLite, or the network.

pub mod catalog;
pub mod read;
pub mod write;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use anyhow::Result;
pub use bitefoundry_mcp::{
    handle_json_line, run_io, run_stdio, validate_schema_additional_properties, Args, BoxFuture,
    LazyMcpHandler, McpError, McpHandler, McpServerConfig, McpToolDef, ReadOnlyPolicy,
    ToolAnnotations, ToolCallOutput, DEFAULT_MAX_OUTPUT_CHARS, LATEST_PROTOCOL_VERSION,
    MAX_RPC_LINE_BYTES,
};
use serde_json::Value;

use crate::{config::AppConfig, service::LinearService};

const SERVER_NAME: &str = "@bitefoundry/linear";
const SERVER_INSTRUCTIONS: &str = "Linear issue, cycle, project, triage, and offline SQLite FTS5 search tools. Pass issue identifiers like ENG-12 (case-insensitive) or UUIDs. Destructive tool archive_issue requires literal confirm: true.";

/// Runtime options for `linear mcp`.
#[derive(Debug, Clone, Copy)]
pub struct McpRunOptions {
    pub demo: bool,
    pub read_only: bool,
    pub max_output_chars: usize,
}

impl Default for McpRunOptions {
    fn default() -> Self {
        Self {
            demo: false,
            read_only: false,
            max_output_chars: DEFAULT_MAX_OUTPUT_CHARS,
        }
    }
}

/// Returns the JSON tool catalog exposed by MCP `tools/list` (verified by `tests/docs_sync.rs`).
pub fn tool_catalog() -> Vec<Value> {
    bitefoundry_mcp::tool_catalog(&catalog::tool_defs(), false)
}

/// Returns the JSON tool catalog filtered for `--read-only` mode (12 read-only tools).
pub fn read_only_tool_catalog() -> Vec<Value> {
    bitefoundry_mcp::tool_catalog(&catalog::tool_defs(), true)
}

/// Builds the [`McpServerConfig`] for `linear mcp`.
pub fn server_config(opts: McpRunOptions) -> McpServerConfig {
    McpServerConfig::new(SERVER_NAME, env!("CARGO_PKG_VERSION"))
        .with_instructions(SERVER_INSTRUCTIONS)
        .with_read_only(opts.read_only)
        .with_read_only_policy(ReadOnlyPolicy::HideFromListAndReject)
        .with_max_output_chars(opts.max_output_chars)
}

/// Ready-to-dispatch MCP handler wrapping an initialized [`LinearService`].
pub struct LinearMcpHandler {
    service: LinearService,
    tools: Vec<McpToolDef>,
}

impl LinearMcpHandler {
    pub fn new(service: LinearService) -> Self {
        Self {
            service,
            tools: catalog::tool_defs(),
        }
    }
}

impl McpHandler for LinearMcpHandler {
    fn tools(&self) -> &[McpToolDef] {
        &self.tools
    }

    fn call_tool<'a>(
        &'a self,
        name: &'a str,
        args_val: Value,
    ) -> BoxFuture<'a, Result<ToolCallOutput, McpError>> {
        Box::pin(async move {
            let args = Args::new(&args_val)?;
            let outcome = if let Some(res) =
                read::dispatch_read_tool(&self.service, name, &args).await
            {
                res
            } else if let Some(res) = write::dispatch_write_tool(&self.service, name, &args).await {
                res
            } else {
                return Err(McpError::unknown_tool(name));
            };

            match outcome {
                Ok(payload) => ToolCallOutput::json_structured(&payload),
                Err(err) => Ok(ToolCallOutput::error(err.to_string())),
            }
        })
    }
}

/// Builds a [`LazyMcpHandler`] that defers `LinearService` creation (demo fixture or live SQLite
/// + auth client) until the first permitted `tools/call`.
pub fn build_lazy_handler(
    cfg: AppConfig,
    config_dir_override: Option<PathBuf>,
    demo: bool,
) -> LazyMcpHandler<LinearMcpHandler> {
    LazyMcpHandler::new(catalog::tool_defs(), move || {
        let service = if demo {
            LinearService::demo()
        } else {
            LinearService::live(cfg.clone(), config_dir_override.as_deref())
        }
        .map_err(|e| McpError::internal(format!("{e:#}")))?;
        Ok(LinearMcpHandler::new(service))
    })
}

/// Runs the bounded stdio JSON-RPC 2.0 MCP server with lazy backend initialization.
pub async fn run_stdio_lazy(
    cfg: AppConfig,
    config_dir_override: Option<PathBuf>,
    opts: McpRunOptions,
) -> Result<()> {
    let handler = build_lazy_handler(cfg, config_dir_override, opts.demo);
    run_stdio(server_config(opts), handler).await?;
    Ok(())
}
