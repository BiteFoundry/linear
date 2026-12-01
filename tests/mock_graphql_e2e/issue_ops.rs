use std::sync::Arc;

use linear_cli::{
    auth::LinearCredentials,
    models::{EstimationType, IssueFilter, UpdateIssueInput},
    service::{issue_ops::team_estimation_choices, LinearService, UpdateIssueRequest},
    storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, wire_issue_json, MockGraphQlServer, MockResponse};

fn metadata() -> Value {
    json!({
        "teams": {"nodes": [
            {"id":"team-eng","key":"ENG","name":"Engineering","cyclesEnabled":false,
             "triageEnabled":false,"issueEstimationType":"tShirt","issueEstimationAllowZero":true,
             "issueEstimationExtended":true,"defaultIssueState":{"id":"st-prog"}},
            {"id":"team-des","key":"DES","name":"Design","defaultIssueState":{"id":"st-design"}}
        ]},
        "workflowStates":{"nodes":[
            {"id":"st-design","name":"Open","type":"unstarted","team":{"id":"team-des"}}
        ]},
        "projects":{"nodes":[{"id":"proj-1","name":"Offline Sync"}]},
        "issueLabels":{"nodes":[{"id":"lbl-1","name":"perf","color":"#304055"}]}
    })
}

fn sample_issue() -> Value {
    let mut issue = wire_issue_json("iss-7", "ENG-7", "Issue operations", "2026-12-01T09:00:00Z");
    issue["creator"] = json!({"id":"usr-2","name":"Sam","displayName":"Sam Example"});
    issue["projectMilestone"] = json!({"id":"ms-1","name":"Kickoff"});
    issue["snoozedUntilAt"] = json!("2026-12-02T09:00:00Z");
    issue
}

