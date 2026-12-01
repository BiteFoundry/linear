//! Documents, initiatives, and custom views (Wave L2-1f).

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use linear_cli::{
    auth::LinearCredentials,
    models::{CodedError, ProjectHealth},
    service::{CreateDocumentRequest, LinearService, UpdateDocumentRequest},
    storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{
    client_with_credentials, empty_sync_data, wire_issue_json, MockGraphQlServer, MockResponse,
};

fn nodes(items: Value) -> Value {
    json!({ "nodes": items, "pageInfo": { "hasNextPage": false, "endCursor": null } })
}

fn wire_document(id: &str, title: &str, content: &str, updated_at: &str) -> Value {
    json!({
        "id": id,
        "title": title,
        "content": content,
        "icon": null,
        "slugId": format!("{id}-slug"),
        "url": format!("https://linear.app/acme/document/{id}"),
        "createdAt": "2026-11-10T09:00:00.000Z",
        "updatedAt": updated_at,
        "archivedAt": null,
        "trashed": false,
        "creator": { "name": "alex", "displayName": "Alex Kim" },
        "project": { "id": "proj-1", "name": "Offline Sync" },
        "initiative": null
    })
}

fn first_documents() -> Value {
    let mut guide = wire_document(
        "doc-2",
        "온보딩 가이드",
        "새로 합류한 분을 위한 첫 주 안내입니다.",
        "2026-11-20T08:00:00.000Z",
    );
    guide["project"] = Value::Null;
    json!([
        wire_document(
            "doc-1",
            "Sync design",
            "# Sync design\n\n커서는 updatedAt 기준으로 저장한다.",
            "2026-11-28T10:00:00.000Z"
        ),
        guide
    ])
}

fn changed_documents() -> Value {
    let mut trashed = wire_document("doc-2", "온보딩 가이드", "", "2026-12-01T07:00:00.000Z");
    trashed["trashed"] = json!(true);
    json!([
        wire_document(
            "doc-1",
            "Sync design v2",
            "Rewritten",
            "2026-12-01T08:00:00.000Z"
        ),
        trashed
    ])
}

fn metadata() -> Value {
    json!({
        "teams": nodes(json!([{ "id": "team-eng", "key": "ENG", "name": "Engineering",
            "description": null, "color": "#5E6AD2" }])),
        "workflowStates": nodes(json!([])),
        "cycles": nodes(json!([])),
        "projects": nodes(json!([{ "id": "proj-1", "name": "Offline Sync", "progress": 0.5,
            "status": { "name": "In Progress", "type": "started" } }])),
        "issueLabels": nodes(json!([])),
        "users": nodes(json!([]))
    })
}

/// Mock workspace whose "My bugs" view loses an issue once `shrunk` is set.
async fn start_knowledge_server(shrunk: Arc<AtomicBool>) -> MockGraphQlServer {
    MockGraphQlServer::start(Arc::new(move |req| {
        let query = req.body["query"].as_str().unwrap_or_default();
        let input = &req.body["variables"]["input"];
        let data = if query.contains("query DocumentsPage") {
            json!({ "documents": nodes(first_documents()) })
        } else if query.contains("query DocumentsDelta") {
            json!({ "documents": nodes(changed_documents()) })
        } else if query.contains("query DocumentDetail") {
            json!({ "document":
                wire_document("doc-1", "Sync design v2", "Fresh", "2026-12-01T09:00:00.000Z") })
        } else if query.contains("mutation CreateDocument") {
            json!({ "documentCreate": { "success": true, "document": wire_document(
                "doc-new",
                input["title"].as_str().unwrap_or_default(),
                input["content"].as_str().unwrap_or_default(),
                "2026-12-01T10:00:00.000Z"
            ) } })
        } else if query.contains("mutation UpdateDocument") {
            json!({ "documentUpdate": { "success": true, "document": wire_document(
                "doc-1",
                "Sync design v2",
                input["content"].as_str().unwrap_or_default(),
                "2026-12-01T11:00:00.000Z"
            ) } })
        } else if query.contains("query Initiatives") {
            json!({ "initiatives": nodes(json!([{
                "id": "init-1", "name": "Offline-first terminal", "description": "",
                "status": "Active", "health": "atRisk", "targetDate": "2027-01-31",
                "url": "https://linear.app/acme/initiative/init-1",
                "owner": { "name": "alex", "displayName": "Alex Kim" },
                "projects": { "nodes": [{ "id": "proj-1" }, { "id": "proj-elsewhere" }] }
            }])) })
        } else if query.contains("query CustomViews") {
            json!({ "customViews": nodes(json!([
                { "id": "view-2", "name": "Roadmap", "description": null, "icon": null,
                  "color": null, "shared": true, "modelName": "Project", "team": null,
                  "owner": { "name": "alex", "displayName": "Alex Kim" } },
                { "id": "view-1", "name": "My bugs", "description": "Open bugs", "icon": "Bug",
                  "color": "#EB5757", "shared": false, "modelName": "Issue",
                  "team": { "id": "team-eng" }, "owner": null }
            ])) })
        } else if query.contains("query ViewIssues") {
            let mut issues = vec![
                wire_issue_json("iss-2", "ENG-2", "Second", "2026-11-30T11:00:00Z"),
                wire_issue_json("iss-1", "ENG-1", "First", "2026-11-30T10:00:00Z"),
            ];
            if shrunk.load(Ordering::SeqCst) {
                issues.remove(0);
            }
            json!({ "customView": { "issues": { "nodes": issues } } })
        } else if query.contains("WorkspaceMetadata") {
            metadata()
        } else {
            empty_sync_data()
        };
        MockResponse::ok(json!({ "data": data }))
    }))
    .await
}

/// Variables of the most recent request whose query contains `marker`.
fn variables_of(server: &MockGraphQlServer, marker: &str) -> Value {
    server
        .requests()
        .iter()
        .rev()
        .find(|r| r.body["query"].as_str().is_some_and(|q| q.contains(marker)))
        .unwrap_or_else(|| panic!("no request containing {marker}"))
        .body["variables"]
        .clone()
}

fn count_of(server: &MockGraphQlServer, marker: &str) -> usize {
    server
        .requests()
        .iter()
        .filter(|r| r.body["query"].as_str().is_some_and(|q| q.contains(marker)))
        .count()
}

fn code_of(err: &anyhow::Error) -> &'static str {
    err.downcast_ref::<CodedError>()
        .expect("a coded error")
        .code()
}

