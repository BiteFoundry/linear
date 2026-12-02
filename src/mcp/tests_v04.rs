use std::collections::BTreeSet;

use serde_json::json;

use super::{
    tests_v02::{call, err, ok},
    *,
};

#[tokio::test]
async fn issue_lists_use_compact_summaries_and_issue_detail_keeps_description() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let expected = BTreeSet::from([
        "id",
        "identifier",
        "title",
        "state_name",
        "state_type",
        "priority",
        "team_key",
        "assignee_name",
        "project_name",
        "cycle_name",
        "label_names",
        "due_date",
        "updated_at",
        "url",
    ]);
    for name in ["list_issues", "list_my_issues", "list_triage"] {
        let result = call(&handler, &cfg, name, json!({ "limit": 20 })).await;
        assert_eq!(result["isError"], false);
        assert!(result.to_string().chars().count() < 20_000, "{name}");
        let issues = result["structuredContent"]["issues"].as_array().unwrap();
        assert!(!issues.is_empty(), "{name}");
        for issue in issues {
            let keys: BTreeSet<_> = issue
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(keys, expected, "{name}");
        }
    }

    let detail = ok(&handler, &cfg, "get_issue", json!({ "issue": "ENG-1" })).await;
    assert!(detail["issue"]["description"].is_string());
}

#[tokio::test]
async fn created_by_me_filters_issues_by_the_viewer() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let viewer_id = crate::demo::demo_viewer_context().viewer.id;
    let expected: BTreeSet<_> = crate::demo::demo_issues()
        .into_iter()
        .filter(|issue| issue.creator_id.as_ref() == Some(&viewer_id))
        .map(|issue| issue.id)
        .collect();
    assert!(!expected.is_empty());
    assert!(expected.len() < crate::demo::demo_issues().len());
    let payload = ok(
        &handler,
        &cfg,
        "list_issues",
        json!({ "created_by_me": true }),
    )
    .await;
    let actual: BTreeSet<_> = payload["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(actual, expected);
}

#[tokio::test]
async fn transition_error_preserves_code_and_lists_valid_states() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let result = call(
        &handler,
        &cfg,
        "transition_issue",
        json!({ "issue": "ENG-1", "state": "Shipped" }),
    )
    .await;
    assert_eq!(result["isError"], true);
    let error = &result["structuredContent"]["error"];
    assert_eq!(error["code"], "not_found");
    let message = error["message"].as_str().unwrap();
    assert!(message.starts_with("Workflow state not found: Shipped (valid: "));
    for state in [
        "Triage",
        "Backlog",
        "Todo",
        "In Progress",
        "In Review",
        "Done",
        "Canceled",
    ] {
        assert!(message.contains(state), "{message}");
    }
    let invalid = err(&handler, &cfg, "list_issues", json!({ "priority": 5 })).await;
    assert!(invalid.starts_with("invalid params:"), "{invalid}");
}

#[test]
fn curated_catalog_counts_and_create_annotations() {
    let defs = catalog::tool_defs();
    assert_eq!(defs.len(), 59);
    assert_eq!(defs.iter().filter(|tool| tool.is_read_only()).count(), 31);
    assert_eq!(defs.iter().filter(|tool| !tool.is_read_only()).count(), 28);
    assert_eq!(defs.iter().filter(|tool| tool.requires_confirm).count(), 6);

    let tools = tool_catalog();
    for name in ["create_issues", "create_document"] {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        let annotations = &tool["annotations"];
        assert_eq!(annotations["readOnlyHint"], false);
        assert_eq!(annotations["destructiveHint"], false);
        assert_eq!(annotations["idempotentHint"], false);
        assert_eq!(annotations["openWorldHint"], true);
        if name == "create_document" {
            assert_eq!(tool["inputSchema"]["required"], json!(["title"]));
            assert_eq!(
                tool["inputSchema"]["oneOf"],
                json!([
                    { "required": ["project"] }, { "required": ["issue"] }
                ])
            );
        }
    }
}

