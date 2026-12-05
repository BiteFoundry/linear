use std::sync::Arc;

use linear_cli::{
    auth::LinearCredentials,
    models::{CodedError, MilestoneInput, ProjectHealth},
    service::{CreateDocumentRequest, LinearService, UpdateDocumentRequest, UpdateProjectRequest},
    storage::Storage,
};
use serde_json::{json, Value};

use super::support::{client_with_credentials, empty_sync_data, MockGraphQlServer, MockResponse};

fn labels(assigned: bool) -> Value {
    let mut items = vec![json!({"id":"pl-design", "name":"Design", "color":"#FFFFFF"})];
    if assigned {
        items.push(json!({"id":"pl-launch", "name":"Launch", "color":"#C0FFEE"}));
    }
    json!({"nodes": items})
}

async fn server() -> MockGraphQlServer {
    MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap_or_default();
        let vars = &req.body["variables"];
        let input = &vars["input"];
        let project = json!({"id":"proj-1", "name":"Roadmap"});
        let document = json!({"id":"doc-1", "title":"Plan", "slugId":"plan", "content":"Plan body", "project":project});
        let data = if query.contains("query WorkspaceMetadata") {
            assert!(query.contains("projectLabels(first: 250)"));
            json!({"teams":{"nodes":[{"id":"team-1","key":"ENG","name":"Engineering"}]},
                "projects":{"nodes":[project]}, "projectLabels":labels(true)})
        } else if query.contains("query ProjectDetail") {
            for field in ["content", "members(first: 50)", "externalLinks(first: 30)", "labels(first: 30)",
                "scopeHistory", "completedScopeHistory"] {
                assert!(query.contains(field), "Missing project field {field}");
            }
            json!({"project":{
                "id":"proj-1", "name":"Roadmap", "content":"## Project overview",
                "members":{"nodes":[{"id":"usr-1","name":"alex","displayName":"Alex Kim"}]},
                "externalLinks":{"nodes":[{"id":"link-1","label":"Roadmap","url":"https://example.test/roadmap"}]},
                "labels":labels(false), "scopeHistory":[2,3,5], "completedScopeHistory":[0,1,2],
            }})
        } else if query.contains("projectAddLabel(") {
            assert_eq!(vars, &json!({"id":"proj-1", "labelId":"pl-launch"}));
            json!({"projectAddLabel":{"success":true,"project":{"labels":labels(true)}}})
        } else if query.contains("projectRemoveLabel(") {
            assert_eq!(vars, &json!({"id":"proj-1", "labelId":"pl-launch"}));
            json!({"projectRemoveLabel":{"success":true,"project":{"labels":labels(false)}}})
        } else if query.contains("projectMilestoneCreate(") {
            assert_eq!(input, &json!({
                "projectId":"proj-1", "name":"Alpha", "targetDate":"2027-01-05", "description":"First cut"
            }));
            json!({"projectMilestoneCreate":{"success":true,"projectMilestone":{
                "id":"ms-1", "name":input["name"], "targetDate":input["targetDate"], "description":input["description"], "project":project
            }}})
        } else if query.contains("projectMilestoneUpdate(") {
            assert_eq!(vars, &json!({"id":"ms-1", "input":{"name":"Beta","targetDate":null}}));
            json!({"projectMilestoneUpdate":{"success":true,"projectMilestone":{
                "id":"ms-1", "name":input["name"], "targetDate":null, "project":project
            }}})
        } else if query.contains("projectUpdateUpdate(") {
            assert_eq!(vars, &json!({"id":"upd-1", "input":{"body":"Ready", "health":"onTrack"}}));
            json!({"projectUpdateUpdate":{"success":true,"projectUpdate":{
                "id":"upd-1", "body":"Ready", "health":"onTrack", "project":project
            }}})
        } else if query.contains("projectUnarchive(") {
            assert_eq!(vars["id"], "proj-1");
            json!({"projectUnarchive":{"success":true,"entity":project}})
        } else if query.contains("documentCreate(") {
            assert_eq!(input, &json!({"title":"Plan","content":"Plan body","projectId":"proj-1"}));
            json!({"documentCreate":{"success":true,"document":document}})
        } else if query.contains("documentUnarchive(") {
            assert_eq!(vars["id"], "doc-1");
            json!({"documentUnarchive":{"success":true,"entity":document}})
        } else if let Some((field, id)) = [
            ("projectDelete", "proj-1"), ("projectMilestoneDelete", "ms-1"),
            ("projectUpdateArchive", "upd-1"), ("documentDelete", "doc-1"),
        ].into_iter().find(|(field, _)| query.contains(&format!("{field}("))) {
            assert_eq!(vars["id"], id);
            json!({(field):{"success":true}})
        } else if query.contains("query RemoteUpdatedAt") {
            let entity = if query.contains("project(") { "project" } else { "document" };
            json!({(entity):{"updatedAt":"2026-12-01T00:00:00.000Z"}})
        } else if query.contains("projectUpdate(") {
            json!({"projectUpdate":{"success":true,"project":{
                "id":"proj-1", "name":input["name"], "updatedAt":"2026-12-02T00:00:00.000Z"
            }}})
        } else if query.contains("documentUpdate(") {
            json!({"documentUpdate":{"success":true,"document":document}})
        } else {
            empty_sync_data()
        };
        MockResponse::ok(json!({"data": data}))
    })).await
}

