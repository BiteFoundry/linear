//! Issue relations, attachments, reactions, and comment threads (Wave L2-1d).

use std::sync::{Arc, Mutex};

use linear_cli::{
    auth::LinearCredentials,
    models::{CodedError, IssueRelationKind},
    service::LinearService,
    storage::Storage,
};
use serde_json::{json, Value};

use crate::support::{client_with_credentials, wire_issue_json, MockGraphQlServer, MockResponse};

const USER: &str = r#"{ "id": "usr-2", "name": "sora", "displayName": "Sora" }"#;

fn user() -> Value {
    serde_json::from_str(USER).expect("user json")
}

/// `ENG-1` as Linear returns it when opened: a two-comment thread, relations in both
/// directions (one of a kind that is not surfaced), an attachment, and reactions.
fn opened_issue(without_reply: bool) -> Value {
    let mut comments = vec![json!({
        "id": "cmt-root",
        "body": "Root comment",
        "createdAt": "2026-12-01T09:00:00Z",
        "updatedAt": "2026-12-01T09:00:00Z",
        "user": user(),
        "reactions": [{ "id": "rxn-c", "emoji": "👍", "user": user() }]
    })];
    if !without_reply {
        comments.push(json!({
            "id": "cmt-reply",
            "body": "Threaded reply",
            "createdAt": "2026-12-01T10:00:00Z",
            "updatedAt": "2026-12-01T10:05:00Z",
            "editedAt": "2026-12-01T10:05:00Z",
            "parent": { "id": "cmt-root" },
            "user": null,
            "reactions": []
        }));
    }
    let mut issue = wire_issue_json("iss-1", "ENG-1", "Fix auth", "2026-12-01T09:00:00Z");
    issue["comments"] = json!({ "nodes": comments });
    issue["reactions"] = json!([{ "id": "rxn-i", "emoji": "🎉", "user": null }]);
    issue["relations"] = json!({ "nodes": [
        { "id": "rel-out", "type": "blocks",
          "relatedIssue": { "id": "iss-2", "identifier": "ENG-2", "title": "Delta sync" } },
        { "id": "rel-sim", "type": "similar",
          "relatedIssue": { "id": "iss-9", "identifier": "ENG-9", "title": "Not surfaced" } }
    ] });
    issue["inverseRelations"] = json!({ "nodes": [
        { "id": "rel-in", "type": "duplicate",
          "issue": { "id": "iss-3", "identifier": "ENG-3", "title": "Same bug" } }
    ] });
    issue["attachments"] = json!({ "nodes": [{
        "id": "att-1", "title": "PR #42", "subtitle": "", "sourceType": "github",
        "url": "https://github.com/acme/app/pull/42", "createdAt": "2026-12-01T08:00:00Z"
    }] });
    issue
}

