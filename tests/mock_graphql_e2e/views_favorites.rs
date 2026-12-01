use std::sync::Arc;

use linear_cli::{
    auth::LinearCredentials,
    models::{FavoriteKind, IssueFilter},
    service::{IssueListQuery, LinearService},
    storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{
    client_with_credentials, empty_sync_data, wire_issue_json, MockGraphQlServer, MockResponse,
};

const FILTER: &str = r#"{"state":{"type":{"in":["started"]}},"priority":{"in":[2]},
    "assignee":{"id":{"in":["usr-1"]}},"labels":{"some":{"id":{"in":["lbl-1"]}}}}"#;

fn favorite(id: &str, view: &str, order: f64) -> Value {
    json!({"id": id, "type": "customView", "sortOrder": order,
        "customView": {"id": view, "name": "Important"}})
}

fn saved_view(id: &str, name: &str, filter: Value) -> Value {
    json!({"id": id, "name": name, "modelName": "Issue", "shared": true,
        "team": {"id": "team-eng"}, "filterData": filter})
}

fn metadata() -> Value {
    json!({
        "teams": {"nodes": [{"id":"team-eng", "key":"ENG", "name":"Engineering",
            "cyclesEnabled":true,"triageEnabled":false}]},
        "workflowStates": {"nodes":[]},
        "cycles": {"nodes":[{"id":"cyc-14","number":14,"name":"Now","progress":0.8,"isActive":true,
            "scopeHistory":[2,4,5],"completedScopeHistory":[0,2,4],"team":{"id":"team-eng"}}]},
        "projects": {"nodes":[]},
        "issueLabels": {"nodes":[]},
        "users": {"nodes":[]}
    })
}

fn read_response(query: &str, vars: &Value) -> Value {
    let mut issue = wire_issue_json("iss-1", "ENG-1", "Important", "2026-12-01T10:00:00Z");
    issue["creator"] = json!({"id":"usr-1", "name":"Alex"});
    issue["subscribers"] = json!({"nodes":[{"id":"usr-1","name":"Alex"}]});
    if query.contains("WorkspaceMetadata") {
        assert!(query.contains("scopeHistory") && query.contains("completedScopeHistory"));
        return metadata();
    }
    if query.contains("query Favorites") {
        let first = json!({
            "nodes": [{"id":"fav-team","type":"team","sortOrder":30,"team":{"id":"team-eng","name":"Engineering"}}],
            "pageInfo":{"hasNextPage":true,"endCursor":"page-2"}
        });
        let second = json!({"nodes":[favorite("fav-1","view-1",10.0)]});
        return json!({"favorites": if vars["after"].is_null() { first } else { second }});
    }
    if query.contains("query CustomViews") {
        assert!(query.contains("filterData"));
        return json!({"customViews":{"nodes":[saved_view("view-1","Important",json!({"priority":{"in":[2]}}))]}});
    }
    if query.contains("ViewerAndOrg") {
        return json!({"viewer":{"id":"usr-1","name":"Alex","displayName":"Alex"},
            "organization":{"id":"org-1","name":"Demo","urlKey":"demo"}});
    }
    if query.contains("FilteredIssues") {
        let creator = &vars["filter"]["creator"]["id"]["eq"];
        let subscribed = &vars["filter"]["subscribers"]["some"]["id"]["eq"];
        assert!(creator == "usr-1" || subscribed == "usr-1");
        assert_eq!(vars["filter"]["team"]["id"]["eq"], "team-eng");
        return json!({"issues":{"nodes":[issue]}});
    }
    if query.contains("ListIssuesPage") {
        assert!(query.contains("subscribers("));
        return json!({"issues":{"nodes":[issue]}});
    }
    empty_sync_data()
}

