//! Inbox notifications: mirror, read state, snooze, and archive (Wave L2-1c).

use std::sync::{Arc, Mutex};

use chrono::{Duration, Utc};
use linear_cli::{
    auth::LinearCredentials, models::CodedError, service::LinearService, storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, empty_sync_data, MockGraphQlServer, MockResponse};

fn empty_nodes() -> Value {
    json!({ "nodes": [], "pageInfo": { "hasNextPage": false, "endCursor": null } })
}

fn inbox_nodes() -> Value {
    json!([
        {
            "id": "ntf-comment",
            "type": "issueNewComment",
            "readAt": null,
            "snoozedUntilAt": null,
            "createdAt": "2026-12-01T09:00:00.000Z",
            "updatedAt": "2026-12-01T09:00:00.000Z",
            "actor": { "id": "usr-2", "name": "sora", "displayName": "Sora" },
            "botActor": null,
            "issue": { "id": "iss-1", "identifier": "ENG-1", "title": "Fix auth" },
            "comment": { "id": "cmt-1", "body": "Looks good to me" }
        },
        {
            "id": "ntf-project",
            "type": "projectUpdateCreated",
            "readAt": "2026-11-30T08:00:00.000Z",
            "snoozedUntilAt": null,
            "createdAt": "2026-11-30T07:00:00.000Z",
            "updatedAt": "2026-11-30T08:00:00.000Z",
            "actor": null,
            "botActor": { "name": "Linear" },
            "project": { "id": "proj-1", "name": "Offline Sync" },
            "comment": null
        },
        {
            "id": "ntf-other",
            "type": "documentMention",
            "readAt": null,
            "snoozedUntilAt": null,
            "createdAt": "2026-11-29T07:00:00.000Z",
            "updatedAt": "2026-11-29T07:00:00.000Z",
            "actor": null,
            "botActor": null
        }
    ])
}

/// Mock workspace whose inbox shrinks to one entry once `shrunk` is set.
async fn start_inbox_server(shrunk: Arc<Mutex<bool>>) -> MockGraphQlServer {
    MockGraphQlServer::start(Arc::new(move |req| {
        let query = req.body["query"].as_str().unwrap_or_default();
        let data = if query.contains("query Inbox") {
            let mut nodes = inbox_nodes();
            if *shrunk.lock().expect("lock") {
                nodes.as_array_mut().expect("nodes").truncate(1);
            }
            json!({ "notifications": {
                "nodes": nodes,
                "pageInfo": { "hasNextPage": false, "endCursor": null }
            } })
        } else if query.contains("UpdateNotification") {
            json!({ "notificationUpdate": { "success": true } })
        } else if query.contains("ArchiveNotification") {
            json!({ "notificationArchive": { "success": true } })
        } else if query.contains("WorkspaceMetadata") {
            json!({
                "teams": empty_nodes(), "workflowStates": empty_nodes(), "cycles": empty_nodes(),
                "projects": empty_nodes(), "issueLabels": empty_nodes(), "users": empty_nodes()
            })
        } else {
            empty_sync_data()
        };
        MockResponse::ok(json!({ "data": data }))
    }))
    .await
}

fn last_variables(server: &MockGraphQlServer) -> Value {
    server
        .requests()
        .last()
        .expect("a request was recorded")
        .body["variables"]
        .clone()
}

