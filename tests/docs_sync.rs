//! 1:1 cross-verification tests preventing drift between Rust code, `README.md`,
//! `docs/MCP.md`, `docs/design.md`, `Cargo.toml`, `package.json`, `npm/*/package.json`,
//! and `server.json`.

use std::{collections::BTreeSet, path::PathBuf};

use clap::CommandFactory;
use serde_json::Value;

use linear_cli::{
    auth::oauth::DEFAULT_OAUTH_SCOPES, cli::Cli, config::DEFAULT_HTTP_PORT, mcp,
    serve::DEFAULT_SERVE_PORT,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_doc(rel_path: &str) -> String {
    let path = repo_root().join(rel_path);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()))
}

/// Extracts backticked tokens (`` `name` ``) from 1-based column `col_idx` of every Markdown table
/// row under `heading_prefix` until the next `## ` or `### ` heading.
fn parse_markdown_table_column(
    doc: &str,
    heading_prefix: &str,
    col_idx: usize,
) -> BTreeSet<String> {
    let mut in_section = false;
    let mut names = BTreeSet::new();
    for line in doc.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with(heading_prefix) {
            in_section = true;
            continue;
        }
        if in_section && (trimmed.starts_with("## ") || trimmed.starts_with("### ")) {
            break;
        }
        if !in_section || !trimmed.starts_with('|') {
            continue;
        }
        let Some(cell_raw) = trimmed.split('|').nth(col_idx) else {
            continue;
        };
        let cell = cell_raw.trim();
        if let Some(stripped) = cell.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
            if !stripped.is_empty() {
                names.insert(stripped.to_string());
            }
        }
    }
    names
}

/// Extracts all backticked snake_case tool names from the `### MCP Server` section in `README.md`.
fn parse_readme_mcp_tools(readme: &str) -> BTreeSet<String> {
    let mut in_section = false;
    let mut names = BTreeSet::new();
    for line in readme.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("### MCP Server") {
            in_section = true;
            continue;
        }
        if in_section && (trimmed.starts_with("## ") || trimmed.starts_with("### ")) {
            break;
        }
        if !in_section {
            continue;
        }
        let mut rest = trimmed;
        while let Some(start) = rest.find('`') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('`') else {
                break;
            };
            let token = &after[..end];
            if !token.is_empty()
                && !token.contains(' ')
                && token != "linear"
                && token
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())
            {
                names.insert(token.to_string());
            }
            rest = &after[end + 1..];
        }
    }
    names
}

// ---------------------------------------------------------------------------
// Invariant 1: clap CLI <-> README.md
// ---------------------------------------------------------------------------

#[test]
fn invariant_1_cli_subcommands_and_global_flags_are_documented_in_readme() {
    let readme = read_doc("README.md");
    let mut cmd = Cli::command();
    cmd.build();

    let mut missing_subcommands = Vec::new();
    let mut subcommand_count = 0usize;
    for sub in cmd.get_subcommands() {
        if sub.is_hide_set() {
            continue;
        }
        let name = sub.get_name();
        if name == "help" {
            continue;
        }
        subcommand_count += 1;
        let backticked = format!("`{name}`");
        let invoked = format!("linear {name}");
        if !readme.contains(&backticked) && !readme.contains(&invoked) {
            missing_subcommands.push(name.to_string());
        }
    }
    assert!(
        subcommand_count >= 20,
        "expected >= 20 top-level CLI subcommands, found {subcommand_count}"
    );
    assert!(
        missing_subcommands.is_empty(),
        "CLI subcommands missing from README.md: {missing_subcommands:?}"
    );

    let mut missing_global_flags = Vec::new();
    for arg in cmd.get_arguments() {
        if !arg.is_global_set() || arg.is_hide_set() {
            continue;
        }
        if let Some(long) = arg.get_long() {
            let flag = format!("--{long}");
            if !readme.contains(&flag) {
                missing_global_flags.push(flag);
            }
        }
    }
    assert!(
        missing_global_flags.is_empty(),
        "Global CLI flags missing from README.md: {missing_global_flags:?}"
    );
}

// ---------------------------------------------------------------------------
// Invariant 2: MCP tool catalog (61 tools) <-> docs/MCP.md & README.md
// ---------------------------------------------------------------------------

#[test]
fn invariant_2_mcp_tool_catalog_matches_docs_mcp_and_readme() {
    let mcp_md = read_doc("docs/MCP.md");
    let readme = read_doc("README.md");

    let catalog = mcp::tool_catalog();
    let total = catalog.len();
    let read_only = mcp::read_only_tool_catalog().len();
    let write = total - read_only;
    let destructive = catalog
        .iter()
        .filter(|tool| tool["annotations"]["destructiveHint"] == true)
        .count();
    assert_eq!((total, read_only, write, destructive), (61, 31, 30, 6));
    assert!(mcp_md.contains(&format!(
        "| {total} | {read_only} | {write} | {destructive} |"
    )));

    let rust_tools: BTreeSet<String> = catalog
        .iter()
        .map(|tool| {
            tool.get("name")
                .and_then(Value::as_str)
                .expect("MCP tool definition must have string name")
                .to_string()
        })
        .collect();
    assert_eq!(rust_tools.len(), total, "expected unique MCP tool names");

    let doc_tools = parse_markdown_table_column(&mcp_md, "### Tool Reference", 2);
    assert_eq!(
        rust_tools, doc_tools,
        "MCP tool names drifted between src/mcp and docs/MCP.md"
    );

    assert!(
        mcp_md.contains(&format!("## Available Tools ({total})")),
        "docs/MCP.md missing exact heading `## Available Tools ({total})`"
    );

    let readme_tools = parse_readme_mcp_tools(&readme);
    assert_eq!(
        rust_tools, readme_tools,
        "MCP tool names drifted between src/mcp and README.md"
    );
}