fn mutation_response(query: &str, vars: &Value) -> Option<Value> {
    let input = &vars["input"];
    Some(if query.contains("CustomViewCreate") {
        assert_eq!(input["teamId"], "team-eng");
        assert_eq!(input["shared"], true);
        assert_eq!(
            input["filterData"],
            serde_json::from_str::<Value>(FILTER).unwrap()
        );
        json!({"customViewCreate":{"success":true,"customView":saved_view("view-2","Important",input["filterData"].clone())}})
    } else if query.contains("CustomViewUpdate") {
        assert_eq!(vars["id"], "view-2");
        assert_eq!(
            input,
            &json!({"name":"Priority 1","filterData":{"priority":{"in":[1]}}})
        );
        json!({"customViewUpdate":{"success":true,"customView":saved_view("view-2","Priority 1",input["filterData"].clone())}})
    } else if query.contains("CustomViewDelete") {
        assert_eq!(vars["id"], "view-2");
        json!({"customViewDelete":{"success":true}})
    } else if query.contains("FavoriteCreate") {
        assert_eq!(input, &json!({"customViewId":"view-2"}));
        json!({"favoriteCreate":{"success":true,"favorite":favorite("fav-2","view-2",20.0)}})
    } else if query.contains("FavoriteDelete") {
        if vars["id"] == "fav-refused" {
            return Some(json!({"favoriteDelete":{"success":false}}));
        }
        assert_eq!(vars["id"], "fav-2");
        json!({"favoriteDelete":{"success":true}})
    } else {
        return None;
    })
}

#[tokio::test]
async fn syncs_favorites_cycle_scope_and_my_issue_membership() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        let data = read_response(query, &req.body["variables"]);
        MockResponse::ok(json!({"data":data}))
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().unwrap());
    service.sync_now().await.unwrap();
    let c = service.list_cycles(Some("ENG")).await.unwrap().remove(0);
    assert_eq!(c.scope_history, [2.0, 4.0, 5.0]);
    assert_eq!(c.completed_scope_history, [0.0, 2.0, 4.0]);
    assert!(!service.list_teams().await.unwrap()[0].triage_enabled);
    let ordered = service.storage().list_favorites().unwrap();
    assert_eq!(
        ordered.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
        ["fav-1", "fav-team"]
    );
    assert_eq!(ordered[1].team_id.as_deref(), Some("team-eng"));
    let local = service
        .storage()
        .list_issues_filtered(&IssueFilter {
            subscriber_id: Some("usr-1".into()),
            creator_id: Some("usr-1".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(local[0].id, "iss-1");
    for created in [true, false] {
        let issues = service
            .list_issues(&IssueListQuery {
                created_by_me: created,
                subscribed: !created,
                team: Some("ENG".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(issues[0].id, "iss-1");
    }
}

#[tokio::test]
async fn writes_and_caches_saved_views_and_favorites() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        let query = req.body["query"].as_str().unwrap();
        let vars = &req.body["variables"];
        let data = mutation_response(query, vars).unwrap_or_else(|| read_response(query, vars));
        MockResponse::ok(json!({"data":data}))
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("mock"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().unwrap());
    service.sync_now().await.unwrap();
    let filter: Value = serde_json::from_str(FILTER).unwrap();
    let view = service
        .create_custom_view("Important", Some("ENG"), filter.clone(), true)
        .await
        .unwrap();
    assert_eq!(
        service.get_custom_view(&view.id).await.unwrap().filter_data,
        Some(filter)
    );
    let favorite = service
        .add_favorite(FavoriteKind::View, &view.id)
        .await
        .unwrap();
    assert_eq!(favorite.custom_view_id.as_deref(), Some("view-2"));
    assert!(service
        .storage()
        .list_favorites()
        .unwrap()
        .iter()
        .any(|f| f.id == favorite.id));
    assert!(service.remove_favorite("fav-refused").await.is_err());
    service.remove_favorite(&favorite.id).await.unwrap();
    assert!(!service
        .storage()
        .list_favorites()
        .unwrap()
        .iter()
        .any(|f| f.id == favorite.id));

    let replacement = json!({"priority":{"in":[1]}});
    let updated = service
        .update_custom_view(&view.id, Some("Priority 1"), Some(replacement.clone()))
        .await
        .unwrap();
    assert_eq!(updated.filter_data, Some(replacement));
    assert_eq!(
        service.get_custom_view("Priority 1").await.unwrap().id,
        view.id
    );
    service
        .add_favorite(FavoriteKind::View, &view.id)
        .await
        .unwrap();
    service.delete_custom_view(&view.id).await.unwrap();
    assert!(service.get_custom_view(&view.id).await.is_err());
    assert!(!service
        .storage()
        .list_favorites()
        .unwrap()
        .iter()
        .any(|f| f.id == favorite.id));
}
