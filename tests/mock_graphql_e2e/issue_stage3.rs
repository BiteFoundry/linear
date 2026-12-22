use std::sync::Arc;

use linear_cli::{
    auth::LinearCredentials,
    service::{CreateIssueRequest, LinearService},
    storage::Storage,
    sync::bootstrap_workspace,
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, wire_issue_json, MockGraphQlServer, MockResponse};

const TIME: &str = "2026-12-01T09:00:00Z";
const ASSET: &str = "https://uploads.linear.app/mock/file.txt";
const BYTES: &[u8] = b"attachment content\n";

fn template() -> Value {
    json!({
        "id": "tpl-1", "name": "Bug", "description": "Triage a bug",
        "templateData": json!({"title":"Report bug","description":"Steps","priority":2,"labelIds":["lbl-1"]}).to_string(),
        "team":{"id":"team-eng"}, "sortOrder": 0.0
    })
}

fn issue() -> Value {
    let mut issue = wire_issue_json("iss-1", "ENG-1", "Bug", TIME);
    issue["branchName"] = json!("alex/eng-1-bug");
    issue
}

fn comment(resolved: bool) -> Value {
    json!({
        "id":"cmt-1","body":"Root comment","issue":{"id":"iss-1"},"createdAt":TIME,"updatedAt":TIME,
        "resolvedAt":resolved.then_some(TIME),
        "resolvingUser":resolved.then(|| json!({"name":"Alexander","displayName":"Alex"}))
    })
}

fn stage3_payload(body: &Value) -> Value {
    let query = body["query"].as_str().unwrap();
    let vars = &body["variables"];
    if query.contains("WorkspaceMetadata") {
        assert!(query.contains("templates {"));
        assert!(query.contains("users(first: 250)"));
        let fields = query.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            fields.contains("users(first: 250) { nodes { id name displayName email active url }")
        );
        json!({
            "teams":{"nodes":[{"id":"team-eng","key":"ENG","name":"Engineering"}]},
            "users":{"nodes":[{"id":"usr-1","name":"Alex","url":"https://linear.app/acme/profiles/alex"}]},
            "templates":[template()]
        })
    } else if query.contains("query Templates") {
        assert!(query.contains("templates {"));
        assert!(!query.contains("templates("));
        assert!(body.get("variables").is_none());
        json!({"templates":[template()]})
    } else if query.contains("issueVcsBranchSearch") {
        assert!(query.contains("issueVcsBranchSearch(branchName: $branch)"));
        json!({"issueVcsBranchSearch":(vars["branch"] == "alex/eng-1-bug").then(issue)})
    } else if query.contains("IssueHistory") {
        assert_eq!(vars, &json!({"id":"ENG-1","limit":12}));
        assert!(query.contains("history(first: $limit)"));
        json!({"issue":{"history":{"nodes":[{
            "id":"h-1","createdAt":TIME,"actor":{"name":"Alexander","displayName":"Alex"},
            "fromState":{"name":"Todo"},"toState":{"name":"In Progress"},
            "fromAssignee":{"name":"Lee"},"fromPriority":0,"toPriority":1,
            "toCycle":{"number":7,"name":null},"toProject":{"name":"Core"},
            "fromTitle":"Old","toTitle":"New","addedLabels":[{"name":"bug"}],
            "removedLabels":[{"name":"perf"}],"archived":false,"trashed":true
        }]}}})
    } else if query.contains("IssueDetail") {
        assert!(
            query.contains("resolvedAt") && query.contains("resolvingUser { name displayName }")
        );
        let mut issue = issue();
        issue["comments"] = json!({"nodes":[comment(true)]});
        json!({"issue":issue})
    } else if query.contains("commentResolve") || query.contains("commentUnresolve") {
        let resolved = query.contains("commentResolve");
        let field = if resolved {
            "commentResolve"
        } else {
            "commentUnresolve"
        };
        assert_eq!(vars, &json!({"id":"cmt-1"}));
        json!({field:{"success":true,"comment":comment(resolved)}})
    } else if query.contains("issueCreate") {
        assert_eq!(vars["input"]["templateId"], "tpl-1");
        json!({"issueCreate":{"success":true,"issue":issue()}})
    } else {
        panic!("unexpected operation {query}");
    }
}

