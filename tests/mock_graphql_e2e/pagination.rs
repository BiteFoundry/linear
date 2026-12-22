use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use axum::{routing::post, Json, Router};
use linear_cli::{
    auth::LinearCredentials,
    config,
    linear::LinearClient,
    mcp::{handle_json_line, server_config, LinearMcpHandler, McpRunOptions},
    service::LinearService,
    storage::Storage,
    sync::bootstrap_workspace,
    ui::state::TuiState,
};
use serde_json::{json, Value};

use super::support::{client_with_credentials, wire_issue_json};

async fn mock(handler: impl Fn(Value) -> Value + Send + Sync + 'static) -> LinearClient {
    let handler = Arc::new(handler);
    let app = Router::new().route(
        "/graphql",
        post(move |Json(req): Json<Value>| async move { Json(json!({"data": handler(req)})) }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/graphql", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    client_with_credentials(&endpoint, LinearCredentials::personal_api_key("mock"))
}

fn more(cursor: Option<&str>) -> Value {
    json!({"nodes": [], "pageInfo": {"hasNextPage": true, "endCursor": cursor}})
}

fn parent() -> Value {
    wire_issue_json("parent", "ENG-1", "Parent", "2026-12-01")
}

fn child(i: usize) -> Value {
    let mut issue = wire_issue_json(
        &format!("sub{i}"),
        &format!("ENG-{}", i + 2),
        "Child",
        "2026-12-01",
    );
    issue["subIssueSortOrder"] = json!(100 - i);
    issue
}

#[tokio::test]
async fn detail_merges_raw_pages_and_surfaces_inverse_truncation() {
    let client = mock(|req| {
        let q = req["query"].as_str().unwrap();
        let vars = &req["variables"];
        let issue = if q.contains("IssueDetail") {
            assert_eq!(q.matches("pageInfo { hasNextPage endCursor }").count(), 5);
            let mut issue = parent();
            issue["comments"] = more(Some("comments-2"));
            issue["comments"]["nodes"] = Value::Array((0..100).map(|i| json!({"id": format!("c{i}"), "body":"ok"})).collect());
            issue["children"] = more(Some("children-2"));
            issue["children"]["nodes"] = Value::Array((0..100).map(child).collect());
            issue["inverseRelations"] = more(Some("skip"));
            issue
        } else {
            assert_eq!(vars["id"], "parent");
            assert_eq!(q.matches("pageInfo").count(), 1);
            assert!(!q.contains("attachments"));
            if vars["after"] == "comments-2" {
                assert!(q.contains("comments(first: 100, after: $after)") && q.contains("reactions"));
                json!({"comments": {"nodes": [{"id":"last","body":"late","reactions":[{"id":"rx","emoji":"heart"}]}], "pageInfo":{"hasNextPage":false}}})
            } else {
                assert_eq!(vars["after"], "children-2");
                assert!(q.contains("children(first: 100, after: $after)") && q.contains("subIssueSortOrder"));
                json!({"children": {"nodes": [child(100)], "pageInfo":{"hasNextPage":false}}})
            }
        };
        json!({"issue":issue})
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let path = config::live_db_path(Some(dir.path()));
    let service = LinearService::live_with(client, Storage::open(path).unwrap());
    let detail = service.refresh_issue("ENG-1").await.unwrap();
    assert_eq!(detail.truncated_collections, ["relations"]);
    assert_eq!(detail.comments.len(), 101);
    assert_eq!(detail.reactions[0].comment_id.as_deref(), Some("last"));
    assert_eq!(detail.sub_issues.len(), 101);
    assert_eq!(detail.sub_issues[0].id, "sub100");

    let mut state = TuiState::new_demo("dark", true, true);
    state.apply_issue_detail(detail);
    state.select_issue("parent");
    let shown = state.selected_issue_detail().unwrap();
    assert_eq!(shown.sub_issues.len(), 101);
    assert_eq!(shown.comments.len(), 101);
    assert_eq!(shown.truncated_collections, ["relations"]);

    let handler = LinearMcpHandler::new(service);
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"get_issue","arguments":{"issue":"ENG-1"}}});
    let default_cfg = server_config(McpRunOptions::default());
    let limited = handle_json_line(&request.to_string(), &default_cfg, &handler)
        .await
        .unwrap();
    let limited: Value = serde_json::from_str(&limited).unwrap();
    assert_eq!(
        limited["result"]["structuredContent"]["truncated_collections"],
        json!(["relations"])
    );
    let cfg = server_config(McpRunOptions {
        max_output_chars: 1_000_000,
        ..Default::default()
    });
    let response = handle_json_line(&request.to_string(), &cfg, &handler)
        .await
        .unwrap();
    let rpc: Value = serde_json::from_str(&response).unwrap();
    for json_output in [true, false] {
        let mut cmd = tokio::process::Command::new(env!("CARGO_BIN_EXE_linear"));
        cmd.env("LINEAR_DISABLE_KEYRING", "1")
            .env("LINEAR_API_KEY", "mock")
            .arg("--config-dir")
            .arg(dir.path())
            .args(["issues", "get", "ENG-1"]);
        if json_output {
            cmd.arg("--json");
        }
        let output = cmd.output().await.unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if json_output {
            let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
            for data in [&cli, &rpc["result"]["structuredContent"]] {
                assert_eq!(data["truncated_collections"], json!(["relations"]));
                assert_eq!(data["comments"].as_array().unwrap().len(), 101);
                assert_eq!(data["sub_issues"][0]["id"], "sub100");
                assert_eq!(data["sub_issues"].as_array().unwrap().len(), 101);
            }
        } else {
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.contains("Truncated collections: relations"));
            assert!(text.contains("Sub-issues (101)"));
        }
    }
}

