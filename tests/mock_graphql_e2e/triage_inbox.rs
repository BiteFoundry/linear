use std::sync::Arc;

use chrono::{Duration, SecondsFormat, Utc};
use linear_cli::{
    auth::LinearCredentials, models::IssueRelationKind, service::LinearService, storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, wire_issue_json, MockGraphQlServer, MockResponse};

const AT: &str = "2026-11-30T09:00:00Z";

fn service(server: &MockGraphQlServer) -> LinearService {
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_mock_triage"),
    );
    LinearService::live_with(client, Storage::open_in_memory().unwrap())
}

fn notification(id: &str, kind: &str, fields: Value) -> Value {
    let mut row = json!({ "id": id, "type": kind, "createdAt": AT, "updatedAt": AT });
    row.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    row
}

fn page(nodes: impl serde::Serialize, next: Option<&str>) -> Value {
    json!({"nodes": nodes, "pageInfo": {"hasNextPage": next.is_some(), "endCursor": next}})
}

struct SubjectCase(
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    Value,
);

fn notification_subject_cases() -> Vec<SubjectCase> {
    vec![
        SubjectCase(
            "Issue",
            "Issue",
            "issue",
            Some("Issue title"),
            json!({"issue":{"id":"issue","identifier":"ENG-1","title":"Issue title","url":"https://example.org/issue"}}),
        ),
        SubjectCase(
            "Project",
            "Project",
            "proj",
            Some("Project title"),
            json!({"project":{"id":"proj","name":"Project title","url":"https://example.org/project"}}),
        ),
        SubjectCase(
            "Initiative",
            "Init",
            "init",
            Some("Initiative title"),
            json!({"initiative":{"id":"init","name":"Initiative title","url":"https://example.org/initiative"}}),
        ),
        SubjectCase(
            "OauthClientApproval",
            "App approval",
            "approval",
            Some("New integration"),
            json!({"oauthClientApproval":{"id":"approval","requestReason":"New integration"}}),
        ),
        SubjectCase(
            "Document",
            "Doc",
            "doc",
            Some("Document title"),
            json!({"documentId":"doc"}),
        ),
        SubjectCase("Post", "Post", "post", None, json!({"postId":"post"})),
        SubjectCase(
            "CustomerNeed",
            "Request",
            "req",
            Some("Customer request"),
            json!({"customerNeed":{"id":"req","body":"Customer request\nMore details","url":"https://example.org/request"}}),
        ),
        SubjectCase(
            "Customer",
            "Customer",
            "cust",
            Some("Customer name"),
            json!({"customer":{"id":"cust","name":"Customer name","url":"https://example.org/customer"}}),
        ),
        SubjectCase(
            "PullRequest",
            "PR",
            "pr",
            None,
            json!({"pullRequestId":"pr"}),
        ),
        SubjectCase(
            "WelcomeMessage",
            "Welcome",
            "welcome",
            None,
            json!({"welcomeMessageId":"welcome"}),
        ),
        SubjectCase(
            "WorkspaceAnnouncement",
            "Announcement",
            "ann",
            None,
            json!({"workspaceAnnouncementId":"ann"}),
        ),
        SubjectCase(
            "UsageAlert",
            "Usage",
            "usage",
            None,
            json!({"usageAlert":{"id":"usage"}}),
        ),
        SubjectCase(
            "ProductAnnouncement",
            "Product",
            "product",
            Some("New feature"),
            json!({"productAnnouncement":{"id":"product","title":"New feature"}}),
        ),
        SubjectCase(
            "WorkflowDefinition",
            "Workflow",
            "flow",
            Some("My workflow"),
            json!({"workflowDefinition":{"id":"flow","name":"My workflow"}}),
        ),
        SubjectCase(
            "AgentSession",
            "Agent",
            "agent",
            Some("Agent summary"),
            json!({"agentSessionId":"agent"}),
        ),
        SubjectCase(
            "Project",
            "Project update",
            "proj",
            Some("Project title · Update"),
            json!({"project":{"id":"proj","name":"Project title"},"projectUpdate":{"url":"https://example.org/project/update","project":{"id":"proj","name":"Project title"}}}),
        ),
        SubjectCase(
            "Initiative",
            "Init update",
            "init",
            Some("Initiative title · Update"),
            json!({"initiativeUpdate":{"url":"https://example.org/initiative/update","initiative":{"id":"init","name":"Initiative title"}}}),
        ),
    ]
}