#[tokio::test]
async fn stage3_reads_and_comment_resolution_through_service_and_cache() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        MockResponse::ok(json!({"data":stage3_payload(&req.body)}))
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_stage3"),
    );
    let storage = Storage::open_in_memory().unwrap();
    let service = LinearService::live_with(client.clone(), storage.clone());

    bootstrap_workspace(&client, &storage).await.unwrap();
    let cached = storage.list_templates().unwrap();
    assert_eq!(cached[0].defaults().label_ids.unwrap(), ["lbl-1"]);
    assert_eq!(
        storage.list_users().unwrap()[0].url.as_deref(),
        Some("https://linear.app/acme/profiles/alex")
    );
    assert_eq!(service.list_templates(Some("ENG")).await.unwrap(), cached);
    service
        .create_issue(&CreateIssueRequest {
            team: "ENG".into(),
            title: "Report bug".into(),
            template_id: Some(cached[0].id.clone()),
            ..Default::default()
        })
        .await
        .unwrap();

    let found = service
        .current_branch_issue(Some("alex/eng-1-bug"))
        .await
        .unwrap();
    assert_eq!(found.identifier, "ENG-1");
    assert_eq!(storage.get_issue("ENG-1").unwrap().unwrap(), found);
    assert!(service
        .current_branch_issue(Some("unlinked"))
        .await
        .is_err());

    let entries = service.get_issue_history("ENG-1", 12).await.unwrap();
    assert_eq!(
        (&entries[0].actor[..], &entries[0].created_at[..]),
        ("Alex", TIME)
    );
    assert_eq!(
        entries[0].changes,
        [
            "Changed status: Todo → In Progress",
            "Changed assignee: Lee → None",
            "Changed cycle: None → Cycle 7",
            "Changed project: None → Core",
            "Changed priority: No priority → Urgent",
            "Changed title: Old → New",
            "Added label bug",
            "Removed label perf",
            "Unarchived issue",
            "Moved issue to trash",
        ]
    );

    // Resolving by ID works before this issue's comments have been opened or cached.
    assert!(storage.get_comment("cmt-1").unwrap().is_none());
    service.set_comment_resolved("cmt-1", true).await.unwrap();
    let cached_comment = storage.get_comment("cmt-1").unwrap().unwrap();
    assert_eq!(cached_comment.resolved_at.as_deref(), Some(TIME));
    assert_eq!(cached_comment.resolving_user_name.as_deref(), Some("Alex"));
    let refreshed = service.refresh_issue("ENG-1").await.unwrap();
    assert_eq!(refreshed.comments[0], cached_comment);
    service.set_comment_resolved("cmt-1", false).await.unwrap();
    assert!(storage
        .get_comment("cmt-1")
        .unwrap()
        .unwrap()
        .resolved_at
        .is_none());
}

#[tokio::test]
async fn file_upload_puts_bytes_with_signed_headers_before_creating_attachment() {
    let put = MockGraphQlServer::start(Arc::new(|req| {
        assert_eq!(req.request_line, "PUT /graphql HTTP/1.1");
        assert_eq!(req.raw_body.as_bytes(), BYTES);
        assert_eq!(req.headers["x-upload-ticket"], "ticket");
        assert_eq!(req.headers["content-type"], "text/plain");
        assert!(req.auth_header.is_none());
        MockResponse::ok(json!({}))
    }))
    .await;
    let recorded = Arc::clone(&put.recorded);
    let put_url = put.endpoint.clone();
    let gql = MockGraphQlServer::start(Arc::new(move |req| {
        let query = req.body["query"].as_str().unwrap();
        let vars = &req.body["variables"];
        let data = if query.contains("IssueDetail") {
            json!({"issue":issue()})
        } else if query.contains("fileUpload(") {
            assert_eq!(vars, &json!({"contentType":"text/plain","filename":"file.txt","size":BYTES.len()}));
            assert!(recorded.lock().unwrap().is_empty());
            json!({"fileUpload":{"success":true,"uploadFile":{
                "uploadUrl":put_url,"assetUrl":ASSET,
                "headers":[{"key":"x-upload-ticket","value":"ticket"},{"key":"Content-Type","value":"text/plain"}]
            }}})
        } else if query.contains("attachmentCreate(") {
            assert_eq!(recorded.lock().unwrap().len(), 1);
            assert_eq!(vars["input"], json!({"issueId":"iss-1","title":"file.txt","url":ASSET}));
            json!({"attachmentCreate":{"success":true,"attachment":{
                "id":"att-1","title":"file.txt","url":ASSET,"createdAt":TIME
            }}})
        } else {
            panic!("unexpected operation {query}");
        };
        MockResponse::ok(json!({"data":data}))
    })).await;
    let client = client_with_credentials(
        &gql.endpoint,
        LinearCredentials::personal_api_key("lin_api_stage3"),
    );
    let storage = Storage::open_in_memory().unwrap();
    let service = LinearService::live_with(client, storage.clone());
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("file.txt");
    std::fs::write(&path, BYTES).unwrap();
    let attachment = service
        .upload_attachment("ENG-1", &path, None)
        .await
        .unwrap();
    assert_eq!(attachment.url, ASSET);
    assert_eq!(
        storage
            .get_issue_detail("iss-1")
            .unwrap()
            .unwrap()
            .attachments,
        [attachment]
    );
}
