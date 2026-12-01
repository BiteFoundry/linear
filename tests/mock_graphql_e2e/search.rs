use std::{sync::Arc, time::Duration};

use linear_cli::{
    auth::LinearCredentials,
    service::{search::SearchScope, LinearService},
    storage::Storage,
};
use serde_json::json;
use tokio::{sync::Barrier, time::timeout};

use crate::support::{client_with_credentials, wire_issue_json, MockGraphQlServer, MockResponse};

#[tokio::test]
async fn all_searches_run_in_parallel_and_decode_their_models() {
    let barrier = Arc::new(Barrier::new(3));
    let server = MockGraphQlServer::start_async(move |request| {
        let barrier = Arc::clone(&barrier);
        async move {
            assert_eq!(request.body["variables"]["term"], "database");
            if request.body["variables"]["first"] == 7 {
                barrier.wait().await;
            }
            let query = request.body["query"].as_str().unwrap();
            let node = if query.contains("searchIssues(") {
                assert!(query.contains("includeArchived: true"));
                assert!(query.contains("includeComments: true"));
                let mut issue = wire_issue_json("issue-1", "ENG-1", "Database", "2026-11-28");
                issue["archivedAt"] = json!("2026-11-29T00:00:00Z");
                issue
            } else if query.contains("searchProjects(") {
                assert!(query.contains("status { name type }"));
                json!({ "id": "proj-1", "name": "Database project", "progress": 0.5 })
            } else {
                assert!(query.contains("searchDocuments("));
                json!({
                    "id": "doc-1", "title": "Schema draft", "content": "Database notes",
                    "project": { "id": "proj-1", "name": "Database project" }
                })
            };
            MockResponse::ok(json!({ "data": { "results": { "nodes": [node] } } }))
        }
    })
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().unwrap());

    let results = timeout(
        Duration::from_secs(5),
        service.search_remote("database", SearchScope::All, 7),
    )
    .await
    .expect("all requests arrived before any response")
    .unwrap();
    assert!(results.issues[0].archived);
    assert_eq!(results.issues[0].identifier, "ENG-1");
    assert_eq!(results.projects[0].name, "Database project");
    assert_eq!(
        results.documents[0].content.as_deref(),
        Some("Database notes")
    );
    assert_eq!(results.documents[0].project_id.as_deref(), Some("proj-1"));
    assert_eq!(server.requests().len(), 3);

    let scoped = service
        .search_remote("database", SearchScope::Documents, 1)
        .await
        .unwrap();
    assert!(scoped.issues.is_empty() && scoped.projects.is_empty());
    assert_eq!(scoped.documents[0].id, "doc-1");
    assert_eq!(server.requests().len(), 4);
}

#[tokio::test]
async fn demo_search_includes_archived_comment_matches() {
    let service = LinearService::demo().unwrap();
    service
        .add_comment("ENG-1", "memoized pink umbrella")
        .await
        .unwrap();
    assert!(service.storage().set_issue_archived("ENG-1", true).unwrap());

    let results = service
        .search_remote("pink umbrella", SearchScope::Issues, 10)
        .await
        .unwrap();
    assert_eq!(results.issues.len(), 1);
    assert_eq!(results.issues[0].identifier, "ENG-1");
    assert!(results.issues[0].archived);
    assert!(service
        .search_issues("pink umbrella", None, 10)
        .await
        .unwrap()
        .is_empty());
}