#[tokio::test]
async fn interrupted_refresh_preserves_unseen_rows_until_complete() {
    let stage = AtomicUsize::new(0);
    let client = mock(move |req| {
        if req["variables"]["after"] == "repeat" {
            return json!({"issue":{"comments":more(Some("repeat"))}});
        }
        let mut issue = parent();
        match stage.fetch_add(1, Ordering::SeqCst) {
            0 => {
                issue["comments"] = json!({"nodes":[{"id":"old","body":"keep","reactions":[{"id":"r","emoji":"eyes"}]}]});
                issue["children"] = json!({"nodes":[child(1)]});
                issue["relations"] = json!({"nodes":[{"id":"rel","type":"blocks","relatedIssue":{"id":"other","identifier":"ENG-99","title":"Other"}}]});
                issue["attachments"] = json!({"nodes":[{"id":"a","url":"https://example.org"}]});
            }
            step @ (1|2) => {
                for name in ["children", "relations", "inverseRelations", "attachments"] {
                    issue[name] = more(None);
                }
                issue["comments"] = more((step == 2).then_some("repeat"));
                issue["comments"]["nodes"] = json!([{"id":"new","body":format!("pass {step}")}]);
            }
            _ => {
                for name in ["comments","children","relations","inverseRelations","attachments"] {
                    issue[name] = json!({"nodes":[], "pageInfo":{"hasNextPage":false}});
                }
            }
        }
        json!({"issue":issue})
    }).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.db");
    let svc = LinearService::live_with(client, Storage::open(&path).unwrap());
    svc.refresh_issue("ENG-1").await.unwrap();
    for pass in 1..=2 {
        let fresh = svc.refresh_issue("ENG-1").await.unwrap();
        let cache = Storage::open(&path).unwrap();
        let cached = cache.get_issue_detail("ENG-1").unwrap().unwrap();
        assert_eq!(fresh, cached);
        assert_eq!(
            cached.truncated_collections,
            ["comments", "children", "relations", "attachments"]
        );
        assert_eq!(cached.comments.len(), 2);
        assert!(cached
            .comments
            .iter()
            .any(|c| c.body == format!("pass {pass}")));
        assert_eq!(cached.reactions[0].comment_id.as_deref(), Some("old"));
        assert_eq!(cached.sub_issues.len(), 1);
        assert_eq!(cached.relations.len(), 1);
        assert_eq!(cached.attachments.len(), 1);
        let mut state = TuiState::new_demo("dark", true, true);
        state.load_from_storage(&svc, None);
        state.select_issue("parent");
        assert_eq!(
            state.selected_issue_detail().unwrap().truncated_collections,
            cached.truncated_collections
        );
    }
    svc.refresh_issue("ENG-1").await.unwrap();
    let clean = svc.get_issue("ENG-1").await.unwrap();
    assert!(clean.comments.is_empty() && clean.reactions.is_empty() && clean.sub_issues.is_empty());
    assert!(clean.relations.is_empty() && clean.attachments.is_empty());
    assert!(json!(clean).get("truncated_collections").is_none());
    assert!(svc.storage().get_issue("sub1").unwrap().is_some());
}