#[tokio::test]
async fn all_notification_fragments_round_trip_through_sqlite() {
    let cases = notification_subject_cases();
    let names: Vec<_> = cases
        .iter()
        .map(|SubjectCase(kind, ..)| format!("... on {kind}Notification"))
        .collect();
    let rows: Vec<_> = cases
        .iter()
        .enumerate()
        .map(|(i, SubjectCase(kind, _, _, _, data))| {
            notification(&format!("ntf-{i:02}"), kind, data.clone())
        })
        .collect();
    let server = MockGraphQlServer::start(Arc::new(move |req| {
        let data = match req.body["query"].as_str().unwrap() {
            query if query.contains("query Inbox(") => {
                for name in &names {
                    assert!(query.contains(name), "missing {name}");
                }
                json!({"notifications":page(&rows, None)})
            }
            query if query.contains("document(id:") => {
                assert_eq!(req.body["variables"]["id"], "doc");
                json!({"subject":{"id":"doc","slugId":"doc","title":"Document title","url":"https://example.org/doc","createdAt":AT,"updatedAt":AT}})
            }
            query if query.contains("agentSession(id:") => {
                assert_eq!(req.body["variables"]["id"], "agent");
                json!({"subject":{"id":"agent","summary":"Agent summary","url":"https://example.org/agent"}})
            }
            query => panic!("Unexpected query: {query}"),
        };
        MockResponse::ok(json!({"data":data}))
    })).await;
    let service = service(&server);
    let rows = service.list_inbox(true).await.unwrap();
    assert_eq!(rows.len(), cases.len());
    for (row, SubjectCase(_, badge, id, title, _)) in rows.iter().zip(cases) {
        assert_eq!(row.subject_kind(), badge);
        assert_eq!(row.subject_id.as_deref(), Some(id));
        assert_eq!(row.subject_title(), title);
    }
    assert_eq!(
        rows[4].subject_url.as_deref(),
        Some("https://example.org/doc")
    );
    assert_eq!(
        rows[14].subject_url.as_deref(),
        Some("https://example.org/agent")
    );
    assert_eq!(
        rows[16].subject_url.as_deref(),
        Some("https://example.org/initiative/update")
    );
    assert_eq!(service.list_inbox(true).await.unwrap(), rows);
}

#[tokio::test]
async fn inbox_bulk_mutations_walk_pages_and_update_the_cache() {
    let rows =
        ["n1", "n2", "n3"].map(|id| notification(id, "postMention", json!({"postId":"post"})));
    let server = MockGraphQlServer::start(Arc::new(move |req| {
        let query = req.body["query"].as_str().unwrap();
        let vars = &req.body["variables"];
        let data = if query.contains("query Inbox(") {
            json!({"notifications":page(&rows, None)})
        } else if query.contains("query InboxBulkTargets(") {
            assert!(query.contains("includeArchived: false"));
            let batch = if vars["after"].is_null() {
                page([json!({"id":"n1"})], Some("next"))
            } else {
                assert_eq!(vars["after"], "next");
                page([json!({"id":"n2"}), json!({"id":"n3"})], None)
            };
            json!({"notifications":batch})
        } else if query.contains("notificationMarkReadAll(")
            || query.contains("notificationArchiveAll(")
        {
            if query.contains("notificationMarkReadAll(") {
                assert!(
                    chrono::DateTime::parse_from_rfc3339(vars["readAt"].as_str().unwrap()).is_ok()
                );
            }
            let changed = match vars["input"]["id"].as_str() {
                Some("n1") => vec![json!({"id":"n1"}), json!({"id":"n2"})],
                Some("n3") => vec![json!({"id":"n3"})],
                _ => panic!("a group affected on page 1 must not be written again: {vars}"),
            };
            json!({"batch":{"success":true,"notifications":changed}})
        } else if query.contains("notificationUnarchive(") {
            assert_eq!(vars["id"], "n3");
            json!({"restore":{"success":true,"entity":rows[2]}})
        } else {
            panic!("Unexpected query: {query}");
        };
        MockResponse::ok(json!({"data":data}))
    }))
    .await;
    let service = service(&server);
    assert_eq!(service.list_inbox(true).await.unwrap().len(), 3);
    service.mark_all_notifications_read().await.unwrap();
    assert_eq!(service.unread_inbox_count().unwrap(), 0);
    let last = service.archive_all_notifications().await.unwrap();
    assert_eq!(last.as_deref(), Some("n3"));
    assert!(service.list_inbox(true).await.unwrap().is_empty());
    let restored = service.unarchive_notification("n3").await.unwrap();
    assert_eq!(restored.subject_kind(), "Post");
    assert_eq!(service.list_inbox(true).await.unwrap(), [restored]);
}

