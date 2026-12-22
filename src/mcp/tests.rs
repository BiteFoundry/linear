use bitefoundry_mcp::INVALID_REQUEST;
use serde_json::{json, Value};
use tokio::io::BufReader;

use super::*;

pub(super) async fn rpc(handler: &dyn McpHandler, cfg: &McpServerConfig, req: Value) -> Value {
    let line = serde_json::to_string(&req).unwrap();
    let resp = handle_json_line(&line, cfg, handler)
        .await
        .expect("expected RPC response");
    serde_json::from_str(&resp).unwrap()
}

#[test]
fn every_tool_documents_its_parameters() {
    let tools = catalog::tool_defs();
    assert_eq!(tools.len(), 61);
    for tool in tools {
        for (key, param) in tool.input_schema["properties"].as_object().unwrap() {
            assert!(
                param["description"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty()),
                "{}.{key}",
                tool.name
            );
        }
    }
}

#[test]
fn catalog_has_exact_61_tools_strict_schemas_and_annotations() {
    let defs = catalog::tool_defs();
    assert_eq!(defs.len(), 61);

    let read_only_count = defs.iter().filter(|d| d.is_read_only()).count();
    let write_count = defs.iter().filter(|d| !d.is_read_only()).count();
    assert_eq!(read_only_count, 31);
    assert_eq!(write_count, 30);

    let json_catalog = tool_catalog();
    assert_eq!(json_catalog.len(), 61);
    assert_eq!(read_only_tool_catalog().len(), 31);

    for def in &json_catalog {
        let name = def["name"].as_str().expect("tool name");
        let ann = def["annotations"]
            .as_object()
            .unwrap_or_else(|| panic!("tool '{name}' missing annotations"));
        assert!(
            ann.get("title")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty()),
            "tool '{name}' missing title"
        );
        assert!(ann.get("readOnlyHint").and_then(Value::as_bool).is_some());
        assert!(ann
            .get("destructiveHint")
            .and_then(Value::as_bool)
            .is_some());
        assert!(ann.get("idempotentHint").and_then(Value::as_bool).is_some());
        assert!(ann.get("openWorldHint").and_then(Value::as_bool).is_some());
        validate_schema_additional_properties(&def["inputSchema"])
            .unwrap_or_else(|e| panic!("tool '{name}' schema failed check: {e}"));
    }

    // Exactly the tools that remove something are destructive and need `confirm: true`.
    let gated: Vec<&str> = defs
        .iter()
        .filter(|d| d.requires_confirm)
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(
        gated,
        [
            "archive_issue",
            "unlink_issues",
            "archive_notification",
            "delete_issue",
            "archive_all_notifications",
            "delete_milestone",
        ]
    );
    for def in &defs {
        assert_eq!(
            def.annotations.destructive_hint, def.requires_confirm,
            "tool '{}' must be destructive exactly when it needs confirm",
            def.name
        );
    }
}

#[tokio::test]
async fn lazy_init_defers_backend_until_first_permitted_tool_call() {
    let cfg = server_config(McpRunOptions {
        demo: true,
        read_only: false,
        ..Default::default()
    });
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    assert!(!handler.is_initialized());

    // initialize (protocol version negotiation)
    let init_latest = rpc(
        &handler,
        &cfg,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
    )
    .await;
    assert_eq!(
        init_latest["result"]["protocolVersion"],
        json!(LATEST_PROTOCOL_VERSION)
    );
    assert_eq!(
        init_latest["result"]["serverInfo"]["name"],
        json!("@bitefoundry/linear")
    );
    assert!(!handler.is_initialized());

    let init_2024 = rpc(
        &handler,
        &cfg,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }),
    )
    .await;
    assert_eq!(init_2024["result"]["protocolVersion"], json!("2024-11-05"));
    assert!(!handler.is_initialized());

    // ping & tools/list never initialize backend
    let ping = rpc(
        &handler,
        &cfg,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }),
    )
    .await;
    assert_eq!(ping["result"], json!({}));
    assert!(!handler.is_initialized());

    let list = rpc(
        &handler,
        &cfg,
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }),
    )
    .await;
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 61);
    assert!(!handler.is_initialized());

    // Rejected archive_issue without confirm:true STILL does not initialize backend
    let rejected = rpc(
        &handler,
        &cfg,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "archive_issue", "arguments": { "issue": "ENG-12", "confirm": false } }
        }),
    )
    .await;
    assert_eq!(rejected["result"]["isError"], json!(true));
    assert!(!handler.is_initialized());

    // First permitted tool call initializes the demo backend lazily
    let whoami = rpc(
        &handler,
        &cfg,
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "whoami", "arguments": {} }
        }),
    )
    .await;
    assert_eq!(whoami["result"]["isError"], json!(false));
    assert_eq!(whoami["result"]["structuredContent"]["demo"], json!(true));
    assert!(handler.is_initialized());
}