async fn live_service(server: &MockGraphQlServer) -> LinearService {
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_knowledge"),
    );
    LinearService::live_with(client, Storage::open_in_memory().expect("storage"))
}

#[tokio::test]
async fn documents_sync_incrementally_and_are_searchable_and_writable() {
    let server = start_knowledge_server(Arc::new(AtomicBool::new(false))).await;
    let service = live_service(&server).await;

    let summary = service.sync_now().await.expect("first sync");
    assert_eq!(summary.documents, 2);

    // Lists leave the content out; reading one document brings it.
    let listed = service.list_documents(None).await.expect("list");
    let titles: Vec<&str> = listed.iter().map(|d| d.title.as_str()).collect();
    assert_eq!(titles, ["Sync design", "온보딩 가이드"]);
    assert!(listed.iter().all(|d| d.content.is_none()));
    assert_eq!(
        service
            .list_documents(Some("offline"))
            .await
            .expect("by project")
            .len(),
        1
    );
    let guide = service.get_document("doc-2-slug").await.expect("by slug");
    assert!(guide
        .content
        .as_deref()
        .is_some_and(|c| c.contains("첫 주")));
    assert_eq!(guide.project_id, None);

    // Search covers titles and content, in Korean as well.
    let hits = service.search_documents("커서", 10).await.expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].document.id, "doc-1");
    assert!(hits[0].snippet.contains("커서"));
    assert!(hits[0].document.content.is_none());
    let by_words = service
        .search_documents("DESIGN sync", 10)
        .await
        .expect("search");
    assert_eq!(by_words[0].document.id, "doc-1");
    assert!(service
        .search_documents("nothing here", 10)
        .await
        .expect("search")
        .is_empty());

    // The next sync asks only for what changed and drops the trashed document.
    let summary = service.sync_now().await.expect("second sync");
    assert_eq!(summary.documents, 1);
    assert_eq!(
        variables_of(&server, "query DocumentsDelta")["updatedAfter"],
        json!("2026-11-28T10:00:00.000Z")
    );
    assert_eq!(
        service.get_document("doc-1").await.expect("doc").title,
        "Sync design v2"
    );
    let gone = service.get_document("doc-2").await.expect_err("trashed");
    assert_eq!(code_of(&gone), "not_found");
    service.sync_now().await.expect("third sync");
    assert_eq!(
        variables_of(&server, "query DocumentsDelta")["updatedAfter"],
        json!("2026-12-01T08:00:00.000Z")
    );

    let fresh = service
        .refresh_document("Sync design v2")
        .await
        .expect("refresh");
    assert_eq!(
        variables_of(&server, "query DocumentDetail")["id"],
        json!("doc-1")
    );
    assert_eq!(fresh.content.as_deref(), Some("Fresh"));

    let created = service
        .create_document(&CreateDocumentRequest {
            title: "  Spec  ".into(),
            content: Some("# Spec".into()),
            project: "offline sync".into(),
        })
        .await
        .expect("create");
    assert_eq!(
        variables_of(&server, "mutation CreateDocument")["input"],
        json!({ "title": "Spec", "content": "# Spec", "projectId": "proj-1" })
    );
    let cached = service.get_document(&created.id).await.expect("cached");
    assert_eq!(cached.content.as_deref(), Some("# Spec"));

    let updated = service
        .update_document(
            "doc-1",
            &UpdateDocumentRequest {
                content: Some("New body".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update");
    assert_eq!(
        variables_of(&server, "mutation UpdateDocument"),
        json!({ "id": "doc-1", "input": { "content": "New body" } })
    );
    assert_eq!(updated.content.as_deref(), Some("New body"));

    let nothing = service
        .update_document("doc-1", &UpdateDocumentRequest::default())
        .await
        .expect_err("nothing to update");
    assert_eq!(code_of(&nothing), "invalid_argument");
    let no_project = service
        .create_document(&CreateDocumentRequest {
            title: "Orphan".into(),
            project: "no such project".into(),
            ..Default::default()
        })
        .await
        .expect_err("unknown project");
    assert_eq!(code_of(&no_project), "not_found");
    assert_eq!(count_of(&server, "mutation CreateDocument"), 1);
}

#[tokio::test]
async fn initiatives_and_custom_views_mirror_linear_and_cache_view_issues() {
    let shrunk = Arc::new(AtomicBool::new(false));
    let server = start_knowledge_server(Arc::clone(&shrunk)).await;
    let service = live_service(&server).await;

    // Reading without an explicit sync fetches everything once.
    let views = service.list_custom_views().await.expect("views");
    let view_names: Vec<&str> = views.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(view_names, ["My bugs", "Roadmap"]);
    assert_eq!(views[0].team_id.as_deref(), Some("team-eng"));
    assert!(views[1].shared);
    assert_eq!(
        service.list_initiatives().await.expect("initiatives").len(),
        1
    );
    assert_eq!(count_of(&server, "query CustomViews"), 1);

    let detail = service
        .get_initiative("offline-first")
        .await
        .expect("initiative");
    assert_eq!(detail.initiative.status, "active");
    assert_eq!(detail.initiative.health, Some(ProjectHealth::AtRisk));
    assert_eq!(detail.initiative.description, None);
    assert_eq!(detail.initiative.project_ids.len(), 2);
    let project_names: Vec<&str> = detail.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(project_names, ["Offline Sync"]);

    // A view's issues are fetched once, kept in Linear's order, and then read from the cache.
    let ids = |issues: &[linear_cli::models::LinearIssue]| -> Vec<String> {
        issues.iter().map(|i| i.id.clone()).collect()
    };
    let first = service.get_view_issues("bugs").await.expect("view issues");
    assert_eq!(ids(&first), ["iss-2", "iss-1"]);
    assert_eq!(
        variables_of(&server, "query ViewIssues"),
        json!({ "id": "view-1", "first": 100 })
    );
    let again = service.get_view_issues("My bugs").await.expect("cached");
    assert_eq!(ids(&again), ["iss-2", "iss-1"]);
    assert_eq!(count_of(&server, "query ViewIssues"), 1);

    shrunk.store(true, Ordering::SeqCst);
    let refreshed = service
        .refresh_view_issues("view-1")
        .await
        .expect("refresh");
    assert_eq!(ids(&refreshed), ["iss-1"]);
    let cached = service.get_view_issues("view-1").await.expect("cached");
    assert_eq!(ids(&cached), ["iss-1"]);
    assert_eq!(count_of(&server, "query ViewIssues"), 2);

    let not_issues = service
        .get_view_issues("Roadmap")
        .await
        .expect_err("project view");
    assert_eq!(code_of(&not_issues), "invalid_argument");
    let unknown = service
        .get_view_issues("nope")
        .await
        .expect_err("unknown view");
    assert_eq!(code_of(&unknown), "not_found");
}

#[tokio::test]
async fn demo_workspace_has_documents_initiatives_and_views_offline() {
    let service = LinearService::demo().expect("demo");
    let summary = service.sync_now().await.expect("sync");
    assert_eq!(
        (summary.documents, summary.initiatives, summary.custom_views),
        (3, 2, 3)
    );

    let hits = service.search_documents("온보딩", 5).await.expect("search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].document.title, "팀 온보딩 가이드");
    assert!(hits[0].snippet.contains("온보딩"));
    let design = service.get_document("sync-design").await.expect("by slug");
    assert!(design
        .content
        .as_deref()
        .is_some_and(|c| c.starts_with("# Delta sync design")));

    let created = service
        .create_document(&CreateDocumentRequest {
            title: "Release notes".into(),
            content: Some("Draft".into()),
            project: "mcp".into(),
        })
        .await
        .expect("create");
    assert_eq!(created.project_name.as_deref(), Some("AI Agent MCP Suite"));
    assert_eq!(
        service
            .list_documents(Some("mcp"))
            .await
            .expect("list")
            .len(),
        1
    );
    let renamed = service
        .update_document(
            &created.id,
            &UpdateDocumentRequest {
                title: Some("Release notes v0.2".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update");
    assert_eq!(renamed.title, "Release notes v0.2");
    assert_eq!(renamed.content.as_deref(), Some("Draft"));

    let offline = service.get_initiative("offline").await.expect("initiative");
    assert_eq!(offline.projects.len(), 2);

    let urgent = service
        .get_view_issues("urgent")
        .await
        .expect("urgent view");
    assert!(!urgent.is_empty() && urgent.iter().all(|i| i.priority == 1));
    let bugs = service.get_view_issues("Bugs").await.expect("bugs view");
    assert!(
        !bugs.is_empty()
            && bugs
                .iter()
                .all(|i| i.label_names.iter().any(|l| l == "bug"))
    );
    assert!(!service
        .get_view_issues("My issues")
        .await
        .expect("mine")
        .is_empty());
}