#[tokio::test]
async fn project_overview_label_changes_and_restores_round_trip_through_the_cache() {
    let server = server().await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().unwrap());
    service.sync_now().await.unwrap();
    assert_eq!(service.storage().list_project_labels().unwrap().len(), 2);

    let opened = service.refresh_project("Roadmap").await.unwrap();
    let overview = &opened.overview;
    assert_eq!(overview.content.as_deref(), Some("## Project overview"));
    assert_eq!(overview.members[0].display_name, "Alex Kim");
    assert_eq!(
        overview.external_links[0].url,
        "https://example.test/roadmap"
    );
    assert_eq!(
        (
            overview.scope_history.len(),
            overview.completed_scope_history.len()
        ),
        (3, 3)
    );
    assert_eq!(service.get_project("Roadmap").await.unwrap(), opened);
    service
        .set_project_label("Roadmap", "Launch", true)
        .await
        .unwrap();
    assert_eq!(
        service
            .get_project("Roadmap")
            .await
            .unwrap()
            .overview
            .label_names,
        ["Design", "Launch"]
    );
    service
        .set_project_label("Roadmap", "pl-launch", false)
        .await
        .unwrap();
    assert_eq!(
        service
            .get_project("Roadmap")
            .await
            .unwrap()
            .overview
            .label_ids,
        ["pl-design"]
    );

    assert!(service.delete_project("Roadmap").await.unwrap().archived);
    assert!(service.list_projects().await.unwrap().is_empty());
    assert!(!service.unarchive_project("Roadmap").await.unwrap().archived);
    assert_eq!(
        service.get_project("Roadmap").await.unwrap().overview,
        opened.overview
    );
}