#[tokio::test]
async fn read_only_mode_hides_and_blocks_all_8_write_tools() {
    let cfg = server_config(McpRunOptions {
        demo: true,
        read_only: true,
        ..Default::default()
    });
    let handler = build_lazy_handler(AppConfig::default(), None, true);

    let list = rpc(
        &handler,
        &cfg,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 31);
    for t in tools {
        assert_eq!(t["annotations"]["readOnlyHint"], json!(true));
    }

    let write_calls = [
        ("create_issue", json!({ "team": "ENG", "title": "Blocked" })),
        (
            "update_issue",
            json!({ "issue": "ENG-1", "title": "Blocked" }),
        ),
        (
            "transition_issue",
            json!({ "issue": "ENG-1", "state": "Done" }),
        ),
        (
            "assign_issue",
            json!({ "issue": "ENG-1", "assignee": "Alex Kim" }),
        ),
        (
            "move_issue_to_cycle",
            json!({ "issue": "ENG-1", "cycle": "14" }),
        ),
        (
            "move_issue_to_project",
            json!({ "issue": "ENG-1", "project": "Offline SQLite Sync" }),
        ),
        (
            "add_comment",
            json!({ "issue": "ENG-1", "body": "Blocked" }),
        ),
        (
            "archive_issue",
            json!({ "issue": "ENG-1", "confirm": true }),
        ),
    ];

    for (idx, (tool_name, arguments)) in write_calls.into_iter().enumerate() {
        let resp = rpc(
            &handler,
            &cfg,
            json!({
                "jsonrpc": "2.0",
                "id": idx + 10,
                "method": "tools/call",
                "params": { "name": tool_name, "arguments": arguments }
            }),
        )
        .await;
        assert_eq!(
            resp["result"]["isError"],
            json!(true),
            "write tool {tool_name} must be rejected in --read-only mode"
        );
        let msg = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            msg.contains("--read-only"),
            "unexpected error for {tool_name}: {msg}"
        );
    }

    // Never initialized because every write call was rejected before handler execution!
    assert!(!handler.is_initialized());
}

#[tokio::test]
async fn oversized_stdin_frame_rejected_and_recovers_on_next_line() {
    let default_cfg = server_config(McpRunOptions::default());
    assert_eq!(default_cfg.max_line_bytes, MAX_RPC_LINE_BYTES);
    assert_eq!(MAX_RPC_LINE_BYTES, 8 * 1024 * 1024);

    let cfg = default_cfg.with_max_line_bytes(128);
    let handler = build_lazy_handler(AppConfig::default(), None, true);

    let mut input = Vec::new();
    input.extend_from_slice(&vec![b'x'; 512]);
    input.push(b'\n');
    input.extend_from_slice(br#"{"jsonrpc":"2.0","id":77,"method":"ping"}"#);
    input.push(b'\n');

    let mut output = Vec::new();
    run_io(cfg, handler, BufReader::new(input.as_slice()), &mut output)
        .await
        .unwrap();

    let lines: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["error"]["code"], json!(INVALID_REQUEST));
    assert_eq!(lines[1]["id"], json!(77));
    assert_eq!(lines[1]["result"], json!({}));
}

#[tokio::test]
async fn the_v01_tools_execute_cleanly_in_demo_mode_including_confirm_gate() {
    let cfg = server_config(McpRunOptions {
        demo: true,
        read_only: false,
        ..Default::default()
    });
    let handler = build_lazy_handler(AppConfig::default(), None, true);

    // 12 Read-only tools
    for (name, args) in [
        ("whoami", json!({})),
        ("list_teams", json!({})),
        ("list_workflow_states", json!({ "team": "ENG" })),
        ("list_cycles", json!({ "team": "ENG" })),
        ("list_projects", json!({})),
        ("list_labels", json!({ "team": "ENG" })),
        ("list_issues", json!({ "team": "ENG", "limit": 10 })),
        ("list_my_issues", json!({ "limit": 10 })),
        ("list_triage", json!({})),
        ("get_issue", json!({ "issue": "eng-12" })),
        ("search_issues", json!({ "query": "결제 오류" })),
        ("get_rate_limit_status", json!({})),
    ] {
        let resp = rpc(
            &handler,
            &cfg,
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }),
        )
        .await;
        assert_eq!(
            resp["result"]["isError"],
            json!(false),
            "read tool {name} failed: {resp}"
        );
    }

    // 8 Write tools (create -> update -> transition -> assign -> cycle -> project -> comment -> archive)
    let created = rpc(
        &handler,
        &cfg,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "create_issue",
                "arguments": {
                    "team": "ENG",
                    "title": "MCP E2E test issue",
                    "priority": 2,
                    "labels": ["feature"]
                }
            }
        }),
    )
    .await;
    assert_eq!(created["result"]["isError"], json!(false));
    let key = created["result"]["structuredContent"]["issue"]["identifier"]
        .as_str()
        .unwrap()
        .to_string();

    for (name, args) in [
        (
            "update_issue",
            json!({ "issue": key, "title": "MCP E2E updated", "priority": 1 }),
        ),
        (
            "transition_issue",
            json!({ "issue": key, "state": "In Progress" }),
        ),
        (
            "assign_issue",
            json!({ "issue": key, "assignee": "Minji Park" }),
        ),
        (
            "move_issue_to_cycle",
            json!({ "issue": key, "cycle": "active" }),
        ),
        (
            "move_issue_to_project",
            json!({ "issue": key, "project": "AI Agent MCP Suite" }),
        ),
        (
            "add_comment",
            json!({ "issue": key, "body": "Added via MCP tool" }),
        ),
    ] {
        let resp = rpc(
            &handler,
            &cfg,
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            }),
        )
        .await;
        assert_eq!(
            resp["result"]["isError"],
            json!(false),
            "write tool {name} failed: {resp}"
        );
    }

    // archive_issue without confirm:true fails
    for bad_args in [
        json!({ "issue": key }),
        json!({ "issue": key, "confirm": false }),
        json!({ "issue": key, "confirm": "true" }),
    ] {
        let denied = rpc(
            &handler,
            &cfg,
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "archive_issue", "arguments": bad_args }
            }),
        )
        .await;
        assert_eq!(denied["result"]["isError"], json!(true));
    }

    // archive_issue WITH confirm:true succeeds
    let archived = rpc(
        &handler,
        &cfg,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "archive_issue", "arguments": { "issue": key, "confirm": true } }
        }),
    )
    .await;
    assert_eq!(archived["result"]["isError"], json!(false));
    assert_eq!(
        archived["result"]["structuredContent"]["archived"],
        json!(true)
    );
}
