//! Deterministic inbox notifications for the demo workspace.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use crate::models::LinearNotification;

pub(crate) type ArchivedInbox = Arc<Mutex<HashMap<String, LinearNotification>>>;

pub(crate) fn archived_inbox() -> ArchivedInbox {
    let mut notification = demo_notifications().remove(0);
    notification.id = "ntf-archived".into();
    Arc::new(Mutex::new(HashMap::from([(
        notification.id.clone(),
        notification,
    )])))
}

struct DemoNotificationSpec {
    id: &'static str,
    kind: &'static str,
    actor: &'static str,
    issue: Option<(&'static str, &'static str, &'static str)>,
    comment: Option<(&'static str, &'static str)>,
    project: Option<(&'static str, &'static str)>,
    read: bool,
    created_at: &'static str,
}

const DEMO_NOTIFICATIONS: &[DemoNotificationSpec] = &[
    DemoNotificationSpec {
        id: "ntf-1",
        kind: "issueAssignedToYou",
        actor: "Sora Tanaka",
        issue: Some((
            "iss-eng-1",
            "ENG-1",
            "Enforce raw Authorization header for lin_api_ personal keys",
        )),
        comment: None,
        project: None,
        read: false,
        created_at: "2026-11-30T11:40:00Z",
    },
    DemoNotificationSpec {
        id: "ntf-2",
        kind: "issueNewComment",
        actor: "Jordan Lee",
        issue: Some((
            "iss-eng-2",
            "ENG-2",
            "Implement Relay cursor incremental delta sync via updatedAt",
        )),
        comment: Some((
            "cmt-ntf-2",
            "Can we cap the page size at 50 for the first sync?",
        )),
        project: None,
        read: false,
        created_at: "2026-11-30T11:10:00Z",
    },
    DemoNotificationSpec {
        id: "ntf-3",
        kind: "issueMention",
        actor: "Sora Tanaka",
        issue: Some((
            "iss-des-4",
            "DES-4",
            "Wire Ctrl+K command palette with fuzzy Linear actions",
        )),
        comment: None,
        project: None,
        read: false,
        created_at: "2026-11-30T10:20:00Z",
    },
    DemoNotificationSpec {
        id: "ntf-4",
        kind: "issueStatusChanged",
        actor: "Minji Park",
        issue: Some((
            "iss-eng-3",
            "ENG-3",
            "Add trigram FTS5 index with Korean CJK LIKE fallback",
        )),
        comment: None,
        project: None,
        read: true,
        created_at: "2026-11-29T16:05:00Z",
    },
    DemoNotificationSpec {
        id: "ntf-5",
        kind: "projectUpdateCreated",
        actor: "Jordan Lee",
        issue: None,
        comment: None,
        project: Some(("proj-sqlite", "Offline SQLite Sync")),
        read: true,
        created_at: "2026-11-28T09:30:00Z",
    },
];

/// Builds the demo inbox notifications (three unread), newest first.
pub fn demo_notifications() -> Vec<LinearNotification> {
    DEMO_NOTIFICATIONS
        .iter()
        .map(|s| LinearNotification {
            id: s.id.into(),
            notification_type: s.kind.into(),
            read_at: s.read.then(|| s.created_at.to_string()),
            snoozed_until_at: None,
            created_at: s.created_at.into(),
            updated_at: s.created_at.into(),
            actor_name: Some(s.actor.into()),
            issue_id: s.issue.map(|(id, _, _)| id.into()),
            issue_identifier: s.issue.map(|(_, key, _)| key.into()),
            issue_title: s.issue.map(|(_, _, title)| title.into()),
            comment_id: s.comment.map(|(id, _)| id.into()),
            comment_body: s.comment.map(|(_, body)| body.into()),
            project_id: s.project.map(|(id, _)| id.into()),
            project_name: s.project.map(|(_, name)| name.into()),
            ..Default::default()
        })
        .chain(
            [
                (
                    "ntf-6",
                    "documentMention",
                    "Doc",
                    "doc-sync-design",
                    "Delta sync design",
                    "https://linear.app/bitefoundry-demo/document/doc-sync-design",
                ),
                (
                    "ntf-7",
                    "initiativeNewComment",
                    "Init",
                    "init-offline",
                    "Offline-first terminal",
                    "https://linear.app/bitefoundry-demo/initiative/init-offline",
                ),
                (
                    "ntf-8",
                    "pullRequestMention",
                    "PR",
                    "pr-demo-17",
                    "Support offline sync",
                    "https://github.com/BiteFoundry/linear/pull/17",
                ),
            ]
            .map(
                |(id, event, kind, subject, title, url)| LinearNotification {
                    id: id.into(),
                    notification_type: event.into(),
                    created_at: "2026-11-27T09:30:00Z".into(),
                    updated_at: "2026-11-27T09:30:00Z".into(),
                    read_at: Some("2026-11-27T09:30:00Z".into()),
                    subject_kind: Some(kind.into()),
                    subject_id: Some(subject.into()),
                    subject_title: Some(title.into()),
                    subject_url: Some(url.into()),
                    ..Default::default()
                },
            ),
        )
        .collect()
}
