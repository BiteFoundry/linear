//! Demo documents, initiatives, and custom views.

use anyhow::Result;

use crate::{
    models::{CustomView, LinearDocument, LinearInitiative, LinearIssue, ProjectHealth},
    storage::Storage,
};

const SYNC_DESIGN: &str = "\
# Delta sync design

Issues are fetched with `orderBy: updatedAt` and a stored cursor, so every run after the
first only asks for what changed.

## Cursor

- The cursor is the newest `updatedAt` seen so far.
- The filter uses `gte`, so the newest issue is fetched again; upserts make that harmless.

## Open questions

- How far back should a cold start page?
";

const KANBAN_SPEC: &str = "\
# Kanban drag-and-drop spec

Dragging a card to another column moves the issue to that column's workflow state.

1. The card moves at once (optimistic update).
2. The mutation is sent in the background.
3. On failure the card returns and a toast explains why.
";

const ONBOARDING: &str = "\
# 팀 온보딩 가이드

새로 합류한 분을 위한 첫 주 안내입니다.

- 첫날: `linear login`으로 로그인하고 내 이슈 목록을 확인합니다.
- 둘째 날: 칸반 보드에서 이슈를 옮겨 보고 단축키를 익힙니다.
- 셋째 날: 첫 이슈를 맡아 브랜치를 만들고 리뷰를 요청합니다.
";

pub(super) fn seed_demo_knowledge(storage: &Storage) -> Result<()> {
    storage.upsert_documents(&demo_documents())?;
    storage.replace_initiatives(&demo_initiatives())?;
    storage.replace_custom_views(&demo_custom_views())?;
    // What each demo view lists, as `LinearService::get_view_issues` answers for it.
    let issues = super::demo_issues();
    type Lists = fn(&LinearIssue) -> bool;
    let lists: [(&str, Lists); 3] = [
        ("view-mine", |i| {
            i.assignee_id.as_deref() == Some("usr-alex")
        }),
        ("view-urgent", |i| i.priority == 1),
        ("view-bugs", |i| i.label_names.iter().any(|l| l == "bug")),
    ];
    for (view_id, lists_issue) in lists {
        let listed = issues.iter().filter(|i| !i.archived && lists_issue(i));
        let ids: Vec<&str> = listed.map(|i| i.id.as_str()).collect();
        storage.store_view_issues(view_id, &ids)?;
    }
    Ok(())
}

fn demo_documents() -> Vec<LinearDocument> {
    let document = |id: &str, title: &str, content: &str, updated_at: &str| LinearDocument {
        archived: false,
        id: id.into(),
        title: title.into(),
        content: Some(content.into()),
        icon: None,
        slug_id: id.trim_start_matches("doc-").into(),
        url: format!("https://linear.app/bitefoundry-demo/document/{id}"),
        issue_id: None,
        project_id: None,
        project_name: None,
        initiative_id: None,
        initiative_name: None,
        creator_name: Some("Alex Kim".into()),
        created_at: "2026-11-10T09:00:00.000Z".into(),
        updated_at: updated_at.into(),
    };
    vec![
        LinearDocument {
            project_id: Some("proj-sqlite".into()),
            project_name: Some("Offline SQLite Sync".into()),
            ..document(
                "doc-sync-design",
                "Delta sync design",
                SYNC_DESIGN,
                "2026-11-28T10:00:00.000Z",
            )
        },
        LinearDocument {
            issue_id: None,
            project_id: Some("proj-kanban".into()),
            project_name: Some("Kanban Board & Drag-Drop".into()),
            creator_name: Some("Minji Park".into()),
            ..document(
                "doc-kanban-spec",
                "Kanban drag-and-drop spec",
                KANBAN_SPEC,
                "2026-11-26T14:00:00.000Z",
            )
        },
        LinearDocument {
            initiative_id: Some("init-offline".into()),
            initiative_name: Some("Offline-first terminal".into()),
            ..document(
                "doc-onboarding",
                "팀 온보딩 가이드",
                ONBOARDING,
                "2026-11-20T08:00:00.000Z",
            )
        },
    ]
}

fn demo_initiatives() -> Vec<LinearInitiative> {
    vec![
        LinearInitiative {
            id: "init-offline".into(),
            name: "Offline-first terminal".into(),
            description: Some("Everything a daily Linear user needs, without a browser.".into()),
            status: "active".into(),
            health: Some(ProjectHealth::OnTrack),
            target_date: Some("2027-01-31".into()),
            owner_name: Some("Alex Kim".into()),
            url: None,
            project_ids: vec!["proj-sqlite".into(), "proj-kanban".into()],
        },
        LinearInitiative {
            id: "init-agents".into(),
            name: "Agent-ready workspace".into(),
            description: Some("Let coding agents read and update issues safely.".into()),
            status: "planned".into(),
            health: None,
            target_date: Some("2027-03-31".into()),
            owner_name: Some("Jordan Lee".into()),
            url: None,
            project_ids: vec!["proj-mcp".into()],
        },
    ]
}

fn demo_custom_views() -> Vec<CustomView> {
    [
        ("view-mine", "My issues", "Everything assigned to me", false),
        ("view-urgent", "Urgent", "Priority: urgent", true),
        ("view-bugs", "Bugs", "Label: bug", true),
    ]
    .into_iter()
    .map(|(id, name, description, shared)| CustomView {
        id: id.into(),
        name: name.into(),
        description: Some(description.into()),
        icon: None,
        color: None,
        shared,
        model_name: "Issue".into(),
        team_id: None,
        owner_name: Some("Alex Kim".into()),
        filter_data: Some(match id {
            "view-mine" => serde_json::json!({"assignee": {"id": {"in": ["usr-alex"]}}}),
            "view-urgent" => serde_json::json!({"priority": {"in": [1]}}),
            _ => serde_json::json!({"labels": {"some": {"id": {"in": ["lbl-bug"]}}}}),
        }),
    })
    .collect()
}
