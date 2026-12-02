//! The 18 MCP tools added in v0.2.0, exercised end to end against the demo workspace.

use serde_json::{json, Value};

use super::{tests::rpc, *};

pub(super) async fn call(
    handler: &dyn McpHandler,
    cfg: &McpServerConfig,
    name: &str,
    args: Value,
) -> Value {
    let resp = rpc(
        handler,
        cfg,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        }),
    )
    .await;
    resp["result"].clone()
}

pub(super) async fn ok(
    handler: &dyn McpHandler,
    cfg: &McpServerConfig,
    name: &str,
    args: Value,
) -> Value {
    let result = call(handler, cfg, name, args).await;
    assert_eq!(result["isError"], json!(false), "{name} failed: {result}");
    result["structuredContent"].clone()
}

pub(super) async fn err(
    handler: &dyn McpHandler,
    cfg: &McpServerConfig,
    name: &str,
    args: Value,
) -> String {
    let result = call(handler, cfg, name, args).await;
    assert_eq!(
        result["isError"],
        json!(true),
        "{name} should fail: {result}"
    );
    result["content"][0]["text"].as_str().unwrap().to_string()
}

fn demo() -> (McpServerConfig, impl McpHandler) {
    let cfg = server_config(McpRunOptions {
        demo: true,
        read_only: false,
        ..Default::default()
    });
    (cfg, build_lazy_handler(AppConfig::default(), None, true))
}