#[tokio::test]
async fn milestone_update_and_document_writes_update_the_cache() {
    let server = server().await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().unwrap());
    service.sync_now().await.unwrap();

    let milestone = service
        .create_milestone(
            "Roadmap",
            MilestoneInput {
                name: Some("Alpha".into()),
                target_date: Some("2027-01-05".into()),
                description: Some("First cut".into()),
            },
        )
        .await
        .unwrap();
    service
        .update_milestone(
            &milestone.id,
            MilestoneInput {
                name: Some("Beta".into()),
                target_date: Some("none".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let detail = service.get_project("Roadmap").await.unwrap();
    assert_eq!(detail.milestones[0].name, "Beta");
    assert_eq!(detail.milestones[0].target_date, None);
    service.delete_milestone(&milestone.id).await.unwrap();
    assert!(service
        .get_project("Roadmap")
        .await
        .unwrap()
        .milestones
        .is_empty());

    let update = service
        .edit_project_update("upd-1", "Ready", Some(ProjectHealth::OnTrack))
        .await
        .unwrap();
    assert_eq!(
        service.get_project("Roadmap").await.unwrap().updates,
        [update]
    );
    service.archive_project_update("upd-1").await.unwrap();
    assert!(service
        .get_project("Roadmap")
        .await
        .unwrap()
        .updates
        .is_empty());

    let document = service
        .create_document(&CreateDocumentRequest {
            title: "Plan".into(),
            project: "Roadmap".into(),
            content: Some("Plan body".into()),
        })
        .await
        .unwrap();
    service.delete_document("plan").await.unwrap();
    assert!(service.list_documents(None).await.unwrap().is_empty());
    assert!(service
        .search_documents("body", 5)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(service.unarchive_document("Plan").await.unwrap(), document);
    assert_eq!(service.get_document("plan").await.unwrap(), document);
}

#[tokio::test]
async fn demo_restores_objects_in_the_same_workspace_and_preserves_content() {
    let service = LinearService::demo().unwrap();
    let before = service.get_project("proj-sqlite").await.unwrap();
    service.delete_project("proj-sqlite").await.unwrap();
    assert!(service.get_project("proj-sqlite").await.is_err());
    service
        .unarchive_project("Offline SQLite Sync")
        .await
        .unwrap();
    assert_eq!(service.get_project("proj-sqlite").await.unwrap(), before);

    let before = service.get_document("doc-sync-design").await.unwrap();
    service.delete_document("doc-sync-design").await.unwrap();
    assert!(service.get_document("doc-sync-design").await.is_err());
    assert_eq!(
        service
            .unarchive_document("Delta sync design")
            .await
            .unwrap(),
        before
    );
}

#[tokio::test]
async fn expected_updated_at_is_compared_with_linear_before_writing() {
    let server = server().await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().unwrap());
    service.sync_now().await.unwrap();
    let writes = || {
        server
            .recorded
            .lock()
            .unwrap()
            .iter()
            .filter(|req| {
                let query = req.body["query"].as_str().unwrap_or_default();
                query.contains("projectUpdate(") || query.contains("documentUpdate(")
            })
            .count()
    };
    let code = |err: anyhow::Error| err.downcast_ref::<CodedError>().unwrap().code();

    let stale = UpdateProjectRequest {
        name: Some("Renamed".into()),
        expected_updated_at: Some("2026-11-30T00:00:00Z".into()),
        ..Default::default()
    };
    let err = service.update_project("Roadmap", &stale).await.unwrap_err();
    assert_eq!((code(err), writes()), ("conflict", 0));
    // The same instant written with another offset matches.
    let fresh = UpdateProjectRequest {
        expected_updated_at: Some("2026-12-01T09:00:00+09:00".into()),
        ..stale
    };
    let project = service.update_project("Roadmap", &fresh).await.unwrap();
    assert_eq!(
        project.updated_at.as_deref(),
        Some("2026-12-02T00:00:00.000Z")
    );
    assert_eq!(writes(), 1);

    // Documents are compared with Linear's value, not the cached copy's.
    service
        .create_document(&CreateDocumentRequest {
            title: "Plan".into(),
            project: "proj-1".into(),
            content: Some("Plan body".into()),
        })
        .await
        .unwrap();
    let edit = |expected: &str| UpdateDocumentRequest {
        content: Some("New body".into()),
        expected_updated_at: Some(expected.into()),
        ..Default::default()
    };
    let err = service
        .update_document("doc-1", &edit("2026-11-30T00:00:00Z"))
        .await
        .unwrap_err();
    assert_eq!((code(err), writes()), ("conflict", 1));
    service
        .update_document("doc-1", &edit("2026-12-01T00:00:00Z"))
        .await
        .unwrap();
    assert_eq!(writes(), 2);
}
