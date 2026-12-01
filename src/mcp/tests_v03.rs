use serde_json::json;

use super::{
    tests::rpc,
    tests_v02::{err, ok},
    *,
};

#[tokio::test]
async fn read_only_lists_22_tools_and_rejects_all_27_writes() {
    let cfg = server_config(McpRunOptions {
        read_only: true,
        ..Default::default()
    });
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let listed = rpc(
        &handler,
        &cfg,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 22);
    for name in ["search_remote", "get_branch_issue"] {
        assert!(tools.iter().any(|tool| tool["name"] == name));
    }

    let defs = catalog::tool_defs();
    assert_eq!(defs.len(), 49);
    for def in defs.iter().filter(|def| !def.is_read_only()) {
        assert!(tools.iter().all(|tool| tool["name"] != def.name));
        let message = err(&handler, &cfg, &def.name, json!({})).await;
        assert!(message.contains("--read-only"), "{}: {message}", def.name);
    }
    assert!(!handler.is_initialized());
}

#[tokio::test]
async fn new_destructive_tools_require_a_literal_true_before_backend_init() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    for (name, args) in [
        ("delete_issue", json!({ "issue": "ENG-1" })),
        ("archive_all_notifications", json!({})),
        ("delete_milestone", json!({ "milestone": "milestone-id" })),
    ] {
        let message = err(&handler, &cfg, name, args.clone()).await;
        assert!(message.contains("confirm"), "{name}: {message}");
        for confirm in [json!(false), json!("true"), json!(1), json!(null)] {
            let mut args = args.clone();
            args["confirm"] = confirm;
            let message = err(&handler, &cfg, name, args).await;
            assert!(message.contains("confirm"), "{name}: {message}");
        }
    }
    assert!(!handler.is_initialized());
}

#[tokio::test]
async fn new_read_tools_work_in_read_only_demo() {
    let cfg = server_config(McpRunOptions {
        read_only: true,
        ..Default::default()
    });
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let branch = ok(
        &handler,
        &cfg,
        "get_branch_issue",
        json!({"branch": "demo/eng-1"}),
    )
    .await;
    assert_eq!(branch["issue"]["identifier"], "ENG-1");

    let results = ok(&handler, &cfg, "search_remote", json!({"query": "sync"})).await;
    for kind in ["issues", "projects", "documents"] {
        assert!(
            !results[kind].as_array().unwrap().is_empty(),
            "{kind}: {results}"
        );
    }
    let results = ok(
        &handler,
        &cfg,
        "search_remote",
        json!({"query": "SQLite", "scope": "projects", "limit": 1}),
    )
    .await;
    assert_eq!(results["projects"].as_array().unwrap().len(), 1);
    assert_eq!(results["issues"], json!([]));
    assert_eq!(results["documents"], json!([]));
    let message = err(
        &handler,
        &cfg,
        "search_remote",
        json!({"query": "SQLite", "scope": "teams"}),
    )
    .await;
    assert!(message.contains("teams"), "{message}");
}

#[tokio::test]
async fn issue_writes_keep_other_labels_and_remote_search_finds_trashed_comment_matches() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let subscribed = ok(&handler, &cfg, "subscribe_issue", json!({"issue": "ENG-1"})).await;
    assert_eq!(subscribed["subscribed"], true);
    assert_eq!(subscribed["issue"]["subscriber_names"], json!(["Alex Kim"]));
    let unsubscribed = ok(
        &handler,
        &cfg,
        "subscribe_issue",
        json!({"issue": "iss-eng-1", "subscribed": false}),
    )
    .await;
    assert_eq!(unsubscribed["subscribed"], false);
    assert_eq!(unsubscribed["issue"]["subscriber_ids"], json!([]));

    let added = ok(
        &handler,
        &cfg,
        "add_issue_label",
        json!({"issue": "ENG-1", "label": "perf"}),
    )
    .await;
    let labels = added["issue"]["label_names"].as_array().unwrap();
    assert_eq!(labels.len(), 3);
    for name in ["security", "bug", "perf"] {
        assert!(labels.contains(&json!(name)));
    }
    let removed = ok(
        &handler,
        &cfg,
        "remove_issue_label",
        json!({"issue": "ENG-1", "label": "lbl-perf"}),
    )
    .await;
    assert_eq!(
        removed["issue"]["label_names"],
        subscribed["issue"]["label_names"]
    );

    ok(
        &handler,
        &cfg,
        "add_comment",
        json!({"issue": "ENG-1", "body": "memoized pink umbrella"}),
    )
    .await;
    let deleted = ok(
        &handler,
        &cfg,
        "delete_issue",
        json!({"issue": "ENG-1", "confirm": true}),
    )
    .await;
    assert_eq!(deleted["deleted"], true);
    let results = ok(
        &handler,
        &cfg,
        "search_remote",
        json!({"query": "pink umbrella", "scope": "issues"}),
    )
    .await;
    assert_eq!(results["issues"].as_array().unwrap().len(), 1);
    assert_eq!(results["issues"][0]["identifier"], "ENG-1");
    assert_eq!(results["issues"][0]["archived"], true);
}

#[tokio::test]
async fn bulk_inbox_tools_update_the_demo_inbox() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let args = json!({ "include_snoozed": true });
    let before = ok(&handler, &cfg, "list_inbox", args.clone()).await;
    assert!(before["unread"].as_u64().unwrap() > 0);
    ok(&handler, &cfg, "mark_all_notifications_read", json!({})).await;
    let read = ok(&handler, &cfg, "list_inbox", args.clone()).await;
    assert_eq!(read["unread"], 0);
    assert_eq!(read["count"], before["count"]);
    ok(
        &handler,
        &cfg,
        "archive_all_notifications",
        json!({"confirm": true}),
    )
    .await;
    let archived = ok(&handler, &cfg, "list_inbox", args).await;
    assert_eq!(archived["count"], 0);
}

#[tokio::test]
async fn milestone_tools_create_edit_and_delete_a_demo_milestone() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let created = ok(
        &handler,
        &cfg,
        "create_milestone",
        json!({
            "project": "Offline SQLite Sync", "name": "MCP milestone",
            "target_date": "2027-01-15", "description": "First draft",
        }),
    )
    .await;
    let milestone = &created["milestone"];
    let id = milestone["id"].as_str().unwrap();
    assert_eq!(milestone["project_id"], "proj-sqlite");
    assert_eq!(milestone["name"], "MCP milestone");
    assert_eq!(milestone["target_date"], "2027-01-15");
    assert_eq!(milestone["description"], "First draft");

    let updated = ok(
        &handler,
        &cfg,
        "update_milestone",
        json!({
            "milestone": id, "name": "Release", "target_date": "none", "description": "Final draft",
        }),
    )
    .await;
    assert_eq!(updated["milestone"]["name"], "Release");
    assert!(updated["milestone"]["target_date"].is_null());
    assert_eq!(updated["milestone"]["description"], "Final draft");

    let project = json!({"project": "proj-sqlite"});
    let before = ok(&handler, &cfg, "get_project", project.clone()).await;
    assert!(before["milestones"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["id"] == id));
    ok(
        &handler,
        &cfg,
        "delete_milestone",
        json!({ "milestone": id, "confirm": true }),
    )
    .await;
    let after = ok(&handler, &cfg, "get_project", project).await;
    assert!(after["milestones"]
        .as_array()
        .unwrap()
        .iter()
        .all(|m| m["id"] != id));
}