#[tokio::test]
async fn detail_stops_at_ten_pages_including_the_initial_page() {
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let client = mock(move |_| {
        let n = calls.fetch_add(1, Ordering::SeqCst);
        let mut issue = if n == 0 { parent() } else { json!({}) };
        issue["comments"] = more(Some(&n.to_string()));
        issue["comments"]["nodes"] = json!([{"id":format!("c{n}"),"body":"ok"}]);
        json!({"issue":issue})
    })
    .await;
    let detail = client.get_issue_detail("ENG-1").await.unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 10);
    assert_eq!(detail.comments.len(), 10);
    assert_eq!(detail.truncated_collections, ["comments"]);
}

#[tokio::test]
async fn bootstrap_merges_only_unfinished_connections_and_warns_on_every_stop() {
    let client = mock(|req| {
        let q = req["query"].as_str().unwrap();
        if q.contains("WorkspaceMetadata") {
            assert_eq!(q.matches("pageInfo { hasNextPage endCursor }").count(), 7);
            let mut data = json!({
                "users":more(Some("users")), "cycles":more(Some("cycles")),
                "teams":more(None), "workflowStates":more(Some("workflowStates")),
                "projects":more(Some("1")), "issueLabels":more(Some("issueLabels")),
            });
            data["users"]["nodes"] = Value::Array((0..250).map(|i| json!({"id":format!("u{i}")})).collect());
            data["cycles"]["nodes"] = Value::Array((0..100).map(|i| json!({"id":format!("c{i}"),"number":i})).collect());
            return data;
        }
        assert_eq!(q.matches("pageInfo").count(), 1);
        assert!(!q.contains("projectLabels") && !q.contains("templates"));
        let after = req["variables"]["after"].as_str().unwrap();
        if let Ok(n) = after.parse::<usize>() {
            assert!(q.contains("projects(first: 100, after: $after)"));
            let mut projects = more(Some(&(n+1).to_string()));
            projects["nodes"] = json!([{"id":format!("p{n}"), "name":"project"}]);
            return json!({"projects":projects});
        }
        assert!(q.contains(&format!("{after}(first:")));
        match after {
            "users" => json!({"users":{"nodes":[{"id":"last-user"}],"pageInfo":{"hasNextPage":false}}}),
            "cycles" => json!({"cycles":{"nodes":[{"id":"last-cycle","number":101}],"pageInfo":{"hasNextPage":false}}}),
            "workflowStates" => json!({"workflowStates":more(Some(after))}),
            "issueLabels" => json!({"issueLabels":{"nodes":[{"id":"label","name":"label"}],"pageInfo":{"hasNextPage":false}}}),
            _ => panic!("unexpected page {after}"),
        }
    }).await;
    let log = tempfile::NamedTempFile::new().unwrap();
    let writer = log.as_file().try_clone().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .with_writer(move || writer.try_clone().unwrap())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let storage = Storage::open_in_memory().unwrap();
    let meta = bootstrap_workspace(&client, &storage).await.unwrap();
    assert_eq!(meta.users.len(), 251);
    assert_eq!(meta.cycles.len(), 101);
    assert_eq!(meta.projects.len(), 19);
    assert_eq!(meta.labels.len(), 1);
    assert_eq!(storage.list_users().unwrap().len(), 251);
    assert_eq!(storage.list_cycles(None).unwrap().len(), 101);
    let warnings = std::fs::read_to_string(log.path()).unwrap();
    for name in ["teams", "workflowStates", "projects"] {
        assert!(
            warnings.contains(&format!("sync truncated {name}")),
            "{warnings}"
        );
    }
    assert_eq!(warnings.matches("sync truncated").count(), 3);
}
