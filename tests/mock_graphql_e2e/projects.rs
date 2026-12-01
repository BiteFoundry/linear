//! Projects: status, health, milestones, status updates, create and update (Wave L2-1e).

use std::sync::Arc;

use linear_cli::{
    auth::LinearCredentials,
    models::{CodedError, ProjectHealth},
    service::{CreateProjectRequest, LinearService, UpdateProjectRequest},
    storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, MockGraphQlServer, MockResponse};

fn nodes(items: Value) -> Value {
    json!({ "nodes": items, "pageInfo": { "hasNextPage": false, "endCursor": null } })
}

fn wire_project(id: &str, name: &str, health: Option<&str>, target_date: Option<&str>) -> Value {
    json!({
        "id": id,
        "name": name,
        "description": "Sync engine",
        "progress": 0.5,
        "health": health,
        "targetDate": target_date,
        "startDate": "2026-11-02",
        "url": format!("https://linear.app/acme/project/{id}"),
        "status": { "name": "In Progress", "type": "started" },
        "lead": { "name": "alex", "displayName": "Alex Kim" }
    })
}

fn project_detail() -> Value {
    let mut project = wire_project("proj-1", "Offline Sync", Some("atRisk"), Some("2026-12-15"));
    project["projectMilestones"] = json!({ "nodes": [
        { "id": "ms-2", "name": "Search", "description": "", "targetDate": "2026-12-05",
          "sortOrder": 2.0, "progress": 0.25 },
        { "id": "ms-1", "name": "Delta sync", "description": "Relay paging",
          "targetDate": "2026-11-25", "sortOrder": 1.0, "progress": 1.0 }
    ] });
    project["projectUpdates"] = json!({ "nodes": [
        { "id": "upd-1", "body": "Paging bug found", "health": "atRisk",
          "createdAt": "2026-11-14T10:00:00.000Z", "url": null,
          "user": { "name": "alex", "displayName": "Alex Kim" } },
        { "id": "upd-2", "body": "Delta sync shipped", "health": "onTrack",
          "createdAt": "2026-11-28T10:00:00.000Z", "url": "https://linear.app/acme/u/upd-2",
          "user": null }
    ] });
    project
}

