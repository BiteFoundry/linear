//! Batch issue updates and archives (Wave L2-1e).

use std::sync::Arc;

use linear_cli::{
    auth::LinearCredentials,
    models::{CodedError, WorkflowStateType},
    service::{LinearService, UpdateIssueRequest},
    storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, wire_issue_json, MockGraphQlServer, MockResponse};

/// `(id, identifier, team id, team key)` of the mock workspace's issues.
const ISSUES: [(&str, &str, &str, &str); 3] = [
    ("iss-1", "ENG-1", "team-eng", "ENG"),
    ("iss-2", "ENG-2", "team-eng", "ENG"),
    ("iss-d1", "DES-1", "team-des", "DES"),
];

fn issue_json(id_or_key: &str, state_id: Option<&str>) -> Value {
    let (id, identifier, team_id, team_key) = ISSUES
        .into_iter()
        .find(|(id, key, ..)| *id == id_or_key || key.eq_ignore_ascii_case(id_or_key))
        .expect("known issue");
    let mut issue = wire_issue_json(id, identifier, "Batch me", "2026-12-01T09:00:00Z");
    issue["team"] = json!({ "id": team_id, "key": team_key });
    if let Some(state_id) = state_id {
        issue["state"] = json!({ "id": state_id, "name": "Done", "type": "completed" });
    }
    issue
}

fn state(id: &str, name: &str, kind: &str, team: &str) -> Value {
    json!({ "id": id, "name": name, "type": kind, "color": "#888888", "position": 1.0,
            "team": { "id": team } })
}

async fn start_server() -> MockGraphQlServer {
    MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap_or_default();
        let vars = &req.body["variables"];
        let empty = json!({ "nodes": [] });
        let data = if query.contains("WorkspaceMetadata") {
            json!({
                "teams": { "nodes": [
                    { "id": "team-eng", "key": "ENG", "name": "Engineering" },
                    { "id": "team-des", "key": "DES", "name": "Design" }
                ] },
                "workflowStates": { "nodes": [
                    state("st-prog", "In Progress", "started", "team-eng"),
                    state("st-eng-done", "Done", "completed", "team-eng"),
                    state("st-eng-qa", "In QA", "started", "team-eng"),
                    state("st-des-done", "Done", "completed", "team-des")
                ] },
                "cycles": empty, "projects": empty, "issueLabels": empty, "users": empty
            })
        } else if query.contains("IssueBatchUpdate") {
            let state_id = vars["input"]["stateId"].as_str();
            let issues: Vec<Value> = vars["ids"]
                .as_array()
                .expect("ids")
                .iter()
                .map(|id| issue_json(id.as_str().expect("id"), state_id))
                .collect();
            json!({ "issueBatchUpdate": { "success": true, "issues": issues } })
        } else if query.contains("IssueDetail") {
            json!({ "issue": issue_json(vars["id"].as_str().unwrap_or_default(), None) })
        } else {
            json!({ "issues": { "nodes": [], "pageInfo": { "hasNextPage": false } } })
        };
        MockResponse::ok(json!({ "data": data }))
    }))
    .await
}

fn batch_requests(server: &MockGraphQlServer) -> Vec<Value> {
    server
        .requests()
        .iter()
        .filter(|r| {
            r.body["query"]
                .as_str()
                .unwrap_or_default()
                .contains("IssueBatchUpdate")
        })
        .map(|r| r.body["variables"].clone())
        .collect()
}

fn keys(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

fn assert_invalid(err: &anyhow::Error) {
    assert_eq!(
        err.downcast_ref::<CodedError>().expect("CodedError").code(),
        "invalid_argument"
    );
}

#[tokio::test]
async fn batch_update_resolves_names_per_team_and_sends_one_call_per_team() {
    let server = start_server().await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_batch"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().expect("storage"));
    let done = UpdateIssueRequest {
        state: Some("Done".into()),
        priority: Some(1),
        ..Default::default()
    };

    // The same issue named twice (by key and by id) is updated once.
    let updated = service
        .update_issues(&keys(&["ENG-1", "DES-1", "eng-2", "iss-1"]), &done)
        .await
        .expect("batch update");
    assert_eq!(
        updated
            .iter()
            .map(|i| i.identifier.as_str())
            .collect::<Vec<_>>(),
        ["ENG-1", "DES-1", "ENG-2"]
    );
    assert_eq!(
        batch_requests(&server),
        [
            json!({ "ids": ["iss-1", "iss-2"],
                    "input": { "stateId": "st-eng-done", "priority": 1 } }),
            json!({ "ids": ["iss-d1"],
                    "input": { "stateId": "st-des-done", "priority": 1 } }),
        ]
    );
    for key in ["ENG-1", "ENG-2", "DES-1"] {
        let cached = service.get_issue(key).await.expect("cached").issue;
        assert_eq!(cached.state_type, WorkflowStateType::Completed);
    }

    // A state only one team has fails before Linear is asked to change anything.
    let qa = UpdateIssueRequest {
        state: Some("In QA".into()),
        ..Default::default()
    };
    service
        .update_issues(&keys(&["ENG-1", "DES-1"]), &qa)
        .await
        .expect_err("DES has no In QA state");
    let retitle = UpdateIssueRequest {
        title: Some("Same title everywhere".into()),
        ..Default::default()
    };
    let err = service
        .update_issues(&keys(&["ENG-1", "ENG-2"]), &retitle)
        .await
        .expect_err("batch retitle");
    assert_invalid(&err);
    let err = service
        .update_issues(&[], &done)
        .await
        .expect_err("no issues");
    assert_invalid(&err);
    assert_eq!(batch_requests(&server).len(), 2);
}

#[tokio::test]
async fn demo_workspace_batch_updates_and_archives_offline() {
    let service = LinearService::demo().expect("demo service");
    let change = UpdateIssueRequest {
        state: Some("Done".into()),
        due_date: Some("2026-12-24".into()),
        ..Default::default()
    };
    let updated = service
        .update_issues(&keys(&["ENG-1", "DES-1"]), &change)
        .await
        .expect("batch update");
    assert_eq!(updated.len(), 2);
    for issue in &updated {
        assert_eq!(issue.state_type, WorkflowStateType::Completed);
        assert_eq!(issue.due_date.as_deref(), Some("2026-12-24"));
        assert_eq!(
            service.get_issue(&issue.id).await.expect("cached").issue,
            *issue
        );
    }
    // Each team got its own Done state.
    assert_ne!(updated[0].state_id, updated[1].state_id);

    let archived = service
        .archive_issues(&keys(&["ENG-1", "ENG-2"]))
        .await
        .expect("batch archive");
    assert!(archived.iter().all(|o| o.archived));
    assert!(
        service
            .get_issue("ENG-2")
            .await
            .expect("ENG-2")
            .issue
            .archived
    );
}