fn triage_issue(id: &str, key: &str) -> Value {
    let mut wire = wire_issue_json(id, key, "Incoming report", AT);
    wire["state"] = json!({"id":"st-triage","name":"Triage","type":"triage"});
    wire
}

#[tokio::test]
async fn triage_mutations_update_the_issue_cache_and_remove_processed_rows() {
    let server = MockGraphQlServer::start(Arc::new(move |req| {
        let query = req.body["query"].as_str().unwrap();
        let vars = &req.body["variables"];
        let data = if query.contains("WorkspaceMetadata") {
            json!({
                "teams":{"nodes":[{"id":"team-eng","key":"ENG","name":"Engineering","defaultIssueState":{"id":"st-todo"}}]},
                "workflowStates":{"nodes":[
                    {"id":"st-triage","name":"Triage","type":"triage","team":{"id":"team-eng"},"position":0},
                    {"id":"st-backlog","name":"Backlog","type":"backlog","team":{"id":"team-eng"},"position":1},
                    {"id":"st-todo","name":"Todo","type":"unstarted","team":{"id":"team-eng"},"position":2},
                    {"id":"st-canceled","name":"Canceled","type":"canceled","team":{"id":"team-eng"},"position":3}
                ]}
            })
        } else if query.contains("issueRelationCreate(") {
            assert_eq!(vars["input"], json!({"issueId":"iss-3","relatedIssueId":"iss-1","type":"duplicate"}));
            json!({"issueRelationCreate":{"success":true,"issueRelation":{"id":"rel-3"}}})
        } else if query.contains("IssueDetail") {
            let id = vars["id"].as_str().unwrap();
            let (id, key) = if let Some(number) = id.strip_prefix("ENG-") {
                (format!("iss-{number}"), id.to_string())
            } else {
                (id.to_string(), id.replace("iss-", "ENG-"))
            };
            json!({"issue":triage_issue(&id, &key)})
        } else if query.contains("issueUpdate(") {
            let id = vars["id"].as_str().unwrap();
            let mut issue = triage_issue(id, &id.replace("iss-", "ENG-"));
            match id {
                "iss-1" => {
                    assert_eq!(vars["input"], json!({"stateId":"st-todo"}));
                    issue["state"] = json!({"id":"st-todo","name":"Todo","type":"unstarted"});
                }
                "iss-2" | "iss-3" => {
                    assert_eq!(vars["input"], json!({"stateId":"st-canceled"}));
                    issue["state"] = json!({"id":"st-canceled","name":"Canceled","type":"canceled"});
                }
                "iss-4" => {
                    assert!(vars["input"]["snoozedUntilAt"].is_string());
                    issue["snoozedUntilAt"] = vars["input"]["snoozedUntilAt"].clone();
                }
                _ => panic!("Unexpected id: {id}"),
            }
            json!({"issueUpdate":{"success":true,"issue":issue}})
        } else {
            panic!("Unexpected query: {query}");
        };
        MockResponse::ok(json!({"data":data}))
    })).await;
    let service = service(&server);
    for key in ["ENG-1", "ENG-2", "ENG-3", "ENG-4"] {
        service.get_issue(key).await.unwrap();
    }
    assert_eq!(service.list_triage(None, 50).await.unwrap().len(), 4);
    assert_eq!(
        service.triage_accept("ENG-1").await.unwrap().state_id,
        "st-todo"
    );
    assert_eq!(
        service.triage_decline("ENG-2").await.unwrap().state_id,
        "st-canceled"
    );
    assert_eq!(
        service
            .triage_duplicate("ENG-3", "ENG-1")
            .await
            .unwrap()
            .state_id,
        "st-canceled"
    );
    let until = Utc::now() + Duration::hours(4);
    let snoozed = service.triage_snooze("ENG-4", until).await.unwrap();
    assert_eq!(
        snoozed.snoozed_until_at,
        Some(until.to_rfc3339_opts(SecondsFormat::Millis, true))
    );
    assert!(service.list_triage(None, 50).await.unwrap().is_empty());

    let demo = LinearService::demo().unwrap();
    demo.triage_duplicate("ENG-10", "ENG-1").await.unwrap();
    let detail = demo.get_issue("ENG-10").await.unwrap();
    assert_eq!(detail.relations[0].kind, IssueRelationKind::DuplicateOf);
    assert_eq!(detail.relations[0].other_identifier, "ENG-1");
}
