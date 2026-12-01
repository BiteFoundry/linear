use std::sync::Arc;

use linear_cli::{
    auth::LinearCredentials,
    mcp::{handle_json_line, server_config, LinearMcpHandler, McpRunOptions},
    models::{v04::AgentActivityContent, CodedError},
    service::LinearService,
    storage::Storage,
};
use serde_json::{json, Value};

use super::support::{client_with_credentials, MockGraphQlServer, MockResponse};

fn result(value: Value) -> MockResponse {
    MockResponse::ok(json!({ "data": { "result": value } }))
}

fn page(nodes: Value, next: Option<&str>) -> MockResponse {
    result(json!({
        "nodes": nodes,
        "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next }
    }))
}

#[tokio::test]
async fn release_mcp_reads_forward_archived_filters() {
    let server = MockGraphQlServer::start(Arc::new(|_| page(json!([]), None))).await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    let handler = LinearMcpHandler::new(LinearService::live_with(
        client,
        Storage::open_in_memory().unwrap(),
    ));
    let config = server_config(McpRunOptions {
        read_only: true,
        ..Default::default()
    });
    for (name, args) in [
        ("list_release_pipelines", json!({"include_archived": true})),
        (
            "list_release_notes",
            json!({"include_archived": true, "release": "release-1"}),
        ),
    ] {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": args } });
        let response = handle_json_line(&request.to_string(), &config, &handler)
            .await
            .unwrap();
        let response: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["result"]["isError"], false, "{response}");
    }
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].body["variables"]["includeArchived"], true);
    assert_eq!(requests[1].body["variables"]["includeArchived"], true);
    assert_eq!(
        requests[1].body["variables"]["filter"]["release"]["id"]["eq"],
        "release-1"
    );
}

fn session() -> Value {
    json!({
        "id": "session-1",
        "slugId": "agent-work",
        "status": "awaitingInput",
        "createdAt": "2026-12-01T00:00:00Z",
        "updatedAt": "2026-12-02T00:00:00Z",
        "url": null,
        "issue": null,
        "appUser": { "id": "agent-2", "displayName": "CI Agent", "name": "CI" },
        "externalLinks": [{ "url": "https://example.test/run", "label": "Run" }]
    })
}

#[tokio::test]
async fn agents_read_paged_sessions_and_all_activity_variants() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        let vars = &req.body["variables"];
        if query.contains("agentSessions(") {
            return if vars["after"].is_null() {
                page(json!([session()]), Some("session-cursor"))
            } else {
                page(json!([]), None)
            };
        }
        let contents = [
            json!({ "__typename": "AgentActivityResponseContent", "body": "Responded" }),
            json!({ "__typename": "AgentActivityErrorContent", "body": "Failed", "reasonCode": "exception" }),
            json!({ "__typename": "AgentActivityActionContent", "action": "Check", "result": null }),
            json!({ "__typename": "AgentActivityPromptContent", "title": "Next step", "body": "Choose" }),
            json!({ "__typename": "AgentActivityElicitationContent", "body": "Request" }),
            json!({ "__typename": "AgentActivityThoughtContent", "body": "Thinking" }),
        ];
        let nodes: Vec<_> = contents
            .into_iter()
            .enumerate()
            .map(|(index, content)| {
                json!({
                    "id": format!("act-{index}"),
                    "createdAt": "2026-12-02T00:00:00Z",
                    "ephemeral": index == 5,
                    "signal": "continue",
                    "content": content,
                })
            })
            .collect();
        let mut detail = session();
        detail["activities"] = json!({
            "nodes": nodes, "pageInfo": { "hasNextPage": true, "endCursor": "activity-cursor" }
        });
        result(detail)
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );

    let first = client
        .list_agent_sessions_page(1, None, true)
        .await
        .unwrap();
    assert_eq!(first.nodes[0].app_user.display_name, "CI Agent");
    assert_eq!(first.nodes[0].external_links[0].label, "Run");
    assert!(first.nodes[0].issue.is_none());
    assert!(first.page_info.has_next_page);
    let next = client
        .list_agent_sessions_page(1, first.page_info.end_cursor.as_deref(), true)
        .await
        .unwrap();
    assert!(next.nodes.is_empty());
    assert!(!next.page_info.has_next_page);

    let detail = client
        .get_agent_session("agent-work", 6, Some("earlier"))
        .await
        .unwrap();
    assert_eq!(detail.session.id, "session-1");
    assert_eq!(
        detail.activities.page_info.end_cursor.as_deref(),
        Some("activity-cursor")
    );
    let [response, error, action, prompt, elicitation, thought] =
        detail.activities.nodes.as_slice()
    else {
        panic!("expected six activities");
    };
    use AgentActivityContent::{Action, Elicitation, Error, Prompt, Response, Thought};
    assert!(matches!(&response.content, Response { body } if body == "Responded"));
    assert!(matches!(&error.content, Error { reason_code: Some(code), .. } if code == "exception"));
    assert!(matches!(&action.content, Action { action, result: None } if action == "Check"));
    assert!(matches!(&prompt.content, Prompt { title: Some(title), .. } if title == "Next step"));
    assert!(matches!(&elicitation.content, Elicitation { body } if body == "Request"));
    assert!(matches!(&thought.content, Thought { body } if body == "Thinking"));
    assert!(thought.ephemeral);
    assert_eq!(thought.signal.as_deref(), Some("continue"));

    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[1].body["variables"],
        json!({
            "first": 1, "after": "session-cursor", "includeArchived": true
        })
    );
    assert_eq!(
        requests[2].body["variables"],
        json!({
            "id": "agent-work", "first": 6, "after": "earlier"
        })
    );
    let query = requests[2].body["query"].as_str().unwrap();
    assert!(query.contains("activities(first: $first, after: $after)"));
    for kind in [
        "Response",
        "Error",
        "Action",
        "Prompt",
        "Elicitation",
        "Thought",
    ] {
        assert!(query.contains(&format!("... on AgentActivity{kind}Content")));
    }
}

