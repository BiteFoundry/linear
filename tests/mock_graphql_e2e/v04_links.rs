use std::{path::Path, process::Command, sync::Arc};

use linear_cli::{config::db_path_in, storage::Storage};
use serde_json::{json, Value};

use super::support::{empty_sync_data, wire_issue_json, MockGraphQlServer, MockResponse};

const PR: &str = "https://github.example/acme/widget/pull/42";
const DATE: &str = "2026-12-01T10:00:00Z";

async fn cli(server: &MockGraphQlServer, dir: &Path, args: &[&str], success: bool) -> Value {
    let endpoint = server.endpoint.clone();
    let dir = dir.to_owned();
    let args: Vec<_> = args.iter().map(|arg| arg.to_string()).collect();
    let output = tokio::task::spawn_blocking(move || {
        Command::new(env!("CARGO_BIN_EXE_linear"))
            .env("LINEAR_API_KEY", "mock")
            .env("LINEAR_API_URL", endpoint)
            .arg("--config-dir")
            .arg(dir)
            .arg("--json")
            .args(args)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(output.status.success(), success, "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[tokio::test]
async fn attachments_for_url_pages_and_title_update_preserves_metadata() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        assert!(query.contains("metadata"));
        let vars = &req.body["variables"];
        let mut attachment = json!({"id":"att-1","title":"Original","url":PR,
            "sourceType":"github","metadata":{"pr":42,"state":"merged"}});
        let data = if query.contains("attachmentsForURL(") {
            assert!(query.contains("first: 50"));
            if vars["url"] != PR {
                assert_eq!(vars["includeArchived"], false);
                json!({"attachmentsForURL":{"nodes":[],"pageInfo":{"hasNextPage":false}}})
            } else {
                assert_eq!(vars["includeArchived"], true);
                let page = if vars["after"].is_null() { 1 } else {
                    assert_eq!(vars["after"], "next");
                    2
                };
                attachment["id"] = json!(format!("att-{page}"));
                attachment["issue"] = wire_issue_json(&format!("issue-{page}"), &format!("ENG-{page}"), "Linked", DATE);
                json!({"attachmentsForURL":{"nodes":[attachment],"pageInfo":{"hasNextPage":page == 1,"endCursor":"next"}}})
            }
        } else {
            assert!(query.contains("attachmentUpdate(id: $id, input: { title: $title })"));
            assert_eq!(vars, &json!({"id":"att-1","title":"Renamed"}));
            attachment["title"] = vars["title"].clone();
            attachment["issue"] = json!({"id":"issue-1"});
            json!({"attachmentUpdate":{"success":true,"attachment":attachment}})
        };
        MockResponse::ok(json!({"data":data}))
    })).await;
    let dir = tempfile::tempdir().unwrap();
    let matched = cli(
        &server,
        dir.path(),
        &["issues", "from-url", PR, "--include-archived"],
        true,
    )
    .await;
    assert_eq!(matched["count"], 2);
    assert_eq!(matched["issues"][1]["identifier"], "ENG-2");
    assert_eq!(matched["attachments"][1]["issue_id"], "issue-2");
    let empty = cli(
        &server,
        dir.path(),
        &["issues", "from-url", "https://example.test/empty"],
        true,
    )
    .await;
    assert_eq!(empty["attachments"], json!([]));
    let renamed = cli(
        &server,
        dir.path(),
        &["issues", "attachment-title", "att-1", "--title", "Renamed"],
        true,
    )
    .await;
    assert_eq!(renamed["attachment"]["title"], "Renamed");
    assert_eq!(renamed["attachment"]["source_type"], "github");
    let cache = Storage::open(db_path_in(&dir.path().join("data"), None)).unwrap();
    let conn = rusqlite::Connection::open(db_path_in(&dir.path().join("data"), None)).unwrap();
    let metadata: String = conn
        .query_row(
            "SELECT metadata_json FROM issue_attachments WHERE id='att-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&metadata).unwrap(),
        json!({"pr":42,"state":"merged"})
    );
    assert_eq!(cache.count_issues().unwrap(), 0);
    assert_eq!(server.requests().len(), 4);
}

#[tokio::test]
async fn create_issue_document_and_list_by_issue() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        let data = if query.contains("documentCreate(") {
            assert_eq!(req.body["variables"]["input"], json!({"title":"Design","content":"# Body","issueId":"issue-1"}));
            assert!(query.contains("issue { id identifier }"));
            json!({"documentCreate":{"success":true,"document":{"id":"doc-1","title":"Design","issue":{"id":"issue-1","identifier":"ENG-1"}}}})
        } else if query.contains("query IssueDetail") {
            let key = req.body["variables"]["id"].as_str().unwrap();
            let id = if key == "ENG-1" { "issue-1" } else { "issue-2" };
            json!({"issue":wire_issue_json(id, key, "Linked", DATE)})
        } else {
            empty_sync_data()
        };
        MockResponse::ok(json!({"data": data}))
    })).await;
    let dir = tempfile::tempdir().unwrap();
    let create = [
        "documents",
        "create",
        "--issue",
        "ENG-1",
        "--title",
        "Design",
        "--body",
        "# Body",
    ];
    let doc = cli(&server, dir.path(), &create, true).await;
    let before = server.requests().len();
    let mut both = create.to_vec();
    both.extend(["--project", "Roadmap"]);
    cli(&server, dir.path(), &both, false).await;
    cli(
        &server,
        dir.path(),
        &["documents", "create", "--title", "Missing target"],
        false,
    )
    .await;
    assert_eq!(server.requests().len(), before);
    assert_eq!(doc["document"]["issue_id"], "issue-1");
    let list = cli(
        &server,
        dir.path(),
        &["documents", "list", "--issue", "ENG-1"],
        true,
    )
    .await;
    assert_eq!(list["documents"][0]["id"], "doc-1");
    let other = cli(
        &server,
        dir.path(),
        &["documents", "list", "--issue", "ENG-2"],
        true,
    )
    .await;
    assert_eq!(other["count"], 0);
}

