use std::{
    io::Write,
    process::{Command, Stdio},
};

use linear_cli::{
    auth::LinearCredentials,
    config::db_path_in,
    linear::SemanticSearchType::{Document, Initiative, Issue, Project},
    service::LinearService,
    storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, wire_issue_json, MockGraphQlServer, MockResponse};

#[tokio::test]
async fn semantic_search_preserves_mixed_rank() {
    let server = MockGraphQlServer::start_async(|request| async move {
        assert!(request.body["query"].as_str().unwrap().contains("semanticSearch("));
        assert_eq!(request.body["variables"], json!({
            "query": "rollout", "types": ["issue", "project", "initiative", "document"],
            "maxResults": 4, "includeArchived": true,
        }));
        MockResponse::ok(json!({"data": {"results": {"results": [
            {"type": "initiative", "initiative": {"id": "i1", "name": "Rollout direction"}},
            {"type": "document", "document": {"id": "d1", "title": "Rollout notes"}},
            {"type": "issue", "issue": wire_issue_json("a1", "ENG-91", "Ship rollout", "2026-12-01")},
            {"type": "project", "project": {"id": "p1", "name": "Rollout project"}},
            {"type": "issue", "issue": null},
        ]}}}))
    }).await;
    let service = service(&server);
    let hits = service
        .semantic_search("rollout", &[Issue, Project, Initiative, Document], 4, true)
        .await
        .unwrap();
    let ranked: Vec<_> = hits.iter().map(|hit| hit.display()).collect();
    assert_eq!(
        ranked,
        [
            ("Initiative", "Rollout direction".into()),
            ("Document", "Rollout notes".into()),
            ("Issue", "ENG-91  Ship rollout".into()),
            ("Project", "Rollout project".into()),
        ]
    );
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn suggestion_round_trips_nested_filter_and_stops_on_null() {
    let filter = json!({"and": [
        {"priority": {"in": [1, 2]}},
        {"or": [{"assignee": {"isMe": {"eq": true}}}, {"dueDate": {"null": true}}]},
    ]});
    let expected = filter.clone();
    let server = MockGraphQlServer::start_async(move |request| {
        let filter = filter.clone();
        async move {
            let query = request.body["query"].as_str().unwrap();
            let vars = &request.body["variables"];
            let data = if query.contains("issueFilterSuggestion(") {
                if vars["prompt"] == "unknown" {
                    json!({"suggestion": {"filter": null, "logId": null}})
                } else {
                    assert_eq!(vars, &json!({"prompt": "urgent work", "teamId": "team-1", "projectId": "p-1"}));
                    json!({"suggestion": {"filter": filter, "logId": "log-1"}})
                }
            } else {
                assert!(query.contains("issues(filter: $filter, first: $first)"));
                assert_eq!(vars, &json!({"filter": filter, "first": 12}));
                json!({"results": {"nodes": [wire_issue_json("a1", "ENG-91", "Work", "2026-12-01")]}})
            };
            MockResponse::ok(json!({"data": data}))
        }
    }).await;
    let service = service(&server);
    let suggestion = service
        .suggest_issue_filter("urgent work", Some("team-1"), Some("p-1"))
        .await
        .unwrap();
    assert_eq!(suggestion.filter, Some(expected));
    assert_eq!(suggestion.log_id.as_deref(), Some("log-1"));
    let issues = service
        .search_issues_by_filter_prompt("urgent work", Some("team-1"), Some("p-1"), 12)
        .await
        .unwrap();
    assert_eq!(issues[0].identifier, "ENG-91");
    assert_eq!(
        service
            .search_issues_by_filter_prompt("unknown", None, None, 12)
            .await
            .unwrap_err()
            .to_string(),
        "No issue filter suggested"
    );
    assert_eq!(server.requests().len(), 4);
}

#[tokio::test]
async fn batch_create_cli_sends_file_or_stdin_once_and_caches_only_success() {
    for from_stdin in [false, true] {
        let issues = json!([
            {"id": "parent", "teamId": "team-one", "templateId": "template-parent"},
            {"id": "child", "teamId": "team-two", "parentId": "parent", "title": "Child",
             "useDefaultTemplate": true},
        ]);
        let mut expected = issues.clone();
        if from_stdin {
            expected[1]["teamId"] = json!("invalid");
        }
        let input = expected.to_string();
        let server = MockGraphQlServer::start_async(move |request| {
            let expected = expected.clone();
            async move {
                assert!(request.body["query"]
                    .as_str()
                    .unwrap()
                    .contains("issueBatchCreate(input: { issues: $issues })"));
                assert_eq!(request.body["variables"]["issues"], expected);
                MockResponse::ok(json!({"data": {"issueBatchCreate": {
                    "success": !from_stdin,
                    "issues": [
                        wire_issue_json("parent", "ENG-91", "Parent", "2026-12-01"),
                        wire_issue_json("child", "ENG-92", "Child", "2026-12-01"),
                    ],
                }}}))
            }
        })
        .await;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("issues.json");
        std::fs::write(&path, &input).unwrap();
        let endpoint = server.endpoint.clone();
        let config = temp.path().to_owned();
        let output = tokio::task::spawn_blocking(move || {
            let mut child = Command::new(env!("CARGO_BIN_EXE_linear"))
                .env("LINEAR_API_KEY", "mock")
                .env("LINEAR_API_URL", endpoint)
                .arg("--config-dir")
                .arg(config)
                .args(["issues", "batch-create", "--json", "--from-json"])
                .arg(if from_stdin {
                    "-".as_ref()
                } else {
                    path.as_os_str()
                })
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            if from_stdin {
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(input.as_bytes())
                    .unwrap();
            }
            child.wait_with_output().unwrap()
        })
        .await
        .unwrap();
        let result: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(output.status.success(), !from_stdin, "{result}");
        assert_eq!(server.requests().len(), 1);
        let cache = Storage::open(db_path_in(&temp.path().join("data"), None)).unwrap();
        assert_eq!(cache.get_issue("parent").unwrap().is_some(), !from_stdin);
        assert_eq!(cache.get_issue("child").unwrap().is_some(), !from_stdin);
        if !from_stdin {
            assert_eq!(result["issues"][0]["identifier"], "ENG-91");
            assert_eq!(result["issues"][1]["identifier"], "ENG-92");
        }
    }
}

fn service(server: &MockGraphQlServer) -> LinearService {
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    LinearService::live_with(client, Storage::open_in_memory().unwrap())
}