fn mock_payload(body: &Value) -> Value {
    let query = body["query"].as_str().unwrap();
    let mut issue = sample_issue();
    let subscriber = json!({"id":"usr-1","name":"Alex","displayName":"Alex Example"});
    if query.contains("WorkspaceMetadata") {
        assert!(query.contains("issueEstimationExtended") && query.contains("defaultIssueState"));
        return metadata();
    }
    if query.contains("subscribers(first: 1, filter:") {
        assert_eq!(body["variables"], json!({"id":"iss-7","viewer":"usr-1"}));
        return json!({"payload":{"subscribers":{"nodes":[{"id":"usr-1"}]}}});
    }
    if query.contains("IssueDetail") {
        assert!(query.contains("subscribers(first: 50)") && query.contains("snoozedUntilAt"));
        issue["subscribers"] = json!({"nodes":[subscriber]});
        return json!({"issue": issue});
    }
    if query.contains("issueUnarchive") {
        return json!({"issueUnarchive":{"success":true}});
    }
    if query.contains("issueLabelCreate") {
        assert_eq!(
            body["variables"]["input"],
            json!({"name":"QA","color":"#052036","teamId":"team-eng"})
        );
        return json!({"payload":{"success":true,"issueLabel":{"id":"lbl-2","name":"QA",
            "color":"#052036","team":{"id":"team-eng"}}}});
    }
    if query.contains("issueSubscribe(") || query.contains("issueUnsubscribe(") {
        assert!(query.contains("subscribers(first: 50)"));
        let nodes = if query.contains("issueSubscribe(") {
            vec![subscriber]
        } else {
            Vec::new()
        };
        issue["subscribers"] = json!({"nodes":nodes});
    } else if query.contains("issueAddLabel(") || query.contains("issueRemoveLabel(") {
        let vars = &body["variables"];
        assert_eq!(vars, &json!({"id":"iss-7","labelId":"lbl-2"}));
        if query.contains("issueAddLabel(") {
            issue["labels"]["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"lbl-2","name":"QA"}));
        }
    } else if query.contains("issueReminder(") {
        assert_eq!(
            body["variables"],
            json!({"id":"iss-7","reminderAt":"2026-12-25T09:00:00.000Z"})
        );
    } else if query.contains("issueDelete(") {
        assert_eq!(body["variables"], json!({"id":"iss-7"}));
    } else if query.contains("issueUpdate(") {
        let input = &body["variables"]["input"];
        if input.get("teamId").is_some() {
            assert_eq!(
                input,
                &json!({"teamId":"team-des","stateId":"st-design","projectMilestoneId":null})
            );
            issue["identifier"] = json!("DES-42");
            issue["team"] = json!({"id":"team-des","key":"DES"});
            issue["projectMilestone"] = Value::Null;
        } else {
            assert_eq!(
                input,
                &json!({"snoozedUntilAt":"2026-12-03T09:00:00Z","estimate":null})
            );
        }
        return json!({"issueUpdate":{"success":true,"issue":issue}});
    } else {
        panic!("Unexpected GraphQL operation: {query}");
    }
    json!({"payload":{"success":true,"issue":issue}})
}

#[tokio::test]
async fn issue_operations_round_trip_through_graphql_and_sqlite() {
    let server = MockGraphQlServer::start(Arc::new(|req| {
        MockResponse::ok(json!({"data": mock_payload(&req.body)}))
    }))
    .await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_issue_ops"),
    );
    let service = LinearService::live_with(client.clone(), Storage::open_in_memory().unwrap());
    let id = "iss-7";

    let teams = service.list_teams().await.unwrap();
    let eng = teams.iter().find(|t| t.key == "ENG").unwrap();
    assert!(!eng.cycles_enabled && !eng.triage_enabled);
    assert_eq!(eng.default_issue_state_id.as_deref(), Some("st-prog"));
    assert_eq!(eng.estimation_type, EstimationType::TShirt);
    let choices = team_estimation_choices(eng);
    assert_eq!(choices.first(), Some(&(0.0, "0".into())));
    assert_eq!(choices.last(), Some(&(21.0, "XXXL".into())));
    assert!(team_estimation_choices(&teams[0]).is_empty());
    for (kind, fifth, seventh) in [
        (EstimationType::Exponential, 16.0, 64.0),
        (EstimationType::Fibonacci, 8.0, 21.0),
        (EstimationType::Linear, 5.0, 7.0),
    ] {
        let mut team = eng.clone();
        team.estimation_type = kind;
        team.estimation_allow_zero = false;
        assert_eq!(team_estimation_choices(&team)[6].0, seventh);
        team.estimation_extended = false;
        let choices = team_estimation_choices(&team);
        assert_eq!(choices.len(), 5);
        assert_eq!(choices[4].0, fifth);
    }

    let detail = service.refresh_issue(id).await.unwrap().issue;
    assert_eq!(detail.creator_name.as_deref(), Some("Sam Example"));
    assert_eq!(detail.project_milestone_name.as_deref(), Some("Kickoff"));
    assert_eq!(
        detail.snoozed_until_at.as_deref(),
        Some("2026-12-02T09:00:00Z")
    );
    assert_eq!(detail.subscriber_names, ["Alex Example"]);
    assert_eq!(
        service.subscribe_issue(id).await.unwrap().subscriber_ids,
        ["usr-1"]
    );

    let label = service
        .create_label("QA", Some("ENG"), Some("#052036"))
        .await
        .unwrap();
    assert_eq!(label.team_id.as_deref(), Some("team-eng"));
    assert_eq!(
        service.add_issue_label(id, "qa").await.unwrap().label_ids,
        ["lbl-1", "lbl-2"]
    );
    let removed = service.remove_issue_label(id, &label.id).await.unwrap();
    assert_eq!(removed.label_ids, ["lbl-1"]);
    assert_eq!(
        service.get_issue(id).await.unwrap().issue.subscriber_ids,
        ["usr-1"]
    );
    let (_, subscribed) = service
        .toggle_issue_subscription(id, Some("usr-1"))
        .await
        .unwrap();
    assert!(!subscribed);
    service.unsubscribe_issue(id).await.unwrap();
    assert!(service
        .get_issue(id)
        .await
        .unwrap()
        .issue
        .subscriber_ids
        .is_empty());

    service
        .remind_issue(id, "2026-12-25T18:00:00+09:00")
        .await
        .unwrap();
    client
        .update_issue(
            id,
            &UpdateIssueInput {
                snoozed_until_at: Some("2026-12-03T09:00:00Z".into()),
                clear_estimate: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let moved = service
        .update_issue(
            id,
            &UpdateIssueRequest {
                team: Some("DES".into()),
                milestone: Some("none".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (moved.identifier.as_str(), moved.team_key.as_str()),
        ("DES-42", "DES")
    );
    assert_eq!(moved.project_milestone_id, None);
    assert!(service.delete_issue("DES-42").await.unwrap().archived);
    assert!(service
        .storage()
        .list_issues_filtered(&IssueFilter::default())
        .unwrap()
        .is_empty());
    assert!(!service.unarchive_issue("DES-42").await.unwrap().archived);
    assert_eq!(service.storage().count_issues().unwrap(), 1);
}

#[tokio::test]
async fn demo_reminder_and_labels_preserve_existing_data() {
    let service = LinearService::demo().unwrap();
    let before = service.get_issue("ENG-1").await.unwrap().issue;
    let new = service.create_label("New Label", None, None).await.unwrap();
    let added = service.add_issue_label(&before.id, &new.id).await.unwrap();
    assert!(added.label_ids.contains(&new.id));
    let removed = service
        .remove_issue_label(&before.id, &new.id)
        .await
        .unwrap();
    assert_eq!(removed.label_ids, before.label_ids);
    let at = service.remind_issue(&before.id, "1h").await.unwrap();
    let reminder = service
        .list_inbox(true)
        .await
        .unwrap()
        .into_iter()
        .find(|n| n.notification_type == "issueReminder")
        .unwrap();
    assert_eq!(reminder.issue_id.as_ref(), Some(&before.id));
    assert_eq!(reminder.snoozed_until_at.as_ref(), Some(&at));
    assert!(!service
        .list_inbox(false)
        .await
        .unwrap()
        .iter()
        .any(|n| n.id == reminder.id));
}