#[tokio::test]
async fn read_only_demo_rejects_new_writes_and_runs_all_new_reads() {
    let cfg = server_config(McpRunOptions {
        demo: true,
        read_only: true,
        ..Default::default()
    });
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    for (name, args) in [
        (
            "create_issues",
            json!({ "issues": [{ "teamId": "team-eng", "title": "Blocked" }] }),
        ),
        (
            "create_document",
            json!({ "title": "Blocked", "issue": "ENG-1" }),
        ),
    ] {
        let message = err(&handler, &cfg, name, args).await;
        assert!(message.contains("--read-only"), "{message}");
    }
    assert!(!handler.is_initialized());

    for (name, args, pointer, expected) in [
        (
            "find_issues_by_url",
            json!({ "url": "https://github.com/bitefoundry-demo/linear/pull/42" }),
            "/issues/0/identifier",
            json!("ENG-1"),
        ),
        (
            "semantic_search",
            json!({ "query": "SQLite", "types": ["project"], "limit": 1 }),
            "/hits/0/result/id",
            json!("proj-sqlite"),
        ),
        (
            "suggest_issue_filter",
            json!({ "prompt": "urgent work", "team": "ENG", "project": "Offline SQLite Sync" }),
            "/filter/project/id/eq",
            json!("proj-sqlite"),
        ),
        (
            "list_agent_sessions",
            json!({ "limit": 1, "include_archived": true }),
            "/sessions/0/slug_id",
            json!("demo-session"),
        ),
        (
            "get_agent_session",
            json!({ "id_or_slug": "demo-session", "activities_limit": 1 }),
            "/session/activities/page_info/hasNextPage",
            json!(true),
        ),
        (
            "list_release_pipelines",
            json!({ "include_archived": true }),
            "/pipelines/0/id",
            json!("demo-pipeline-1"),
        ),
        (
            "list_releases",
            json!({ "pipeline": "demo-pipeline-1" }),
            "/releases/0/id",
            json!("demo-release-1"),
        ),
        (
            "get_release",
            json!({ "id_or_slug": "demo-release" }),
            "/release/issues/nodes/0/identifier",
            json!("ENG-3"),
        ),
        (
            "list_release_notes",
            json!({ "pipeline": "demo-pipeline-1", "release": "demo-release-1", "include_archived": true }),
            "/notes/0/id",
            json!("demo-note-1"),
        ),
    ] {
        let result = ok(&handler, &cfg, name, args).await;
        assert_eq!(result.pointer(pointer), Some(&expected), "{name}: {result}");
    }

    for args in [
        json!({ "prompt": "urgent work", "execute": true }),
        json!({ "prompt": "urgent work", "limit": 1 }),
    ] {
        let result = ok(&handler, &cfg, "suggest_issue_filter", args).await;
        assert_eq!(result["issues"][0]["priority"], 1);
    }
    let result = ok(
        &handler,
        &cfg,
        "suggest_issue_filter",
        json!({ "prompt": "urgent work", "execute": false, "limit": 1 }),
    )
    .await;
    assert_eq!(result["filter"]["priority"]["eq"], 1);
}

#[tokio::test]
async fn create_document_requires_exactly_one_target() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    for (key, target, id) in [
        ("project", "Offline SQLite Sync", "proj-sqlite"),
        ("issue", "ENG-1", "iss-eng-1"),
    ] {
        let result = ok(
            &handler,
            &cfg,
            "create_document",
            json!({ "title": "Notes", (key): target, "content": "# Notes\n" }),
        )
        .await;
        assert_eq!(result["document"][format!("{key}_id")], id);
        assert_eq!(result["document"]["content"], "# Notes\n");
    }
    for args in [
        json!({ "title": "Notes" }),
        json!({ "title": "Notes", "project": "proj-sqlite", "issue": "ENG-1" }),
    ] {
        let message = err(&handler, &cfg, "create_document", args).await;
        assert!(message.contains("exactly one"), "{message}");
    }
}

#[tokio::test]
async fn create_issues_validates_size_and_persists_demo_batch_atomically() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let issue = json!({ "teamId": "team-eng", "title": "Batch sibling" });
    for issues in [vec![], vec![issue.clone(); 51]] {
        let message = err(&handler, &cfg, "create_issues", json!({ "issues": issues })).await;
        assert!(message.contains("between 1 and 50"), "{message}");
    }
    let message = err(
        &handler,
        &cfg,
        "create_issues",
        json!({ "issues": ["invalid"] }),
    )
    .await;
    assert!(message.contains("teamId"), "{message}");

    err(
        &handler,
        &cfg,
        "create_issues",
        json!({ "issues": [
        { "teamId": "team-eng", "title": "Atomic rollback marker" },
        { "teamId": "invalid-team", "title": "Invalid" },
    ] }),
    )
    .await;
    let hits = ok(
        &handler,
        &cfg,
        "semantic_search",
        json!({ "query": "Atomic rollback marker", "types": ["issue"] }),
    )
    .await;
    assert_eq!(hits["count"], 0);

    let batch = ok(&handler, &cfg, "create_issues", json!({ "issues": [
        { "teamId": "team-eng", "title": "Batch child", "parentId": "iss-eng-1", "priority": 2, "dueDate": "2027-01-20" },
        issue,
    ] })).await;
    assert_eq!(batch["count"], 2);
    assert_eq!(batch["issues"][0]["parent_id"], "iss-eng-1");
    assert_eq!(batch["issues"][0]["priority"], 2);
    assert_eq!(batch["issues"][0]["due_date"], "2027-01-20");
    assert_eq!(batch["issues"][1]["title"], "Batch sibling");
    for issue in batch["issues"].as_array().unwrap() {
        let cached = ok(
            &handler,
            &cfg,
            "get_issue",
            json!({ "issue": issue["identifier"] }),
        )
        .await;
        assert_eq!(cached["issue"]["title"], issue["title"]);
    }
}

#[tokio::test]
async fn demo_batch_resolves_a_template_and_a_parent_in_the_same_batch() {
    let cfg = server_config(McpRunOptions::default());
    let handler = build_lazy_handler(AppConfig::default(), None, true);
    let parent = "01c0de00-0000-4000-8000-000000000001";
    let issues = json!({ "issues": [
        { "teamId": "team-eng", "templateId": "tpl-bug", "id": parent },
        { "teamId": "team-eng", "title": "Template child", "parentId": parent },
    ] });
    let result = ok(&handler, &cfg, "create_issues", issues.clone()).await;
    assert_eq!(result["issues"][0]["id"], parent);
    assert_eq!(result["issues"][0]["title"], "Report a bug");
    assert_eq!(result["issues"][0]["label_ids"], json!(["lbl-bug"]));
    assert_eq!(result["issues"][1]["parent_id"], parent);
    assert_eq!(
        result["issues"][1]["parent_identifier"],
        result["issues"][0]["identifier"]
    );
    let conflict = err(&handler, &cfg, "create_issues", issues).await;
    assert!(conflict.contains("already exists"), "{conflict}");
}
