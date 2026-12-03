//! Due date, branch name, sort order, sub-issue creation, and unarchive (Wave L2-1b).

use std::sync::Arc;

use linear_cli::{
    auth::LinearCredentials,
    models::{CodedError, CreateIssueInput, UpdateIssueInput},
    service::{CreateIssueRequest, IssueListQuery, LinearService, UpdateIssueRequest},
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, wire_issue_json, MockGraphQlServer, MockResponse};

fn operation_input(body: &Value) -> &Value {
    &body["variables"]["input"]
}

async fn is_listed(service: &LinearService, issue_id: &str) -> bool {
    let query = IssueListQuery {
        team: Some("ENG".into()),
        limit: 200,
        ..Default::default()
    };
    service
        .list_issues(&query)
        .await
        .expect("list")
        .iter()
        .any(|i| i.id == issue_id)
}

#[tokio::test]
async fn client_sends_and_reads_due_date_branch_name_and_restores_archived_issues() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap_or_default();
        if query.contains("UnarchiveIssue") {
            return MockResponse::ok(json!({ "data": { "issueUnarchive": { "success": true } } }));
        }
        let mut issue = wire_issue_json("iss-7", "ENG-7", "Ship it", "2026-12-01T09:00:00Z");
        issue["dueDate"] = json!("2026-12-24");
        issue["branchName"] = json!("alex/eng-7-ship-it");
        issue["sortOrder"] = json!(-12.5);
        issue["subIssueSortOrder"] = json!(1.25);
        issue["slaBreachesAt"] = json!("2026-12-02T09:00:00Z");
        issue["parent"] = json!({ "id": "iss-1", "identifier": "ENG-1" });
        let field = if query.contains("CreateIssue") {
            "issueCreate"
        } else {
            "issueUpdate"
        };
        MockResponse::ok(json!({ "data": { field: { "success": true, "issue": issue } } }))
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_issue_fields"),
    );

    let created = client
        .create_issue(&CreateIssueInput {
            team_id: "team-eng".into(),
            title: "Ship it".into(),
            parent_id: Some("iss-1".into()),
            due_date: Some("2026-12-24".into()),
            ..Default::default()
        })
        .await
        .expect("create_issue");
    assert_eq!(created.due_date.as_deref(), Some("2026-12-24"));
    assert_eq!(created.branch_name.as_deref(), Some("alex/eng-7-ship-it"));
    assert!((created.sort_order + 12.5).abs() < f64::EPSILON);
    assert_eq!(created.parent_identifier.as_deref(), Some("ENG-1"));
    assert_eq!(created.sub_issue_sort_order, Some(1.25));
    assert_eq!(
        created.sla_breaches_at.as_deref(),
        Some("2026-12-02T09:00:00Z")
    );

    client
        .update_issue(
            "iss-7",
            &UpdateIssueInput {
                due_date: Some(String::new()),
                sort_order: Some(-12.5),
                sub_issue_sort_order: Some(1.25),
                ..Default::default()
            },
        )
        .await
        .expect("clear due date");
    assert!(client.unarchive_issue("iss-7").await.expect("unarchive"));

    let requests = server.requests();
    let create = &requests[0].body;
    assert!(create["query"]
        .as_str()
        .is_some_and(|q| q.contains("dueDate") && q.contains("branchName")));
    assert_eq!(operation_input(create)["dueDate"], json!("2026-12-24"));
    assert_eq!(operation_input(create)["parentId"], json!("iss-1"));
    // Clearing must send an explicit null, not omit the field.
    let update_input = operation_input(&requests[1].body)
        .as_object()
        .expect("update input");
    assert_eq!(update_input.get("dueDate"), Some(&Value::Null));
    assert_eq!(update_input["sortOrder"], json!(-12.5));
    assert_eq!(update_input["subIssueSortOrder"], json!(1.25));
    assert_eq!(requests[2].body["variables"]["id"], json!("iss-7"));
}

#[tokio::test]
async fn service_validates_due_dates_creates_sub_issues_and_unarchives() {
    let service = LinearService::demo().expect("demo service");

    let child = service
        .create_issue(&CreateIssueRequest {
            team: "ENG".into(),
            title: "Write the migration test".into(),
            parent: Some("eng-1".into()),
            due_date: Some("2026-12-24".into()),
            ..Default::default()
        })
        .await
        .expect("create sub-issue");
    assert_eq!(child.parent_identifier.as_deref(), Some("ENG-1"));
    assert_eq!(child.due_date.as_deref(), Some("2026-12-24"));
    let parent = service.get_issue("ENG-1").await.expect("parent detail");
    assert!(parent.sub_issues.iter().any(|s| s.id == child.id));

    // The cache round-trips the new columns.
    let cached = service.get_issue(&child.identifier).await.expect("cached");
    assert_eq!(cached.issue.due_date.as_deref(), Some("2026-12-24"));
    assert_eq!(cached.issue.branch_name, child.branch_name);
    assert!(cached.issue.branch_name.is_some());

    let cleared = service
        .update_issue(
            &child.identifier,
            &UpdateIssueRequest {
                due_date: Some("none".into()),
                ..Default::default()
            },
        )
        .await
        .expect("clear due date");
    assert_eq!(cleared.due_date, None);

    let err = service
        .update_issue(
            &child.identifier,
            &UpdateIssueRequest {
                due_date: Some("12/24".into()),
                ..Default::default()
            },
        )
        .await
        .expect_err("malformed due date is rejected");
    assert_eq!(
        err.downcast_ref::<CodedError>().expect("CodedError").code(),
        "invalid_argument"
    );

    service
        .archive_issue(&child.identifier)
        .await
        .expect("archive");
    assert!(!is_listed(&service, &child.id).await);
    let outcome = service
        .unarchive_issue(&child.identifier)
        .await
        .expect("unarchive");
    assert!(!outcome.archived);
    assert!(is_listed(&service, &child.id).await);
}

#[tokio::test]
async fn rejected_archive_and_unarchive_are_api_errors() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        let field = if query.contains("issueUnarchive") {
            "issueUnarchive"
        } else {
            "issueArchive"
        };
        MockResponse::ok(json!({"data": {field: {"success": false}}}))
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("test"),
    );
    for (field, error) in [
        (
            "issueArchive",
            client.archive_issue("iss-7").await.unwrap_err(),
        ),
        (
            "issueUnarchive",
            client.unarchive_issue("iss-7").await.unwrap_err(),
        ),
    ] {
        let error = error.downcast_ref::<CodedError>().expect("coded API error");
        assert!(error
            .to_string()
            .contains(&format!("{field} returned success=false")));
    }
}
