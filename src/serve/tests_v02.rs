//! HTTP API tests for the v0.2.0 endpoints, against the offline demo workspace.

use axum::http::{header, Method, StatusCode};
use serde_json::{json, Value};

use super::{
    tests::{spawn_demo_server, TestServer},
    ServePolicy,
};

const AUTH: &str = "Bearer demo-tok";

async fn server() -> TestServer {
    spawn_demo_server(Some("demo-tok"), ServePolicy::default()).await
}

/// Sends an authenticated request and returns the status with the JSON body.
async fn call(
    srv: &TestServer,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = srv
        .client
        .request(method.clone(), format!("{}{path}", srv.base_url))
        .header(header::AUTHORIZATION, AUTH);
    if let Some(body) = body {
        req = req.json(&body);
    }
    let resp = req.send().await.expect("send");
    let status = resp.status();
    let text = resp.text().await.expect("body");
    let parsed = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{method} {path} returned non-JSON ({e}): {text}"));
    (status, parsed)
}

async fn get(srv: &TestServer, path: &str) -> Value {
    let (status, body) = call(srv, Method::GET, path, None).await;
    assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
    assert_eq!(body["ok"], json!(true));
    body
}

#[tokio::test]
async fn inbox_lists_and_changes_notifications() {
    let srv = server().await;

    let all = get(&srv, "/api/v1/inbox").await;
    assert_eq!(all["count"], json!(5));
    assert_eq!(all["unread"], json!(3));
    assert_eq!(
        get(&srv, "/api/v1/inbox?unread=true").await["count"],
        json!(3)
    );

    let (status, read) = call(
        &srv,
        Method::PATCH,
        "/api/v1/inbox/ntf-1",
        Some(json!({ "read": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(read["notification"]["read_at"].is_string());
    assert_eq!(
        get(&srv, "/api/v1/inbox?unread=true").await["count"],
        json!(2)
    );

    // Snoozing hides the notification until asked for; `null` brings it back.
    let (status, snoozed) = call(
        &srv,
        Method::PATCH,
        "/api/v1/inbox/ntf-2",
        Some(json!({ "snoozed_until": "2999-01-01T00:00:00Z" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{snoozed}");
    assert_eq!(get(&srv, "/api/v1/inbox").await["count"], json!(4));
    assert_eq!(
        get(&srv, "/api/v1/inbox?snoozed=true").await["count"],
        json!(5)
    );
    let (status, back) = call(
        &srv,
        Method::PATCH,
        "/api/v1/inbox/ntf-2",
        Some(json!({ "snoozed_until": null })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(back["notification"]["snoozed_until_at"].is_null());
    assert_eq!(get(&srv, "/api/v1/inbox").await["count"], json!(5));

    for bad in [json!({}), json!({ "snoozed_until": "tomorrow" })] {
        let (status, body) = call(&srv, Method::PATCH, "/api/v1/inbox/ntf-2", Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"]["code"], json!("invalid_argument"));
    }

    let (status, archived) = call(&srv, Method::POST, "/api/v1/inbox/ntf-1/archive", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(archived["archived"], json!(true));
    assert_eq!(get(&srv, "/api/v1/inbox").await["count"], json!(4));
    let (status, missing) = call(&srv, Method::POST, "/api/v1/inbox/ntf-1/archive", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["error"]["code"], json!("not_found"));
}

#[tokio::test]
async fn projects_and_initiatives_round_trip() {
    let srv = server().await;

    let detail = get(&srv, "/api/v1/projects/proj-sqlite").await;
    assert_eq!(detail["project"]["name"], json!("Offline SQLite Sync"));
    assert_eq!(detail["milestones"].as_array().map(Vec::len), Some(3));
    assert_eq!(
        get(&srv, "/api/v1/projects/proj-sqlite/updates").await["count"],
        json!(2)
    );

    let (status, posted) = call(
        &srv,
        Method::POST,
        "/api/v1/projects/proj-sqlite/updates",
        Some(json!({ "body": "Search is in review.", "health": "at_risk" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{posted}");
    assert_eq!(posted["update"]["health"], json!("at_risk"));
    let after = get(&srv, "/api/v1/projects/proj-sqlite").await;
    assert_eq!(after["updates"].as_array().map(Vec::len), Some(3));
    assert_eq!(after["project"]["health"], json!("at_risk"));

    let (status, bad) = call(
        &srv,
        Method::POST,
        "/api/v1/projects/proj-sqlite/updates",
        Some(json!({ "body": "x", "health": "fine" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(bad["error"]["code"], json!("invalid_argument"));

    let (status, created) = call(
        &srv,
        Method::POST,
        "/api/v1/projects",
        Some(json!({ "name": "HTTP Demo", "teams": ["ENG"], "status": "planned" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["project"]["id"].as_str().expect("project id");
    assert_eq!(get(&srv, "/api/v1/projects").await["count"], json!(4));

    let (status, patched) = call(
        &srv,
        Method::PATCH,
        &format!("/api/v1/projects/{id}"),
        Some(json!({ "target_date": "2027-01-31", "lead": "Alex Kim" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["project"]["target_date"], json!("2027-01-31"));
    assert_eq!(patched["project"]["lead_name"], json!("Alex Kim"));

    assert_eq!(get(&srv, "/api/v1/initiatives").await["count"], json!(2));
    let initiative = get(&srv, "/api/v1/initiatives/init-offline").await;
    assert_eq!(initiative["projects"].as_array().map(Vec::len), Some(2));
    let (status, _) = call(&srv, Method::GET, "/api/v1/initiatives/nope", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn documents_and_views_round_trip() {
    let srv = server().await;

    let list = get(&srv, "/api/v1/documents").await;
    assert_eq!(list["count"], json!(3));
    assert!(
        list["documents"][0]["content"].is_null(),
        "lists leave content out"
    );
    assert_eq!(
        get(&srv, "/api/v1/documents?project=proj-sqlite").await["count"],
        json!(1)
    );
    assert_eq!(
        get(&srv, "/api/v1/documents?q=sync").await["hits"][0]["document"]["slug_id"],
        json!("sync-design")
    );

    let doc = get(&srv, "/api/v1/documents/sync-design").await;
    assert!(doc["document"]["content"]
        .as_str()
        .is_some_and(|c| !c.is_empty()));

    let (status, created) = call(
        &srv,
        Method::POST,
        "/api/v1/documents",
        Some(json!({ "title": "Notes", "project": "proj-sqlite", "content": "hello" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["document"]["id"].as_str().expect("document id");

    let (status, patched) = call(
        &srv,
        Method::PATCH,
        &format!("/api/v1/documents/{id}"),
        Some(json!({ "content": "## Updated" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["document"]["title"], json!("Notes"));
    let reread = get(&srv, &format!("/api/v1/documents/{id}?refresh=true")).await;
    assert_eq!(reread["document"]["content"], json!("## Updated"));

    let (status, empty) = call(
        &srv,
        Method::PATCH,
        &format!("/api/v1/documents/{id}"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(empty["error"]["code"], json!("invalid_argument"));

    assert_eq!(get(&srv, "/api/v1/views").await["count"], json!(3));
    let urgent = get(&srv, "/api/v1/views/view-urgent/issues").await;
    let issues = urgent["issues"].as_array().expect("issues");
    assert!(!issues.is_empty() && issues.iter().all(|i| i["priority"] == json!(1)));
}

#[tokio::test]
async fn issue_relations_attachments_reactions_and_batch() {
    let srv = server().await;

    let detail = get(&srv, "/api/v1/issues/ENG-1?refresh=true").await;
    assert_eq!(detail["relations"].as_array().map(Vec::len), Some(1));
    assert_eq!(detail["attachments"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        get(&srv, "/api/v1/issues/ENG-1/relations").await["count"],
        json!(1)
    );

    // ENG-3 starts with one relation of its own.
    assert_eq!(
        get(&srv, "/api/v1/issues/ENG-3/relations").await["count"],
        json!(1)
    );
    let (status, linked) = call(
        &srv,
        Method::POST,
        "/api/v1/issues/ENG-3/relations",
        Some(json!({ "kind": "blocked_by", "other": "ENG-4" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{linked}");
    let relation_id = linked["relation"]["id"].as_str().expect("relation id");
    // The link shows from both sides.
    assert_eq!(
        get(&srv, "/api/v1/issues/ENG-4/relations").await["relations"][0]["kind"],
        json!("blocks")
    );
    let (status, removed) = call(
        &srv,
        Method::DELETE,
        &format!("/api/v1/issues/ENG-3/relations/{relation_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{removed}");
    assert_eq!(
        get(&srv, "/api/v1/issues/ENG-3/relations").await["count"],
        json!(1)
    );
    let (status, bad) = call(
        &srv,
        Method::POST,
        "/api/v1/issues/ENG-3/relations",
        Some(json!({ "kind": "nope", "other": "ENG-4" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(bad["error"]["code"], json!("invalid_argument"));

    let (status, attached) = call(
        &srv,
        Method::POST,
        "/api/v1/issues/ENG-3/attachments",
        Some(json!({ "url": "https://example.com/spec", "title": "Spec" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{attached}");
    let attachment_id = attached["attachment"]["id"]
        .as_str()
        .expect("attachment id");
    assert_eq!(
        get(&srv, "/api/v1/issues/ENG-3/attachments").await["count"],
        json!(1)
    );
    let (status, _) = call(
        &srv,
        Method::DELETE,
        &format!("/api/v1/issues/ENG-3/attachments/{attachment_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        get(&srv, "/api/v1/issues/ENG-3/attachments").await["count"],
        json!(0)
    );

    let (status, reaction) = call(
        &srv,
        Method::POST,
        "/api/v1/issues/ENG-3/reactions",
        Some(json!({ "emoji": "+1" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{reaction}");
    assert_eq!(reaction["reaction"]["emoji"], json!("+1"));

    let (status, batch) = call(
        &srv,
        Method::POST,
        "/api/v1/issues/batch",
        Some(json!({ "ids": ["ENG-3", "ENG-4"], "priority": 1, "due_date": "2027-02-01" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{batch}");
    assert_eq!(batch["count"], json!(2));
    assert_eq!(batch["issues"][1]["due_date"], json!("2027-02-01"));

    // Create and patch take a due date; `none` clears it.
    let (status, created) = call(
        &srv,
        Method::POST,
        "/api/v1/issues",
        Some(json!({ "team": "ENG", "title": "Due soon", "parent": "ENG-2", "due_date": "2027-03-01" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["issue"]["due_date"], json!("2027-03-01"));
    let key = created["issue"]["identifier"].as_str().expect("identifier");
    let (_, cleared) = call(
        &srv,
        Method::PATCH,
        &format!("/api/v1/issues/{key}"),
        Some(json!({ "due_date": "none" })),
    )
    .await;
    assert!(cleared["issue"]["due_date"].is_null(), "{cleared}");

    let (status, _) = call(
        &srv,
        Method::POST,
        &format!("/api/v1/issues/{key}/archive"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, restored) = call(
        &srv,
        Method::POST,
        &format!("/api/v1/issues/{key}/unarchive"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restored["archived"], json!(false));
}