#[tokio::test]
async fn project_link_mutations_and_workspace_label_update_cache_with_guards() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        let vars = &req.body["variables"];
        let data = if query.contains("query WorkspaceMetadata") {
            json!({"teams":{"nodes":[{"id":"t","key":"ENG","name":"Engineering"}]},
                "projects":{"nodes":[{"id":"p1","name":"First"},{"id":"p2","name":"Second"}]}})
        } else if query.contains("query ProjectDetail") {
            assert_eq!(vars["id"], "p2");
            json!({"project":{"id":"p2","name":"Second"}})
        } else if query.contains("entityExternalLinkCreate(") {
            assert_eq!(vars, &json!({"projectId":"p1","label":"Docs","url":"https://example.test"}));
            json!({"entityExternalLinkCreate":{"success":true,"entityExternalLink":{"id":"l1","label":"Docs","url":"https://example.test"}}})
        } else if query.contains("entityExternalLinkUpdate(") {
            assert_eq!(vars, &json!({"id":"l1","input":{"label":"Updated"}}));
            json!({"entityExternalLinkUpdate":{"success":true,"entityExternalLink":{"id":"l1","label":"Updated","url":"https://example.test"}}})
        } else if query.contains("entityExternalLinkDelete(") {
            assert_eq!(vars["id"], "l1");
            json!({"entityExternalLinkDelete":{"success":true,"entityId":"l1"}})
        } else if query.contains("projectLabelCreate(") {
            assert_eq!(vars["input"], json!({"name":"Launch","color":"#123456"}));
            json!({"projectLabelCreate":{"success":true,"projectLabel":{"id":"pl1","name":"Launch","color":"#123456"}}})
        } else {
            empty_sync_data()
        };
        MockResponse::ok(json!({"data":data}))
    })).await;
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    cli(
        &server,
        dir,
        &[
            "projects",
            "link",
            "add",
            "First",
            "--label",
            "Docs",
            "--url",
            "https://example.test",
        ],
        true,
    )
    .await;
    let cache = Storage::open(db_path_in(&dir.join("data"), None)).unwrap();
    let links = || {
        cache
            .get_project_detail("p1")
            .unwrap()
            .unwrap()
            .overview
            .external_links
    };
    assert_eq!(links()[0].label, "Docs");
    cli(
        &server,
        dir,
        &[
            "projects", "link", "edit", "First", "l1", "--label", "Updated",
        ],
        true,
    )
    .await;
    assert_eq!(links()[0].label, "Updated");

    let before = server.requests().len();
    let missing = cli(
        &server,
        dir,
        &["projects", "link", "delete", "First", "l1"],
        false,
    )
    .await;
    assert!(missing.to_string().contains("--confirm"));
    assert_eq!(server.requests().len(), before);
    let wrong = cli(
        &server,
        dir,
        &["projects", "link", "delete", "Second", "l1", "--confirm"],
        false,
    )
    .await;
    assert!(wrong.to_string().contains("does not belong"));
    assert_eq!(server.requests().len(), before + 1);
    cli(
        &server,
        dir,
        &["projects", "link", "delete", "First", "l1", "--confirm"],
        true,
    )
    .await;
    assert!(links().is_empty());

    cli(
        &server,
        dir,
        &[
            "projects", "labels", "create", "--name", "Launch", "--color", "#123456",
        ],
        true,
    )
    .await;
    assert_eq!(cache.list_project_labels().unwrap()[0].name, "Launch");
}

#[tokio::test]
async fn members_reports_cached_workload_including_zero_and_excluding_closed() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        let data = if query.contains("query WorkspaceMetadata") {
            json!({"teams":{"nodes":[{"id":"t","key":"ENG","name":"Engineering"}]},
                "users":{"nodes":[{"id":"usr-1","name":"alex","displayName":"Alex","active":true},
                                  {"id":"usr-2","name":"zero","displayName":"Zero","active":false}]}})
        } else {
            let open = wire_issue_json("open", "ENG-1", "Open", DATE);
            let mut archived = wire_issue_json("archived", "ENG-4", "Archived", DATE);
            archived["archivedAt"] = json!(DATE);
            let mut completed = wire_issue_json("done", "ENG-2", "Done", DATE);
            completed["state"]["type"] = json!("completed");
            let mut canceled = wire_issue_json("cancel", "ENG-3", "Canceled", DATE);
            canceled["state"]["type"] = json!("canceled");
            let mut data = empty_sync_data();
            data["issues"]["nodes"] = json!([open, completed, canceled, archived]);
            data
        };
        MockResponse::ok(json!({"data":data}))
    })).await;
    let dir = tempfile::tempdir().unwrap();
    let result = cli(&server, dir.path(), &["members"], true).await;
    assert_eq!(result["count"], 2);
    assert_eq!(result["members"][0]["cached_open_issues"], 1);
    assert_eq!(result["members"][1]["cached_open_issues"], 0);
    assert!(result["members"][0].get("email").is_none());
    let found = cli(&server, dir.path(), &["members", "Zero"], true).await;
    assert_eq!(found["members"][0]["id"], "usr-2");
}