#[tokio::test]
async fn the_8_new_read_tools_answer_from_the_demo_workspace() {
    let (cfg, handler) = demo();
    let h: &dyn McpHandler = &handler;

    let inbox = ok(h, &cfg, "list_inbox", json!({})).await;
    let total = inbox["count"].as_u64().unwrap();
    let unread = inbox["unread"].as_u64().unwrap();
    assert!(unread > 0 && unread <= total, "{inbox}");
    let only_unread = ok(h, &cfg, "list_inbox", json!({ "unread": true })).await;
    assert_eq!(only_unread["count"], json!(unread));

    let project = ok(
        h,
        &cfg,
        "get_project",
        json!({ "project": "Offline SQLite Sync" }),
    )
    .await;
    assert_eq!(project["project"]["id"], json!("proj-sqlite"));
    assert!(project["milestones"].is_array() && project["updates"].is_array());

    let docs = ok(h, &cfg, "list_documents", json!({})).await;
    assert!(docs["count"].as_u64().unwrap() >= 1);
    let of_project = ok(
        h,
        &cfg,
        "list_documents",
        json!({ "project": "proj-sqlite" }),
    )
    .await;
    assert_eq!(of_project["count"], json!(1));
    let doc_id = of_project["documents"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let doc = ok(h, &cfg, "get_document", json!({ "document": doc_id })).await;
    assert!(doc["document"]["content"]
        .as_str()
        .is_some_and(|c| !c.is_empty()));

    let hits = ok(
        h,
        &cfg,
        "search_documents",
        json!({ "query": "온보딩", "limit": 5 }),
    )
    .await;
    assert!(hits["count"].as_u64().unwrap() >= 1, "{hits}");

    let initiatives = ok(h, &cfg, "list_initiatives", json!({})).await;
    assert!(initiatives["count"].as_u64().unwrap() >= 1);

    let views = ok(h, &cfg, "list_custom_views", json!({})).await;
    let view_id = views["views"][0]["id"].as_str().unwrap().to_string();
    for args in [
        json!({ "view": view_id }),
        json!({ "view": view_id, "refresh": true }),
    ] {
        let issues = ok(h, &cfg, "get_view_issues", args).await;
        assert!(issues["issues"].is_array());
    }

    // get_issue now carries the inspector extras.
    let issue = ok(
        h,
        &cfg,
        "get_issue",
        json!({ "issue": "ENG-1", "refresh": true }),
    )
    .await;
    assert_eq!(issue["relations"][0]["id"], json!("rel-1"));
    assert_eq!(issue["attachments"].as_array().unwrap().len(), 2);
    assert!(!issue["reactions"].as_array().unwrap().is_empty());

    // Strict arguments: unknown keys and wrong types are rejected, not ignored.
    let msg = err(h, &cfg, "list_inbox", json!({ "unraed": true })).await;
    assert!(msg.contains("unraed"), "{msg}");
    err(
        h,
        &cfg,
        "search_documents",
        json!({ "query": "x", "limit": 0 }),
    )
    .await;
    err(
        h,
        &cfg,
        "get_project",
        json!({ "project": "no such project" }),
    )
    .await;
}

#[tokio::test]
async fn extra_issue_write_tools_change_the_demo_workspace() {
    let (cfg, handler) = demo();
    let h: &dyn McpHandler = &handler;

    // update_issues: one change over several issues; an empty patch is refused.
    let updated = ok(
        h,
        &cfg,
        "update_issues",
        json!({ "issues": ["ENG-3", "ENG-4"], "priority": 1, "due_date": "2027-01-15" }),
    )
    .await;
    assert_eq!(updated["count"], json!(2));
    for issue in updated["issues"].as_array().unwrap() {
        assert_eq!(issue["priority"], json!(1));
        assert_eq!(issue["due_date"], json!("2027-01-15"));
    }
    let msg = err(h, &cfg, "update_issues", json!({ "issues": ["ENG-3"] })).await;
    assert!(msg.contains("at least one field"), "{msg}");

    // update_issue / create_issue accept due_date too; "none" clears it.
    let cleared = ok(
        h,
        &cfg,
        "update_issue",
        json!({ "issue": "ENG-3", "due_date": "none" }),
    )
    .await;
    assert_eq!(cleared["issue"]["due_date"], Value::Null);
    let sub = ok(
        h,
        &cfg,
        "create_issue",
        json!({ "team": "ENG", "title": "MCP sub-issue", "parent": "ENG-3", "due_date": "2027-02-01" }),
    )
    .await;
    assert_eq!(sub["issue"]["due_date"], json!("2027-02-01"));
    let sub_key = sub["issue"]["identifier"].as_str().unwrap().to_string();

    // archive -> unarchive round trip.
    ok(
        h,
        &cfg,
        "archive_issue",
        json!({ "issue": sub_key, "confirm": true }),
    )
    .await;
    let restored = ok(h, &cfg, "unarchive_issue", json!({ "issue": sub_key })).await;
    assert_eq!(restored["archived"], json!(false));

    // link -> visible on get_issue -> unlink (confirm gated).
    let linked = ok(
        h,
        &cfg,
        "link_issues",
        json!({ "issue": "ENG-3", "other": "ENG-4", "kind": "blocked_by" }),
    )
    .await;
    let relation_id = linked["relation"]["id"].as_str().unwrap().to_string();
    let msg = err(
        h,
        &cfg,
        "link_issues",
        json!({ "issue": "ENG-3", "other": "ENG-4", "kind": "cousin" }),
    )
    .await;
    assert!(msg.contains("cousin"), "{msg}");
    for bad in [
        json!({ "relation_id": relation_id }),
        json!({ "relation_id": relation_id, "confirm": false }),
        json!({ "relation_id": relation_id, "confirm": "true" }),
    ] {
        err(h, &cfg, "unlink_issues", bad).await;
    }
    let still = ok(h, &cfg, "get_issue", json!({ "issue": "ENG-3" })).await;
    assert!(
        still["relations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == json!(relation_id)),
        "a refused unlink must leave the relation in place"
    );
    ok(
        h,
        &cfg,
        "unlink_issues",
        json!({ "relation_id": relation_id, "confirm": true }),
    )
    .await;
    let gone = ok(h, &cfg, "get_issue", json!({ "issue": "ENG-3" })).await;
    assert!(gone["relations"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["id"] != json!(relation_id)));

    let attached = ok(
        h,
        &cfg,
        "attach_link",
        json!({ "issue": "ENG-3", "url": "https://example.com/spec", "title": "Spec" }),
    )
    .await;
    assert_eq!(attached["attachment"]["title"], json!("Spec"));
    err(
        h,
        &cfg,
        "attach_link",
        json!({ "issue": "ENG-3", "url": "ftp://example.com/x" }),
    )
    .await;
}

#[tokio::test]
async fn inbox_project_and_document_write_tools_change_the_demo_workspace() {
    let (cfg, handler) = demo();
    let h: &dyn McpHandler = &handler;

    // Notifications: read toggle, then confirm-gated archive.
    let inbox = ok(h, &cfg, "list_inbox", json!({ "unread": true })).await;
    let before = inbox["count"].as_u64().unwrap();
    let ntf = inbox["notifications"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(
        h,
        &cfg,
        "mark_notification_read",
        json!({ "notification": ntf }),
    )
    .await;
    let after = ok(h, &cfg, "list_inbox", json!({ "unread": true })).await;
    assert_eq!(after["count"], json!(before - 1));
    ok(
        h,
        &cfg,
        "mark_notification_read",
        json!({ "notification": ntf, "read": false }),
    )
    .await;
    err(
        h,
        &cfg,
        "archive_notification",
        json!({ "notification": ntf }),
    )
    .await;
    let kept = ok(h, &cfg, "list_inbox", json!({ "unread": true })).await;
    assert_eq!(
        kept["count"],
        json!(before),
        "a refused archive must keep the notification"
    );
    ok(
        h,
        &cfg,
        "archive_notification",
        json!({ "notification": ntf, "confirm": true }),
    )
    .await;
    let archived = ok(h, &cfg, "list_inbox", json!({})).await;
    assert!(archived["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .all(|n| n["id"] != json!(ntf)));

    // Project update with health; the project reports it afterwards.
    let update = ok(
        h,
        &cfg,
        "post_project_update",
        json!({ "project": "proj-sqlite", "body": "Slipping a week.", "health": "at_risk" }),
    )
    .await;
    assert_eq!(update["update"]["body"], json!("Slipping a week."));
    let project = ok(h, &cfg, "get_project", json!({ "project": "proj-sqlite" })).await;
    assert_eq!(project["updates"][0]["body"], json!("Slipping a week."));
    err(
        h,
        &cfg,
        "post_project_update",
        json!({ "project": "proj-sqlite", "body": "  " }),
    )
    .await;
    err(
        h,
        &cfg,
        "post_project_update",
        json!({ "project": "proj-sqlite", "body": "x", "health": "fine" }),
    )
    .await;

    // Documents: create, then update content.
    let created = ok(
        h,
        &cfg,
        "create_document",
        json!({ "title": "MCP notes", "project": "proj-sqlite", "content": "# First" }),
    )
    .await;
    let doc_id = created["document"]["id"].as_str().unwrap().to_string();
    let changed = ok(
        h,
        &cfg,
        "update_document",
        json!({ "document": doc_id, "content": "# Second" }),
    )
    .await;
    assert_eq!(changed["document"]["content"], json!("# Second"));
    assert_eq!(changed["document"]["title"], json!("MCP notes"));
    let msg = err(h, &cfg, "update_document", json!({ "document": doc_id })).await;
    assert!(msg.contains("title or content"), "{msg}");
}

#[tokio::test]
async fn read_only_mode_hides_and_blocks_the_10_new_write_tools() {
    let cfg = server_config(McpRunOptions {
        demo: true,
        read_only: true,
        ..Default::default()
    });
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let h: &dyn McpHandler = &handler;

    for (name, args) in [
        (
            "update_issues",
            json!({ "issues": ["ENG-1"], "priority": 1 }),
        ),
        ("unarchive_issue", json!({ "issue": "ENG-1" })),
        ("link_issues", json!({ "issue": "ENG-1", "other": "ENG-3" })),
        (
            "unlink_issues",
            json!({ "relation_id": "rel-1", "confirm": true }),
        ),
        (
            "attach_link",
            json!({ "issue": "ENG-1", "url": "https://example.com" }),
        ),
        ("mark_notification_read", json!({ "notification": "ntf-1" })),
        (
            "archive_notification",
            json!({ "notification": "ntf-1", "confirm": true }),
        ),
        (
            "post_project_update",
            json!({ "project": "proj-sqlite", "body": "x" }),
        ),
        (
            "create_document",
            json!({ "title": "x", "project": "proj-sqlite" }),
        ),
        ("update_document", json!({ "document": "x", "title": "y" })),
    ] {
        let msg = err(h, &cfg, name, args).await;
        assert!(
            msg.contains("--read-only"),
            "unexpected error for {name}: {msg}"
        );
    }
    assert!(
        !handler.is_initialized(),
        "blocked writes must not open the backend"
    );

    // The 8 new read tools stay available.
    let listed = rpc(
        h,
        &cfg,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for name in [
        "list_inbox",
        "get_project",
        "list_documents",
        "get_document",
        "search_documents",
        "list_initiatives",
        "list_custom_views",
        "get_view_issues",
    ] {
        assert!(
            names.contains(&name),
            "{name} missing from the read-only catalog"
        );
    }
    assert!(!names.contains(&"update_issues"));
}
