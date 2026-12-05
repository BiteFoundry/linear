//! Demo projects with their milestones and status updates.

use anyhow::Result;

use crate::{
    models::{
        LinearProject, ProjectDetail, ProjectHealth, ProjectMilestone, ProjectStatus, ProjectUpdate,
    },
    storage::Storage,
};

/// `(id, name, target date, progress)` of a demo milestone.
type MilestoneSeed = (&'static str, &'static str, &'static str, f64);
/// `(id, author, created at, health, body)` of a demo status update.
type UpdateSeed = (
    &'static str,
    &'static str,
    &'static str,
    ProjectHealth,
    &'static str,
);

struct ProjectSeed {
    id: &'static str,
    name: &'static str,
    /// `(category, name)`.
    status: (&'static str, &'static str),
    progress: f64,
    health: ProjectHealth,
    start_date: &'static str,
    target_date: &'static str,
    lead: &'static str,
    description: &'static str,
    milestones: &'static [MilestoneSeed],
    updates: &'static [UpdateSeed],
}

const SEEDS: &[ProjectSeed] = &[
    ProjectSeed {
        id: "proj-sqlite",
        name: "Offline SQLite Sync",
        status: ("started", "In Progress"),
        progress: 0.72,
        health: ProjectHealth::OnTrack,
        start_date: "2026-11-02",
        target_date: "2026-12-15",
        lead: "Alex Kim",
        description: "2-lane GraphQL delta sync and trigram FTS5 search.",
        milestones: &[
            ("ms-sqlite-1", "Delta sync", "2026-11-25", 1.0),
            ("ms-sqlite-2", "FTS5 search", "2026-12-05", 0.6),
            ("ms-sqlite-3", "Offline writes", "2026-12-15", 0.2),
        ],
        updates: &[
            (
                "pupd-sqlite-2",
                "Alex Kim",
                "2026-11-28T10:00:00Z",
                ProjectHealth::OnTrack,
                "Delta sync shipped. Trigram search is in review; offline writes start next week.",
            ),
            (
                "pupd-sqlite-1",
                "Alex Kim",
                "2026-11-14T10:00:00Z",
                ProjectHealth::AtRisk,
                "Cursor paging loses issues updated within the same second. Investigating.",
            ),
        ],
    },
    ProjectSeed {
        id: "proj-kanban",
        name: "Kanban Board & Drag-Drop",
        status: ("started", "In Progress"),
        progress: 0.58,
        health: ProjectHealth::AtRisk,
        start_date: "2026-11-09",
        target_date: "2026-12-20",
        lead: "Minji Park",
        description: "60fps TUI Kanban board with optimistic drag-and-drop.",
        milestones: &[
            ("ms-kanban-1", "Board layout", "2026-11-30", 1.0),
            ("ms-kanban-2", "Drag and drop", "2026-12-20", 0.3),
        ],
        updates: &[(
            "pupd-kanban-1",
            "Minji Park",
            "2026-11-27T09:30:00Z",
            ProjectHealth::AtRisk,
            "Drag-and-drop flickers on Windows Terminal. The target date holds if the fix lands this week.",
        )],
    },
    ProjectSeed {
        id: "proj-mcp",
        name: "AI Agent MCP Suite",
        status: ("planned", "Planned"),
        progress: 0.35,
        health: ProjectHealth::OnTrack,
        start_date: "2026-12-01",
        target_date: "2027-01-10",
        lead: "Jordan Lee",
        description: "20 hardened stdio MCP tools + local HTTP API on :8794.",
        milestones: &[],
        updates: &[],
    },
];

pub(super) fn demo_projects() -> Vec<LinearProject> {
    SEEDS.iter().map(project).collect()
}

/// The statuses a demo project can be moved to.
pub fn demo_project_statuses() -> Vec<ProjectStatus> {
    [
        ("backlog", "Backlog"),
        ("planned", "Planned"),
        ("started", "In Progress"),
        ("paused", "Paused"),
        ("completed", "Completed"),
        ("canceled", "Canceled"),
    ]
    .into_iter()
    .map(|(kind, name)| ProjectStatus {
        id: format!("pstatus-{kind}"),
        name: name.to_string(),
        kind: kind.to_string(),
    })
    .collect()
}

pub(super) fn seed_demo_project_details(storage: &Storage) -> Result<()> {
    for seed in SEEDS {
        let milestones = seed.milestones.iter().zip(1_u8..).map(
            |(&(id, name, target_date, progress), order)| ProjectMilestone {
                id: id.into(),
                project_id: seed.id.into(),
                name: name.into(),
                description: None,
                target_date: Some(target_date.into()),
                sort_order: f64::from(order),
                progress,
            },
        );
        let updates = seed
            .updates
            .iter()
            .map(|&(id, author, created_at, health, body)| ProjectUpdate {
                id: id.into(),
                project_id: seed.id.into(),
                body: body.into(),
                health: Some(health),
                user_name: Some(author.into()),
                created_at: created_at.into(),
                url: None,
            });
        storage.store_project_detail(&ProjectDetail {
            overview: super::v03::project_overview(seed.id),
            project: project(seed),
            milestones: milestones.collect(),
            updates: updates.collect(),
        })?;
    }
    Ok(())
}

fn project(seed: &ProjectSeed) -> LinearProject {
    LinearProject {
        archived: false,
        id: seed.id.into(),
        name: seed.name.into(),
        state: seed.status.0.into(),
        progress: seed.progress,
        target_date: Some(seed.target_date.into()),
        lead_name: Some(seed.lead.into()),
        description: Some(seed.description.into()),
        status_name: Some(seed.status.1.into()),
        health: Some(seed.health),
        start_date: Some(seed.start_date.into()),
        url: None,
        updated_at: None,
    }
}