// ---------------------------------------------------------------------------
// Invariant 3: Default HTTP port (8794) consistency across code & docs
// ---------------------------------------------------------------------------

#[test]
fn invariant_3_default_http_port_is_consistent_across_code_and_docs() {
    assert_eq!(DEFAULT_HTTP_PORT, 8794);
    assert_eq!(DEFAULT_SERVE_PORT, DEFAULT_HTTP_PORT);

    let mut cmd = Cli::command();
    cmd.build();
    let serve_cmd = cmd
        .get_subcommands()
        .find(|sc| sc.get_name() == "serve")
        .expect("clap must define `serve` subcommand");
    let port_arg = serve_cmd
        .get_arguments()
        .find(|arg| arg.get_long() == Some("port"))
        .expect("`serve` subcommand must define `--port`");
    let clap_default = port_arg
        .get_default_values()
        .first()
        .and_then(|v| v.to_str())
        .expect("`serve --port` must have a default value");
    assert_eq!(
        clap_default,
        DEFAULT_HTTP_PORT.to_string(),
        "clap `serve --port` default drifted from DEFAULT_HTTP_PORT"
    );

    let expected_loopback = format!("127.0.0.1:{DEFAULT_HTTP_PORT}");
    for rel_path in ["README.md", "docs/MCP.md", "docs/design.md"] {
        let content = read_doc(rel_path);
        assert!(
            content.contains(&expected_loopback),
            "{rel_path} must document default loopback address `{expected_loopback}`"
        );
    }
}

// ---------------------------------------------------------------------------
// Invariant 4: Package versions match across Cargo.toml, package.json, server.json
// ---------------------------------------------------------------------------

#[test]
fn invariant_4_package_versions_match_across_manifests() {
    let cargo_version = env!("CARGO_PKG_VERSION");

    let pkg_json: Value =
        serde_json::from_str(&read_doc("package.json")).expect("parse package.json");
    assert_eq!(
        pkg_json["version"].as_str(),
        Some(cargo_version),
        "package.json version drifted from Cargo.toml"
    );

    let server_json: Value =
        serde_json::from_str(&read_doc("server.json")).expect("parse server.json");
    assert_eq!(
        server_json["version"].as_str(),
        Some(cargo_version),
        "server.json version drifted from Cargo.toml"
    );
    let expected_oci = format!("ghcr.io/bitefoundry/linear:{cargo_version}");
    assert_eq!(
        server_json["packages"][0]["identifier"].as_str(),
        Some(expected_oci.as_str()),
        "server.json OCI package identifier drifted from Cargo.toml version"
    );

    let npm_dir = repo_root().join("npm");
    if npm_dir.exists() {
        for entry in std::fs::read_dir(&npm_dir).expect("read npm/") {
            let entry = entry.expect("dir entry");
            let manifest = entry.path().join("package.json");
            if manifest.exists() {
                let raw = std::fs::read_to_string(&manifest).expect("read platform package.json");
                let parsed: Value = serde_json::from_str(&raw).expect("parse platform json");
                assert_eq!(
                    parsed["version"].as_str(),
                    Some(cargo_version),
                    "{} version drifted from Cargo.toml",
                    manifest.display()
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Invariant 5: HTTP routes <-> docs/MCP.md
// ---------------------------------------------------------------------------

#[test]
fn invariant_5_http_routes_are_documented_in_docs_mcp() {
    let router_src = read_doc("src/serve/mod.rs");
    let documented = parse_markdown_table_column(&read_doc("docs/MCP.md"), "### Endpoints", 2);

    // Every `.route("<path>", ...)` in the router, wherever rustfmt put the path.
    let mut routes: BTreeSet<String> = router_src
        .split(".route(")
        .skip(1)
        .filter_map(|rest| {
            let path = rest.trim_start().strip_prefix('"')?;
            Some(path[..path.find('"')?].to_string())
        })
        .collect();
    // `bitefoundry_serve::mcp_router` adds `POST /mcp` to the same router.
    assert!(
        router_src.contains("mcp_router("),
        "src/serve/mod.rs no longer mounts /mcp"
    );
    routes.insert("/mcp".to_string());
    assert!(
        routes.len() >= 30,
        "expected >= 30 HTTP routes, found {}",
        routes.len()
    );
    assert_eq!(
        routes, documented,
        "HTTP routes drifted between src/serve/mod.rs and the docs/MCP.md endpoint table"
    );
}

#[test]
fn invariant_6_readme_documents_default_oauth_scopes() {
    assert!(read_doc("README.md").contains(DEFAULT_OAUTH_SCOPES));
}

#[test]
fn invariant_7_relative_readme_docs_links_ship_with_npm() {
    let package: Value =
        serde_json::from_str(&read_doc("package.json")).expect("parse package.json");
    let files = package["files"].as_array().expect("package files");
    let readme = read_doc("README.md");
    for target in readme
        .split("](")
        .skip(1)
        .filter(|target| target.starts_with("docs/"))
    {
        let file = target.split([')', '#', '?']).next().expect("link path");
        assert!(
            files.iter().any(|item| item == file),
            "README links to {file}, which is missing from package.json files"
        );
    }
}