async fn start_project_server() -> MockGraphQlServer {
    MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap_or_default();
        let input = &req.body["variables"]["input"];
        let data = if query.contains("query ProjectDetail") {
            json!({ "project": project_detail() })
        } else if query.contains("query ProjectStatuses") {
            json!({ "projectStatuses": { "nodes": [
                { "id": "pst-backlog", "name": "Backlog", "type": "backlog" },
                { "id": "pst-started", "name": "In Progress", "type": "started" }
            ] } })
        } else if query.contains("mutation CreateProject") {
            let name = input["name"].as_str().unwrap_or_default();
            json!({ "projectCreate": {
                "success": true,
                "project": wire_project("proj-new", name, None, input["targetDate"].as_str())
            } })
        } else if query.contains("mutation UpdateProject") {
            json!({ "projectUpdate": {
                "success": true,
                "project": wire_project("proj-1", "Offline Sync", Some("atRisk"), None)
            } })
        } else if query.contains("mutation PostProjectUpdate") {
            json!({ "projectUpdateCreate": { "success": true, "projectUpdate": {
                "id": "upd-3", "body": input["body"], "health": input["health"],
                "createdAt": "2026-12-01T09:00:00.000Z", "url": null,
                "user": { "name": "alex", "displayName": "Alex Kim" }
            } } })
        } else if query.contains("WorkspaceMetadata") {
            json!({
                "teams": nodes(json!([{ "id": "team-eng", "key": "ENG", "name": "Engineering",
                    "description": null, "color": "#5E6AD2" }])),
                "workflowStates": nodes(json!([])),
                "cycles": nodes(json!([])),
                "projects": nodes(json!([
                    wire_project("proj-1", "Offline Sync", Some("atRisk"), Some("2026-12-15"))
                ])),
                "issueLabels": nodes(json!([])),
                "users": nodes(json!([{ "id": "usr-1", "name": "alex",
                    "displayName": "Alex Kim", "email": "alex@example.com", "active": true }]))
            })
        } else {
            json!({ "issues": nodes(json!([])), "notifications": nodes(json!([])) })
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

#[tokio::test]
async fn projects_sync_open_and_write_through_linear() {
    let server = start_project_server().await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_projects"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().expect("storage"));
    service.sync_now().await.expect("sync");

    // The metadata sync carries status, health, dates, and URL.
    let projects = service.list_projects().await.expect("projects");
    assert_eq!(projects.len(), 1);
    let synced = &projects[0];
    assert_eq!(synced.state, "started");
    assert_eq!(synced.status_name.as_deref(), Some("In Progress"));
    assert_eq!(synced.health, Some(ProjectHealth::AtRisk));
    assert_eq!(synced.start_date.as_deref(), Some("2026-11-02"));
    assert_eq!(synced.lead_name.as_deref(), Some("Alex Kim"));
    assert!(synced.url.as_deref().is_some_and(|u| u.ends_with("proj-1")));

    // Reading from the cache does not open the project in Linear.
    let cached = service.get_project("offline").await.expect("cached");
    assert!(cached.milestones.is_empty() && cached.updates.is_empty());
    assert_eq!(count_of(&server, "query ProjectDetail"), 0);

    // Opening it brings milestones in order and updates newest first.
    let opened = service.refresh_project("Offline Sync").await.expect("open");
    assert_eq!(
        variables_of(&server, "query ProjectDetail")["id"],
        json!("proj-1")
    );
    let reread = service.get_project("proj-1").await.expect("reread");
    let milestone_names: Vec<&str> = reread.milestones.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(milestone_names, ["Delta sync", "Search"]);
    assert_eq!(reread.milestones[1].description, None);
    assert!((reread.milestones[1].progress - 0.25).abs() < f64::EPSILON);
    let update_ids: Vec<&str> = reread.updates.iter().map(|u| u.id.as_str()).collect();
    assert_eq!(update_ids, ["upd-2", "upd-1"]);
    assert_eq!(reread.updates[0].health, Some(ProjectHealth::OnTrack));
    assert_eq!(reread.updates[1].user_name.as_deref(), Some("Alex Kim"));
    assert_eq!(opened.project, reread.project);

    // Create resolves the team, lead, and status names to IDs.
    let created = service
        .create_project(&CreateProjectRequest {
            name: "  Kanban  ".into(),
            teams: vec!["eng".into()],
            lead: Some("alex@example.com".into()),
            status: Some("started".into()),
            target_date: Some("2027-01-10".into()),
            ..Default::default()
        })
        .await
        .expect("create");
    assert_eq!(
        variables_of(&server, "mutation CreateProject")["input"],
        json!({
            "name": "Kanban",
            "teamIds": ["team-eng"],
            "leadId": "usr-1",
            "statusId": "pst-started",
            "targetDate": "2027-01-10"
        })
    );
    assert_eq!(created.id, "proj-new");
    assert_eq!(service.list_projects().await.expect("projects").len(), 2);

    // `none` clears the lead and a date.
    let updated = service
        .update_project(
            "proj-1",
            &UpdateProjectRequest {
                lead: Some("none".into()),
                target_date: Some("none".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update");
    let update_vars = variables_of(&server, "mutation UpdateProject");
    assert_eq!(update_vars["id"], json!("proj-1"));
    assert_eq!(
        update_vars["input"],
        json!({ "leadId": null, "targetDate": null })
    );
    assert_eq!(updated.target_date, None);

    // A status update reports health, which becomes the project's health.
    let posted = service
        .post_project_update(
            "offline",
            "  Blocked on review  ",
            Some(ProjectHealth::OffTrack),
        )
        .await
        .expect("post update");
    assert_eq!(
        variables_of(&server, "mutation PostProjectUpdate")["input"],
        json!({ "projectId": "proj-1", "body": "Blocked on review", "health": "offTrack" })
    );
    assert_eq!(posted.health, Some(ProjectHealth::OffTrack));
    let after = service.get_project("proj-1").await.expect("after");
    assert_eq!(after.project.health, Some(ProjectHealth::OffTrack));
    assert_eq!(after.updates[0].id, "upd-3");
    assert_eq!(after.updates.len(), 3);
}

#[tokio::test]
async fn project_writes_reject_bad_input_before_calling_linear() {
    let server = start_project_server().await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_projects"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().expect("storage"));
    service.sync_now().await.expect("sync");

    let no_fields = service
        .update_project("proj-1", &UpdateProjectRequest::default())
        .await
        .expect_err("nothing to update");
    assert_eq!(code_of(&no_fields), "invalid_argument");

    let bad_date = service
        .update_project(
            "proj-1",
            &UpdateProjectRequest {
                start_date: Some("next week".into()),
                ..Default::default()
            },
        )
        .await
        .expect_err("bad date");
    assert_eq!(code_of(&bad_date), "invalid_argument");
    assert!(bad_date.to_string().contains("start date"));

    let bad_status = service
        .update_project(
            "proj-1",
            &UpdateProjectRequest {
                status: Some("shipping".into()),
                ..Default::default()
            },
        )
        .await
        .expect_err("unknown status");
    assert_eq!(code_of(&bad_status), "not_found");

    let no_team = service
        .create_project(&CreateProjectRequest {
            name: "Teamless".into(),
            ..Default::default()
        })
        .await
        .expect_err("no team");
    assert_eq!(code_of(&no_team), "invalid_argument");

    let empty_body = service
        .post_project_update("proj-1", "   ", None)
        .await
        .expect_err("empty body");
    assert_eq!(code_of(&empty_body), "invalid_argument");

    assert_eq!(count_of(&server, "mutation "), 0);
}

#[tokio::test]
async fn demo_projects_have_details_and_accept_writes_offline() {
    let service = LinearService::demo().expect("demo");

    let sqlite = service.get_project("sqlite").await.expect("project");
    assert_eq!(sqlite.project.status_name.as_deref(), Some("In Progress"));
    assert_eq!(sqlite.project.health, Some(ProjectHealth::OnTrack));
    let milestone_names: Vec<&str> = sqlite.milestones.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        milestone_names,
        ["Delta sync", "FTS5 search", "Offline writes"]
    );
    assert_eq!(sqlite.updates[0].id, "pupd-sqlite-2");
    assert_eq!(
        service.refresh_project("sqlite").await.expect("refresh"),
        sqlite
    );

    let created = service
        .create_project(&CreateProjectRequest {
            name: "Docs Site".into(),
            teams: vec!["ENG".into()],
            lead: Some("Minji Park".into()),
            status: Some("planned".into()),
            start_date: Some("2026-12-08".into()),
            ..Default::default()
        })
        .await
        .expect("create");
    assert_eq!(created.state, "planned");
    assert_eq!(created.status_name.as_deref(), Some("Planned"));
    assert_eq!(created.lead_name.as_deref(), Some("Minji Park"));
    assert_eq!(created.start_date.as_deref(), Some("2026-12-08"));
    assert_eq!(service.list_projects().await.expect("projects").len(), 4);

    let updated = service
        .update_project(
            &created.id,
            &UpdateProjectRequest {
                name: Some("Docs".into()),
                lead: Some("none".into()),
                status: Some("In Progress".into()),
                start_date: Some("none".into()),
                ..Default::default()
            },
        )
        .await
        .expect("update");
    assert_eq!(updated.name, "Docs");
    assert_eq!(updated.state, "started");
    assert_eq!(updated.lead_name, None);
    assert_eq!(updated.start_date, None);

    let posted = service
        .post_project_update("Docs", "Kickoff done", Some(ProjectHealth::OnTrack))
        .await
        .expect("post");
    assert_eq!(posted.user_name.as_deref(), Some("Alex Kim"));
    let detail = service.get_project("Docs").await.expect("detail");
    assert_eq!(detail.project.health, Some(ProjectHealth::OnTrack));
    assert_eq!(detail.updates, vec![posted]);
}