fn release() -> Value {
    json!({
        "id": "release-1", "slugId": "first-release", "name": "First release", "version": "1.0",
        "url": "https://example.test/release", "startDate": "2026-12-01",
        "pipeline": { "id": "pipeline-1", "name": "Production", "type": "scheduled" },
        "stage": { "id": "stage-1", "name": "Released", "type": "completed" }
    })
}

#[tokio::test]
async fn releases_read_filters_pages_empty_connections_issues_and_markdown() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        if query.contains("releasePipelines(") || query.contains("releaseNotes(") {
            return page(json!([]), None);
        }
        if query.contains("releases(") {
            return if req.body["variables"]["after"].is_null() {
                page(json!([release()]), Some("release-cursor"))
            } else {
                page(json!([]), None)
            };
        }
        if query.contains("releaseNote(") {
            return result(json!({
                "id": "note-1", "slugId": "first-note", "title": null,
                "createdAt": "2026-12-01T00:00:00Z", "updatedAt": "2026-12-02T00:00:00Z",
                "documentContent": { "content": "# Changes\n\n- Fixed a bug.\n" }
            }));
        }
        let mut detail = release();
        detail["issues"] = json!({ "nodes": [
            { "id": "issue-1", "identifier": "ENG-8", "title": "Fix the bug" }
        ] });
        result(detail)
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().unwrap());

    assert!(service.list_release_pipelines().await.unwrap().is_empty());
    let releases = service
        .list_releases(Some("pipeline-1"), true)
        .await
        .unwrap();
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].version.as_deref(), Some("1.0"));
    let detail = service.get_release("first-release").await.unwrap();
    assert_eq!(detail.release.stage.name, "Released");
    assert_eq!(detail.release.pipeline.name, "Production");
    assert_eq!(detail.issues.nodes[0].identifier, "ENG-8");
    assert!(service
        .list_release_notes(Some("pipeline-1"), Some("release-1"))
        .await
        .unwrap()
        .is_empty());
    let note = service.get_release_note("first-note").await.unwrap();
    assert!(note.title.is_none());
    assert_eq!(
        note.document_content.unwrap().content.as_deref(),
        Some("# Changes\n\n- Fixed a bug.\n")
    );

    let requests = server.requests();
    assert_eq!(requests.len(), 6);
    assert_eq!(
        requests[0].body["variables"],
        json!({
            "first": 50, "after": null, "includeArchived": false
        })
    );
    assert_eq!(
        requests[2].body["variables"],
        json!({
            "first": 50, "after": "release-cursor", "includeArchived": true,
            "filter": { "pipeline": { "id": { "eq": "pipeline-1" } } }
        })
    );
    assert!(requests[3].body["query"]
        .as_str()
        .unwrap()
        .contains("issues(first: 50)"));
    assert_eq!(
        requests[4].body["variables"]["filter"],
        json!({
            "pipeline": { "id": { "eq": "pipeline-1" } },
            "release": { "id": { "eq": "release-1" } }
        })
    );
    assert!(requests[5].body["query"]
        .as_str()
        .unwrap()
        .contains("documentContent { content }"));
}

#[tokio::test]
async fn release_note_missing_error_is_mapped_only_for_the_observed_response() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let id = req.body["variables"]["id"].as_str().unwrap();
        let (message, code) = match id {
            "missing" => ("not found", "INPUT_ERROR"),
            "bad-id" => ("invalid id", "INPUT_ERROR"),
            _ => ("not found", "FORBIDDEN"),
        };
        MockResponse::ok(json!({
            "data": null,
            "errors": [{ "message": message, "extensions": { "code": code } }]
        }))
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    for (id, code) in [
        ("missing", "not_found"),
        ("bad-id", "api_error"),
        ("private", "permission_denied"),
    ] {
        let error = client.get_release_note(id).await.unwrap_err();
        assert_eq!(error.downcast_ref::<CodedError>().unwrap().code(), code);
    }

    let error = client.get_release("missing").await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<CodedError>().unwrap().code(),
        "api_error"
    );
}