async fn start_server(without_reply: Arc<Mutex<bool>>) -> MockGraphQlServer {
    MockGraphQlServer::start(Arc::new(move |req| {
        let query = req.body["query"].as_str().unwrap_or_default();
        let vars = &req.body["variables"];
        let ok = json!({ "success": true });
        let data = if query.contains("IssueDetail") {
            let issue = match vars["id"].as_str().unwrap_or_default() {
                "ENG-2" | "iss-2" => {
                    wire_issue_json("iss-2", "ENG-2", "Delta sync", "2026-12-01T09:00:00Z")
                }
                _ => opened_issue(*without_reply.lock().expect("lock")),
            };
            json!({ "issue": issue })
        } else if query.contains("UnlinkIssues") {
            json!({ "issueRelationDelete": ok })
        } else if query.contains("LinkIssues") {
            json!({ "issueRelationCreate": { "success": true, "issueRelation": { "id": "rel-new" } } })
        } else if query.contains("LinkAttachment") {
            json!({ "attachmentLinkURL": { "success": true, "attachment": {
                "id": "att-new", "title": vars["title"], "subtitle": null, "sourceType": null,
                "url": vars["url"], "createdAt": "2026-12-01T11:00:00Z"
            } } })
        } else if query.contains("DeleteAttachment") {
            json!({ "attachmentDelete": { "success": vars["id"] != json!("att-locked") } })
        } else if query.contains("AddReaction") {
            json!({ "reactionCreate": { "success": true, "reaction": {
                "id": "rxn-new", "emoji": vars["input"]["emoji"], "user": user()
            } } })
        } else if query.contains("RemoveReaction") {
            json!({ "reactionDelete": ok })
        } else if query.contains("AddComment") {
            json!({ "commentCreate": { "success": true, "comment": {
                "id": "cmt-new", "body": vars["input"]["body"],
                "createdAt": "2026-12-01T11:00:00Z", "updatedAt": "2026-12-01T11:00:00Z",
                "parent": { "id": vars["input"]["parentId"] }, "user": user()
            } } })
        } else if query.contains("EditComment") {
            json!({ "commentUpdate": { "success": true, "comment": {
                "id": vars["id"], "body": vars["input"]["body"],
                "createdAt": "2026-12-01T10:00:00Z", "updatedAt": "2026-12-01T12:00:00Z",
                "editedAt": "2026-12-01T12:00:00Z", "parent": { "id": "cmt-root" }, "user": null
            } } })
        } else if query.contains("DeleteComment") {
            json!({ "commentDelete": ok })
        } else {
            json!({})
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

fn assert_code(err: &anyhow::Error, expected: &str) {
    assert_eq!(
        err.downcast_ref::<CodedError>().expect("CodedError").code(),
        expected
    );
}

fn relations_of(detail: &linear_cli::models::IssueDetail) -> Vec<(&str, IssueRelationKind, &str)> {
    detail
        .relations
        .iter()
        .map(|r| (r.id.as_str(), r.kind, r.other_identifier.as_str()))
        .collect()
}

async fn live_service(without_reply: &Arc<Mutex<bool>>) -> (MockGraphQlServer, LinearService) {
    let server = start_server(Arc::clone(without_reply)).await;
    let client = client_with_credentials(
        &server.endpoint,
        LinearCredentials::personal_api_key("lin_api_extras"),
    );
    let service = LinearService::live_with(client, Storage::open_in_memory().expect("storage"));
    (server, service)
}

#[tokio::test]
async fn opening_an_issue_caches_its_thread_relations_attachments_and_reactions() {
    let without_reply = Arc::new(Mutex::new(false));
    let (_server, service) = live_service(&without_reply).await;

    let detail = service.refresh_issue("ENG-1").await.expect("refresh");
    assert_eq!(detail.comments.len(), 2);
    assert_eq!(detail.comments[0].parent_id, None);
    assert_eq!(detail.comments[1].parent_id.as_deref(), Some("cmt-root"));
    assert!(detail.comments[1].edited_at.is_some());
    // Each relation reads from ENG-1's side; the deprecated `similar` type is dropped.
    assert_eq!(
        relations_of(&detail),
        [
            ("rel-out", IssueRelationKind::Blocks, "ENG-2"),
            ("rel-in", IssueRelationKind::DuplicatedBy, "ENG-3"),
        ]
    );
    assert_eq!(detail.attachments.len(), 1);
    assert_eq!(detail.attachments[0].subtitle, None);
    assert_eq!(detail.attachments[0].source_type.as_deref(), Some("github"));
    let reactions: Vec<_> = detail
        .reactions
        .iter()
        .map(|r| {
            (
                r.id.as_str(),
                r.comment_id.as_deref(),
                r.user_name.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        reactions,
        [
            ("rxn-i", None, None),
            ("rxn-c", Some("cmt-root"), Some("Sora"))
        ]
    );
    // Later reads come from the cache and match what was fetched.
    assert_eq!(service.get_issue("eng-1").await.expect("cached"), detail);

    // A comment deleted in Linear disappears on the next refresh.
    *without_reply.lock().expect("lock") = true;
    let refreshed = service.refresh_issue("ENG-1").await.expect("refresh");
    assert_eq!(refreshed.comments.len(), 1);
    assert_eq!(refreshed.relations.len(), 2);
    assert_eq!(refreshed.reactions.len(), 2);
}

#[tokio::test]
async fn relation_attachment_and_reaction_writes_reach_linear_and_the_cache() {
    let without_reply = Arc::new(Mutex::new(false));
    let (server, service) = live_service(&without_reply).await;
    service.refresh_issue("ENG-1").await.expect("refresh");

    // "ENG-1 is blocked by ENG-2" is Linear's `blocks` relation from ENG-2 to ENG-1.
    let relation = service
        .link_issues("ENG-1", IssueRelationKind::BlockedBy, "ENG-2")
        .await
        .expect("link");
    assert_eq!(
        last_variables(&server)["input"],
        json!({ "issueId": "iss-2", "relatedIssueId": "iss-1", "type": "blocks" })
    );
    assert_eq!(relation.other_identifier, "ENG-2");
    let eng1 = service.get_issue("ENG-1").await.expect("ENG-1");
    assert!(relations_of(&eng1).contains(&("rel-new", IssueRelationKind::BlockedBy, "ENG-2")));
    let eng2 = service.get_issue("ENG-2").await.expect("ENG-2");
    assert_eq!(
        relations_of(&eng2),
        [("rel-new", IssueRelationKind::Blocks, "ENG-1")]
    );

    service.unlink_issues("rel-new").await.expect("unlink");
    assert_eq!(last_variables(&server), json!({ "id": "rel-new" }));
    assert!(service
        .get_issue("ENG-2")
        .await
        .expect("ENG-2")
        .relations
        .is_empty());
    assert_eq!(
        service
            .get_issue("ENG-1")
            .await
            .expect("ENG-1")
            .relations
            .len(),
        2
    );

    let self_link = service
        .link_issues("ENG-1", IssueRelationKind::Related, "eng-1")
        .await
        .expect_err("self link");
    assert_code(&self_link, "invalid_argument");

    let attachment = service
        .attach_link("ENG-1", " https://example.com/design ", Some("Design doc"))
        .await
        .expect("attach");
    assert_eq!(
        last_variables(&server),
        json!({ "issueId": "iss-1", "url": "https://example.com/design", "title": "Design doc" })
    );
    assert_eq!(attachment.title, "Design doc");
    assert_eq!(
        service
            .get_issue("ENG-1")
            .await
            .expect("ENG-1")
            .attachments
            .len(),
        2
    );
    let bad_url = service
        .attach_link("ENG-1", "ftp://example.com/file", None)
        .await
        .expect_err("non-web URL");
    assert_code(&bad_url, "invalid_argument");
    service.remove_attachment("att-new").await.expect("detach");
    assert_eq!(
        service
            .get_issue("ENG-1")
            .await
            .expect("ENG-1")
            .attachments
            .len(),
        1
    );
    // Linear refusing a deletion surfaces as an error and leaves the cache alone.
    let refused = service
        .remove_attachment("att-locked")
        .await
        .expect_err("refused");
    assert_code(&refused, "api_error");

    // A reaction names exactly one target.
    let on_comment = service
        .react_to_comment("cmt-root", "🔥")
        .await
        .expect("react to comment");
    assert_eq!(
        last_variables(&server)["input"],
        json!({ "commentId": "cmt-root", "emoji": "🔥" })
    );
    assert_eq!(on_comment.comment_id.as_deref(), Some("cmt-root"));
    assert_eq!(on_comment.user_name.as_deref(), Some("Sora"));
    service
        .react_to_issue("ENG-1", "🔥")
        .await
        .expect("react to issue");
    assert_eq!(
        last_variables(&server)["input"],
        json!({ "issueId": "iss-1", "emoji": "🔥" })
    );
    assert_eq!(
        service
            .get_issue("ENG-1")
            .await
            .expect("ENG-1")
            .reactions
            .len(),
        3
    );
    service.remove_reaction("rxn-new").await.expect("unreact");
    assert_eq!(
        service
            .get_issue("ENG-1")
            .await
            .expect("ENG-1")
            .reactions
            .len(),
        2
    );

    // Linear changes a duplicate's state when it is marked, so the duplicate is re-read.
    service
        .link_issues("ENG-2", IssueRelationKind::DuplicateOf, "ENG-1")
        .await
        .expect("mark duplicate");
    let requests = server.requests();
    let last = requests.last().expect("a request was recorded");
    assert!(last.body["query"]
        .as_str()
        .unwrap_or_default()
        .contains("IssueDetail"));
    assert_eq!(last.body["variables"], json!({ "id": "iss-2" }));
}

#[tokio::test]
async fn comment_replies_edits_and_deletes_reach_linear_and_the_cache() {
    let without_reply = Arc::new(Mutex::new(false));
    let (server, service) = live_service(&without_reply).await;
    service.refresh_issue("ENG-1").await.expect("refresh");

    // Replying to a reply stays in the same one-level thread.
    let reply = service
        .reply_to_comment("cmt-reply", " Agreed ")
        .await
        .expect("reply");
    assert_eq!(
        last_variables(&server)["input"],
        json!({ "issueId": "iss-1", "body": "Agreed", "parentId": "cmt-root" })
    );
    assert_eq!(reply.parent_id.as_deref(), Some("cmt-root"));
    assert_eq!(
        service
            .get_issue("ENG-1")
            .await
            .expect("ENG-1")
            .comments
            .len(),
        3
    );

    let edited = service
        .edit_comment("cmt-reply", "Edited body")
        .await
        .expect("edit");
    assert_eq!(
        last_variables(&server),
        json!({ "id": "cmt-reply", "input": { "body": "Edited body" } })
    );
    assert_eq!(edited.edited_at.as_deref(), Some("2026-12-01T12:00:00Z"));
    let cached = service.get_issue("ENG-1").await.expect("ENG-1");
    let cached_reply = cached
        .comments
        .iter()
        .find(|c| c.id == "cmt-reply")
        .expect("reply cached");
    assert_eq!(cached_reply.body, "Edited body");
    assert_eq!(cached_reply.parent_id.as_deref(), Some("cmt-root"));

    let empty = service
        .edit_comment("cmt-reply", "   ")
        .await
        .expect_err("empty body");
    assert_code(&empty, "invalid_argument");

    // Deleting a thread's first comment takes its replies and their reactions with it.
    service.delete_comment("cmt-root").await.expect("delete");
    assert_eq!(last_variables(&server), json!({ "id": "cmt-root" }));
    let after = service.get_issue("ENG-1").await.expect("ENG-1");
    assert!(after.comments.is_empty());
    assert!(after.reactions.iter().all(|r| r.comment_id.is_none()));
    let gone = service
        .react_to_comment("cmt-root", "👍")
        .await
        .expect_err("deleted comment");
    assert_code(&gone, "not_found");
}

#[tokio::test]
async fn demo_workspace_supports_issue_extras_offline() {
    let service = LinearService::demo().expect("demo service");
    let eng1 = service.get_issue("ENG-1").await.expect("ENG-1");
    assert_eq!(
        relations_of(&eng1),
        [("rel-1", IssueRelationKind::Blocks, "ENG-2")]
    );
    assert_eq!(eng1.attachments.len(), 2);
    assert_eq!(eng1.reactions.len(), 3);
    let eng2 = service.get_issue("ENG-2").await.expect("ENG-2");
    assert_eq!(
        relations_of(&eng2),
        [
            ("rel-1", IssueRelationKind::BlockedBy, "ENG-1"),
            ("rel-2", IssueRelationKind::Related, "ENG-3"),
        ]
    );
    // Seeded relations name real demo issues by their current titles.
    for relation in eng1.relations.iter().chain(&eng2.relations) {
        let other = service
            .get_issue(&relation.other_identifier)
            .await
            .expect("related issue")
            .issue;
        assert_eq!(other.id, relation.other_issue_id);
        assert_eq!(other.title, relation.other_title);
    }

    // A deleted comment stops matching full-text search.
    let hits = service
        .search_issues("monotonically", None, 10)
        .await
        .expect("search");
    assert_eq!(hits.len(), 1);
    service.delete_comment("cmt-3").await.expect("delete");
    assert!(service
        .search_issues("monotonically", None, 10)
        .await
        .expect("search")
        .is_empty());

    let reply = service
        .reply_to_comment("cmt-2", "Sounds right")
        .await
        .expect("reply");
    assert_eq!(reply.parent_id.as_deref(), Some("cmt-2"));
    let edited = service
        .edit_comment(&reply.id, "Sounds right to me")
        .await
        .expect("edit");
    assert!(edited.edited_at.is_some());
    assert_eq!(edited.parent_id.as_deref(), Some("cmt-2"));

    let relation = service
        .link_issues("ENG-4", IssueRelationKind::DuplicateOf, "ENG-3")
        .await
        .expect("link");
    let eng3 = service.get_issue("ENG-3").await.expect("ENG-3");
    assert!(relations_of(&eng3).contains(&(
        relation.id.as_str(),
        IssueRelationKind::DuplicatedBy,
        "ENG-4"
    )));
    service.unlink_issues(&relation.id).await.expect("unlink");
    let twice = service
        .unlink_issues(&relation.id)
        .await
        .expect_err("already unlinked");
    assert_code(&twice, "not_found");

    let attachment = service
        .attach_link("ENG-4", "https://example.com/spec", None)
        .await
        .expect("attach");
    assert_eq!(attachment.title, "https://example.com/spec");
    let reaction = service.react_to_issue("ENG-4", "🚀").await.expect("react");
    let eng4 = service.get_issue("ENG-4").await.expect("ENG-4");
    assert_eq!(eng4.attachments.len(), 1);
    assert_eq!(eng4.reactions, std::slice::from_ref(&reaction));
    service
        .remove_reaction(&reaction.id)
        .await
        .expect("unreact");
    let twice = service
        .remove_reaction(&reaction.id)
        .await
        .expect_err("already removed");
    assert_code(&twice, "not_found");
}