#[tokio::test]
async fn inbox_mirrors_notifications_and_writes_read_snooze_and_archive() {
    let shrunk = Arc::new(Mutex::new(false));
    let server = start_inbox_server(Arc::clone(&shrunk)).await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_inbox"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().expect("storage"));

    let summary = service.sync_now().await.expect("sync");
    assert_eq!(summary.notifications, 3);

    let inbox = service.list_inbox(false).await.expect("inbox");
    assert_eq!(
        inbox.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["ntf-comment", "ntf-project", "ntf-other"]
    );
    assert_eq!(inbox[0].actor_name.as_deref(), Some("Sora"));
    assert_eq!(inbox[0].issue_identifier.as_deref(), Some("ENG-1"));
    assert_eq!(inbox[0].comment_body.as_deref(), Some("Looks good to me"));
    assert_eq!(inbox[1].actor_name.as_deref(), Some("Linear"));
    assert_eq!(inbox[1].project_name.as_deref(), Some("Offline Sync"));
    // A kind without issue or project data still lists, identified by its type.
    assert_eq!(inbox[2].notification_type, "documentMention");
    assert_eq!(inbox[2].issue_id, None);
    assert_eq!(service.unread_inbox_count().expect("unread"), 2);

    let read = service
        .set_notification_read("ntf-comment", true)
        .await
        .expect("mark read");
    assert!(!read.is_unread());
    assert!(last_variables(&server)["input"]["readAt"].is_string());
    assert_eq!(service.unread_inbox_count().expect("unread"), 1);

    service
        .set_notification_read("ntf-comment", false)
        .await
        .expect("mark unread");
    // Marking unread must send an explicit null.
    let input = last_variables(&server)["input"].clone();
    assert_eq!(
        input.as_object().expect("input").get("readAt"),
        Some(&Value::Null)
    );
    assert_eq!(service.unread_inbox_count().expect("unread"), 2);

    service
        .snooze_notification("ntf-other", Some(Utc::now() + Duration::hours(1)))
        .await
        .expect("snooze");
    assert!(last_variables(&server)["input"]["snoozedUntilAt"].is_string());
    assert_eq!(service.list_inbox(false).await.expect("inbox").len(), 2);
    assert_eq!(service.list_inbox(true).await.expect("inbox").len(), 3);
    assert_eq!(service.unread_inbox_count().expect("unread"), 1);
    let past = service
        .snooze_notification("ntf-other", Some(Utc::now() - Duration::hours(1)))
        .await
        .expect_err("past snooze time is rejected");
    assert_eq!(
        past.downcast_ref::<CodedError>()
            .expect("CodedError")
            .code(),
        "invalid_argument"
    );

    service
        .archive_notification("ntf-project")
        .await
        .expect("archive");
    assert_eq!(last_variables(&server)["id"], json!("ntf-project"));
    assert!(service
        .list_inbox(true)
        .await
        .expect("inbox")
        .iter()
        .all(|n| n.id != "ntf-project"));
    let missing = service
        .archive_notification("ntf-project")
        .await
        .expect_err("already archived");
    assert_eq!(
        missing
            .downcast_ref::<CodedError>()
            .expect("CodedError")
            .code(),
        "not_found"
    );

    // Entries that left the inbox in Linear disappear on the next mirror.
    *shrunk.lock().expect("lock") = true;
    assert_eq!(service.refresh_inbox().await.expect("refresh"), 1);
    assert_eq!(service.list_inbox(true).await.expect("inbox").len(), 1);
}

#[tokio::test]
async fn demo_inbox_supports_read_and_archive_offline() {
    let service = LinearService::demo().expect("demo service");
    let inbox = service.list_inbox(false).await.expect("inbox");
    assert_eq!(inbox.len(), 8);
    assert_eq!(service.unread_inbox_count().expect("unread"), 3);
    // Every demo notification about an issue points at a real demo issue.
    for n in &inbox {
        if let Some(key) = &n.issue_identifier {
            let issue = service.get_issue(key).await.expect("linked issue").issue;
            assert_eq!(Some(&issue.id), n.issue_id.as_ref());
            assert_eq!(Some(&issue.title), n.issue_title.as_ref());
        }
    }

    service
        .set_notification_read(&inbox[0].id, true)
        .await
        .expect("mark read");
    service
        .archive_notification(&inbox[1].id)
        .await
        .expect("archive");
    assert_eq!(service.unread_inbox_count().expect("unread"), 1);
    assert_eq!(service.list_inbox(false).await.expect("inbox").len(), 7);

    service.mark_all_notifications_read().await.unwrap();
    assert_eq!(service.unread_inbox_count().unwrap(), 0);
    let archived = service.archive_all_notifications().await.unwrap().unwrap();
    assert!(service.list_inbox(true).await.unwrap().is_empty());
    let restored = service.unarchive_notification(&archived).await.unwrap();
    assert_eq!(service.list_inbox(true).await.unwrap(), [restored]);
}
