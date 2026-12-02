//! Deterministic zero-login Linear workspace fixture (`linear --demo`).
//!
//! Seeds an in-memory SQLite [`Storage`] with:
//! - 2 teams (`ENG` Backend & Core, `DES` Design Systems)
//! - 7 workflow states per team (`Triage`, `Backlog`, `Todo`, `In Progress`, `In Review`, `Done`, `Canceled`)
//! - Active `Cycle 14` + prior `Cycle 13`
//! - 3 projects (`Offline SQLite Sync`, `Kanban Board & Drag-Drop`, `AI Agent MCP Suite`)
//! - 6 labels and 4 users
//! - 20 realistic issues (with sub-issues, Markdown descriptions, comments, priorities, and labels)
//! - 5 inbox notifications (3 unread)
//! - 2 issue relations, 2 attachments, and 3 reactions

mod extras;
pub(crate) mod inbox;
mod knowledge;
mod projects;
pub(crate) mod v03;
pub(crate) mod v04;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    models::{
        LinearComment, LinearCycle, LinearIssue, LinearLabel, LinearOrganization, LinearTeam,
        LinearUser, LinearViewer, ViewerContext, WorkflowState, WorkflowStateType,
        WorkspaceMetadata,
    },
    storage::Storage,
};

pub use inbox::demo_notifications;
pub use projects::demo_project_statuses;

/// Summary returned by `linear demo` smoke-checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemoSummary {
    pub organization: String,
    pub viewer: String,
    pub teams: usize,
    pub workflow_states: usize,
    pub cycles: usize,
    pub projects: usize,
    pub labels: usize,
    pub users: usize,
    pub issues: usize,
}

/// Deterministic viewer & organization context for `--demo` mode.
pub fn demo_viewer_context() -> ViewerContext {
    ViewerContext {
        viewer: LinearViewer {
            id: "usr-alex".to_string(),
            name: "Alex Kim".to_string(),
            display_name: "Alex Kim".to_string(),
            email: Some("alex@bitefoundry.dev".to_string()),
            admin: true,
            active: true,
        },
        organization: LinearOrganization {
            id: "org-bitefoundry-demo".to_string(),
            name: "BiteFoundry Demo".to_string(),
            url_key: "bitefoundry-demo".to_string(),
        },
    }
}

/// Creates a fresh in-memory [`Storage`] populated with the complete deterministic demo workspace.
pub fn load_demo_storage() -> Result<Storage> {
    let storage = Storage::open_in_memory()?;
    seed_demo_storage(&storage)?;
    Ok(storage)
}

/// Populates an existing [`Storage`] with the deterministic demo workspace.
pub fn seed_demo_storage(storage: &Storage) -> Result<()> {
    storage.upsert_workspace_metadata(&demo_workspace_metadata())?;
    storage.upsert_issues(&demo_issues(), true)?;
    storage.replace_favorites(&v03::favorites())?;
    for (issue_id, comments) in demo_comments() {
        storage.upsert_comments(issue_id, &comments)?;
    }
    extras::seed_demo_issue_extras(storage)?;
    projects::seed_demo_project_details(storage)?;
    knowledge::seed_demo_knowledge(storage)?;
    storage.replace_notifications(&demo_notifications())?;
    storage.set_sync_cursor(
        crate::sync::ISSUES_UPDATED_AT_CURSOR_KEY,
        "2026-11-30T12:00:00Z",
    )?;
    Ok(())
}

/// Computes counts over a populated demo [`Storage`].
pub fn demo_summary(storage: &Storage) -> Result<DemoSummary> {
    let ctx = demo_viewer_context();
    Ok(DemoSummary {
        organization: ctx.organization.name,
        viewer: ctx.viewer.display_name,
        teams: storage.list_teams()?.len(),
        workflow_states: storage.list_workflow_states(None)?.len(),
        cycles: storage.list_cycles(None)?.len(),
        projects: storage.list_projects()?.len(),
        labels: storage.list_labels(None)?.len(),
        users: storage.list_users()?.len(),
        issues: storage.count_issues()?,
    })
}

/// Builds deterministic workspace metadata (2 teams, 14 states, 3 cycles, 3 projects, 6 labels, 4 users).
pub fn demo_workspace_metadata() -> WorkspaceMetadata {
    WorkspaceMetadata {
        teams: demo_teams(),
        workflow_states: demo_workflow_states(),
        cycles: demo_cycles(),
        projects: projects::demo_projects(),
        project_labels: Some(v03::project_labels()),
        labels: demo_labels(),
        users: demo_users(),
        templates: Some(v03::templates()),
    }
}

fn demo_teams() -> Vec<LinearTeam> {
    vec![
        LinearTeam {
            id: "team-eng".into(),
            key: "ENG".into(),
            name: "Backend & Core".into(),
            description: Some("GraphQL sync, SQLite FTS5, daemon IPC, and MCP tools".into()),
            color: Some("#5E6AD2".into()),
            cycles_enabled: true,
            triage_enabled: true,
            estimation_type: crate::models::EstimationType::Fibonacci,
            estimation_allow_zero: true,
            estimation_extended: false,
            default_issue_state_id: Some("st-eng-backlog".into()),
        },
        LinearTeam {
            id: "team-des".into(),
            key: "DES".into(),
            name: "Design Systems".into(),
            description: Some("TUI Kanban layout, themes, keyboard UX, and icons".into()),
            color: Some("#E5484D".into()),
            cycles_enabled: true,
            triage_enabled: false,
            estimation_type: crate::models::EstimationType::TShirt,
            estimation_allow_zero: false,
            estimation_extended: false,
            default_issue_state_id: Some("st-des-backlog".into()),
        },
    ]
}

fn demo_workflow_states() -> Vec<WorkflowState> {
    let defs = [
        (
            "triage",
            "Triage",
            WorkflowStateType::Triage,
            "#F5A623",
            0.0,
        ),
        (
            "backlog",
            "Backlog",
            WorkflowStateType::Backlog,
            "#95A2B3",
            1.0,
        ),
        ("todo", "Todo", WorkflowStateType::Unstarted, "#E2E2E2", 2.0),
        (
            "in-progress",
            "In Progress",
            WorkflowStateType::Started,
            "#F2C94C",
            3.0,
        ),
        (
            "in-review",
            "In Review",
            WorkflowStateType::Started,
            "#5E6AD2",
            4.0,
        ),
        ("done", "Done", WorkflowStateType::Completed, "#27AE60", 5.0),
    ];
    let mut out = Vec::with_capacity(defs.len() * 2 + 2);
    for (team_id, prefix) in [("team-eng", "st-eng"), ("team-des", "st-des")] {
        for (slug, name, state_type, color, position) in
            defs.into_iter().chain([v03::CANCELED_STATE])
        {
            out.push(WorkflowState {
                id: format!("{prefix}-{slug}"),
                name: name.into(),
                state_type,
                color: color.into(),
                position,
                team_id: team_id.into(),
            });
        }
    }
    out
}

fn demo_cycles() -> Vec<LinearCycle> {
    vec![
        LinearCycle {
            id: "cyc-eng-14".into(),
            number: 14,
            name: Some("Offline Engine".into()),
            starts_at: Some("2026-11-23T00:00:00Z".into()),
            ends_at: Some("2026-12-07T00:00:00Z".into()),
            progress: 0.65,
            scope_history: Vec::from([13.0, 15.0, 16.0, 20.0, 20.0]),
            completed_scope_history: Vec::from([0.0, 3.0, 7.0, 9.0, 13.0]),
            is_active: true,
            team_id: "team-eng".into(),
        },
        LinearCycle {
            id: "cyc-eng-13".into(),
            number: 13,
            name: Some("Auth Hardening".into()),
            starts_at: Some("2026-11-09T00:00:00Z".into()),
            ends_at: Some("2026-11-23T00:00:00Z".into()),
            progress: 1.0,
            scope_history: Vec::from([8.0, 8.0, 8.0]),
            completed_scope_history: Vec::from([0.0, 4.0, 8.0]),
            is_active: false,
            team_id: "team-eng".into(),
        },
        LinearCycle {
            id: "cyc-des-14".into(),
            number: 14,
            name: Some("Kanban Polish".into()),
            starts_at: Some("2026-11-23T00:00:00Z".into()),
            ends_at: Some("2026-12-07T00:00:00Z".into()),
            progress: 0.55,
            scope_history: Vec::from([10.0, 14.0, 20.0]),
            completed_scope_history: Vec::from([0.0, 4.0, 11.0]),
            is_active: true,
            team_id: "team-des".into(),
        },
    ]
}

fn demo_labels() -> Vec<LinearLabel> {
    [
        ("lbl-bug", "bug", "#EB5757", None),
        ("lbl-feature", "feature", "#5E6AD2", None),
        ("lbl-perf", "perf", "#F2C94C", Some("team-eng")),
        ("lbl-security", "security", "#9B51E0", None),
        ("lbl-design", "design", "#2F80ED", Some("team-des")),
        ("lbl-infra", "infra", "#27AE60", Some("team-eng")),
    ]
    .into_iter()
    .map(|(id, name, color, team_id)| LinearLabel {
        id: id.into(),
        name: name.into(),
        color: color.into(),
        team_id: team_id.map(str::to_string),
    })
    .collect()
}

fn demo_users() -> Vec<LinearUser> {
    [
        ("usr-alex", "Alex Kim", "alex@bitefoundry.dev"),
        ("usr-minji", "Minji Park", "minji@bitefoundry.dev"),
        ("usr-jordan", "Jordan Lee", "jordan@bitefoundry.dev"),
        ("usr-sora", "Sora Tanaka", "sora@bitefoundry.dev"),
    ]
    .into_iter()
    .map(|(id, name, email)| LinearUser {
        id: id.into(),
        name: name.into(),
        display_name: name.into(),
        email: Some(email.into()),
        url: Some(format!(
            "https://linear.app/bitefoundry-demo/profiles/{}",
            name.replace(' ', "-").to_lowercase()
        )),
        active: true,
    })
    .collect()
}

struct DemoIssueSpec {
    id: &'static str,
    identifier: &'static str,
    title: &'static str,
    description: &'static str,
    priority: i32,
    estimate: Option<f64>,
    state: (&'static str, &'static str, WorkflowStateType),
    team: &'static str,
    assignee: Option<(&'static str, &'static str)>,
    cycle: Option<(&'static str, &'static str)>,
    project: Option<(&'static str, &'static str)>,
    parent: Option<(&'static str, &'static str)>,
    labels: &'static [(&'static str, &'static str)],
    updated_at: &'static str,
}

const CYC_ENG: Option<(&str, &str)> = Some(("cyc-eng-14", "Cycle 14 - Offline Engine"));
const CYC_DES: Option<(&str, &str)> = Some(("cyc-des-14", "Cycle 14 - Kanban Polish"));
const P_SQL: Option<(&str, &str)> = Some(("proj-sqlite", "Offline SQLite Sync"));
const P_KB: Option<(&str, &str)> = Some(("proj-kanban", "Kanban Board & Drag-Drop"));
const P_MCP: Option<(&str, &str)> = Some(("proj-mcp", "AI Agent MCP Suite"));
const ALEX: Option<(&str, &str)> = Some(("usr-alex", "Alex Kim"));
const MINJI: Option<(&str, &str)> = Some(("usr-minji", "Minji Park"));
const JORDAN: Option<(&str, &str)> = Some(("usr-jordan", "Jordan Lee"));
const SORA: Option<(&str, &str)> = Some(("usr-sora", "Sora Tanaka"));

const ST_TRIAGE: (&str, &str, WorkflowStateType) = ("triage", "Triage", WorkflowStateType::Triage);
const ST_BACKLOG: (&str, &str, WorkflowStateType) =
    ("backlog", "Backlog", WorkflowStateType::Backlog);
const ST_TODO: (&str, &str, WorkflowStateType) = ("todo", "Todo", WorkflowStateType::Unstarted);
const ST_PROG: (&str, &str, WorkflowStateType) =
    ("in-progress", "In Progress", WorkflowStateType::Started);
const ST_REV: (&str, &str, WorkflowStateType) =
    ("in-review", "In Review", WorkflowStateType::Started);
const ST_DONE: (&str, &str, WorkflowStateType) = ("done", "Done", WorkflowStateType::Completed);

const DEMO_ISSUES: &[DemoIssueSpec] = &[
    DemoIssueSpec {
        id: "iss-eng-1", identifier: "ENG-1",
        title: "Enforce raw Authorization header for lin_api_ personal keys",
        description: "## Problem\nLinear rejects `Bearer lin_api_...` with HTTP 401.\n\n## Fix\nSend raw key for `lin_api_` and `Bearer <token>` for OAuth 2.0.",
        priority: 1, estimate: Some(2.0), state: ST_DONE, team: "ENG", assignee: ALEX, cycle: CYC_ENG, project: P_SQL, parent: None,
        labels: &[("lbl-security", "security"), ("lbl-bug", "bug")], updated_at: "2026-11-30T11:50:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-2", identifier: "ENG-2",
        title: "Implement Relay cursor incremental delta sync via updatedAt",
        description: "Track `issues_updated_at` in `sync_cursors` so background sync only pulls changed issues and preserves API quota.",
        priority: 1, estimate: Some(5.0), state: ST_PROG, team: "ENG", assignee: ALEX, cycle: CYC_ENG, project: P_SQL, parent: None,
        labels: &[("lbl-feature", "feature"), ("lbl-perf", "perf")], updated_at: "2026-11-30T11:45:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-3", identifier: "ENG-3",
        title: "Add trigram FTS5 index with Korean CJK LIKE fallback",
        description: "한국어 결제 오류 및 짧은 2글자 토큰 검색도 오프라인 SQLite에서 1ms 내에 반환되도록 LIKE 폴백을 결합합니다.",
        priority: 2, estimate: Some(3.0), state: ST_REV, team: "ENG", assignee: MINJI, cycle: CYC_ENG, project: P_SQL, parent: Some(("iss-eng-2", "ENG-2")),
        labels: &[("lbl-feature", "feature"), ("lbl-perf", "perf")], updated_at: "2026-11-30T11:40:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-4", identifier: "ENG-4",
        title: "Parse X-RateLimit-Requests and Complexity headers on every response",
        description: "Expose live remaining requests and complexity budget in `linear doctor`, status bar, and `get_rate_limit_status` MCP tool.",
        priority: 2, estimate: Some(2.0), state: ST_DONE, team: "ENG", assignee: JORDAN, cycle: CYC_ENG, project: P_SQL, parent: Some(("iss-eng-2", "ENG-2")),
        labels: &[("lbl-infra", "infra")], updated_at: "2026-11-30T11:30:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-5", identifier: "ENG-5",
        title: "Add 429 exponential backoff and circuit breaker per sync lane",
        description: "Use `bitefoundry-runtime::sync::{ErrorBackoffState, EndpointCircuitBreaker}` so transient rate limits never hammer upstream.",
        priority: 2, estimate: Some(3.0), state: ST_PROG, team: "ENG", assignee: JORDAN, cycle: CYC_ENG, project: P_SQL, parent: None,
        labels: &[("lbl-infra", "infra"), ("lbl-perf", "perf")], updated_at: "2026-11-30T11:20:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-6", identifier: "ENG-6",
        title: "Wire single-instance local IPC daemon over Named Pipe / UDS",
        description: "Reuse `bitefoundry-runtime::daemon::DaemonHost` so multiple TUI windows share one sync loop and one SQLite writer.",
        priority: 2, estimate: Some(3.0), state: ST_REV, team: "ENG", assignee: ALEX, cycle: CYC_ENG, project: P_SQL, parent: None,
        labels: &[("lbl-infra", "infra")], updated_at: "2026-11-30T11:10:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-7", identifier: "ENG-7",
        title: "Implement 20 stdio MCP tools with confirm:true guard for archive_issue",
        description: "12 read-only tools + 8 write tools over `bitefoundry-mcp` with 8 MiB frame cap and `--read-only` CLI flag.",
        priority: 2, estimate: Some(5.0), state: ST_TODO, team: "ENG", assignee: JORDAN, cycle: CYC_ENG, project: P_MCP, parent: None,
        labels: &[("lbl-feature", "feature"), ("lbl-security", "security")], updated_at: "2026-11-30T11:00:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-8", identifier: "ENG-8",
        title: "Expose local HTTP REST API on :8794 with DNS-rebinding & CSRF protection",
        description: "Bind strictly to `127.0.0.1:8794` via `bitefoundry-serve::harden_router` with constant-time 64-hex Bearer token.",
        priority: 2, estimate: Some(3.0), state: ST_TODO, team: "ENG", assignee: ALEX, cycle: CYC_ENG, project: P_MCP, parent: Some(("iss-eng-7", "ENG-7")),
        labels: &[("lbl-security", "security"), ("lbl-feature", "feature")], updated_at: "2026-11-30T10:50:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-9", identifier: "ENG-9",
        title: "Support corporate proxy extra CA certificates via LINEAR_EXTRA_CA_PEM",
        description: "Honor `LINEAR_EXTRA_CA_PEM`, `SSL_CERT_FILE`, and `NODE_EXTRA_CA_CERTS` using `bitefoundry-runtime::tls`.",
        priority: 3, estimate: Some(2.0), state: ST_DONE, team: "ENG", assignee: SORA, cycle: CYC_ENG, project: P_SQL, parent: None,
        labels: &[("lbl-security", "security"), ("lbl-infra", "infra")], updated_at: "2026-11-30T10:40:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-10", identifier: "ENG-10",
        title: "Investigate occasional timeout when paginating >500 archived issues",
        description: "Triage report: initial sync on large workspaces hits 30s timeout if `first: 250` includes deeply nested comments.",
        priority: 1, estimate: None, state: ST_TRIAGE, team: "ENG", assignee: None, cycle: None, project: P_SQL, parent: None,
        labels: &[("lbl-bug", "bug"), ("lbl-perf", "perf")], updated_at: "2026-11-30T10:30:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-11", identifier: "ENG-11",
        title: "Add OAuth 2.0 PKCE loopback login flow with non-TTY fail-fast guard",
        description: "Use `bitefoundry-auth::PkceChallenge` + loopback callback; never spawn a browser when stdin/stdout is non-TTY.",
        priority: 3, estimate: Some(3.0), state: ST_DONE, team: "ENG", assignee: ALEX, cycle: CYC_ENG, project: P_MCP, parent: None,
        labels: &[("lbl-security", "security")], updated_at: "2026-11-30T10:20:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-12", identifier: "ENG-12",
        title: "Case-insensitive issue identifier resolution (eng-12 -> ENG-12)",
        description: "Ensure CLI, SQLite cache, HTTP routes, and MCP tools resolve both UUID and lowercase identifiers identically.",
        priority: 3, estimate: Some(1.0), state: ST_DONE, team: "ENG", assignee: MINJI, cycle: CYC_ENG, project: P_SQL, parent: None,
        labels: &[("lbl-feature", "feature")], updated_at: "2026-11-30T10:10:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-13", identifier: "ENG-13",
        title: "Benchmark 10k-issue SQLite WAL read latency under concurrent readers",
        description: "Verify 4-reader WAL pool stays under 2ms p99 while background delta sync commits batches.",
        priority: 4, estimate: Some(2.0), state: ST_BACKLOG, team: "ENG", assignee: SORA, cycle: None, project: P_SQL, parent: None,
        labels: &[("lbl-perf", "perf")], updated_at: "2026-11-30T10:00:00Z",
    },
    DemoIssueSpec {
        id: "iss-eng-14", identifier: "ENG-14",
        title: "Add GitHub Releases SHA-256 self-updater command (`linear update`)",
        description: "Integrate `bitefoundry-runtime::updater` with atomic binary replacement on Windows/macOS/Linux.",
        priority: 4, estimate: Some(2.0), state: ST_BACKLOG, team: "ENG", assignee: None, cycle: None, project: P_MCP, parent: None,
        labels: &[("lbl-infra", "infra")], updated_at: "2026-11-30T09:50:00Z",
    },
    DemoIssueSpec {
        id: "iss-des-1", identifier: "DES-1",
        title: "Design 3-pane Linear TUI layout (Rail, List/Kanban, Inspector)",
        description: "Support instant `1` (List) / `2` (Kanban Board) view toggle with `z` pane zoom and responsive breakpoints.",
        priority: 2, estimate: Some(3.0), state: ST_PROG, team: "DES", assignee: MINJI, cycle: CYC_DES, project: P_KB, parent: None,
        labels: &[("lbl-design", "design"), ("lbl-feature", "feature")], updated_at: "2026-11-30T09:40:00Z",
    },
    DemoIssueSpec {
        id: "iss-des-2", identifier: "DES-2",
        title: "Optimistic drag-and-drop Kanban cards across workflow columns",
        description: "Dragging a card to another state column updates local UI in 0ms and rolls back cleanly on API failure.",
        priority: 1, estimate: Some(5.0), state: ST_TODO, team: "DES", assignee: MINJI, cycle: CYC_DES, project: P_KB, parent: Some(("iss-des-1", "DES-1")),
        labels: &[("lbl-design", "design"), ("lbl-feature", "feature")], updated_at: "2026-11-30T09:30:00Z",
    },
    DemoIssueSpec {
        id: "iss-des-3", identifier: "DES-3",
        title: "Create `linear-dark` and `linear-light` semantic theme presets",
        description: "Align priority badges, state icons, and accent indigo `#5E6AD2` with `bitefoundry-theme`.",
        priority: 3, estimate: Some(2.0), state: ST_REV, team: "DES", assignee: SORA, cycle: CYC_DES, project: P_KB, parent: None,
        labels: &[("lbl-design", "design")], updated_at: "2026-11-30T09:20:00Z",
    },
    DemoIssueSpec {
        id: "iss-des-4", identifier: "DES-4",
        title: "Wire Ctrl+K command palette with fuzzy Linear actions",
        description: "Quickly jump to teams, cycles, projects, change issue state/priority, or toggle themes without leaving the keyboard.",
        priority: 2, estimate: Some(3.0), state: ST_TODO, team: "DES", assignee: SORA, cycle: CYC_DES, project: P_KB, parent: None,
        labels: &[("lbl-design", "design"), ("lbl-feature", "feature")], updated_at: "2026-11-30T09:10:00Z",
    },
    DemoIssueSpec {
        id: "iss-des-5", identifier: "DES-5",
        title: "Zero-CPU idle loop verification when TUI has no active sync",
        description: "Ensure spinners and timers completely suspend when idle or unauthenticated.",
        priority: 2, estimate: Some(2.0), state: ST_TRIAGE, team: "DES", assignee: None, cycle: None, project: P_KB, parent: None,
        labels: &[("lbl-perf", "perf")], updated_at: "2026-11-30T09:05:00Z",
    },
    DemoIssueSpec {
        id: "iss-des-6", identifier: "DES-6",
        title: "Capture 12 deterministic insta TUI snapshots (List, Kanban, Modals)",
        description: "Lock down visual regression across 80x24 and 140x40 viewports with pure LF snapshots.",
        priority: 3, estimate: Some(2.0), state: ST_BACKLOG, team: "DES", assignee: SORA, cycle: None, project: P_KB, parent: None,
        labels: &[("lbl-design", "design")], updated_at: "2026-11-30T09:00:00Z",
    },
];

/// Builds 20 deterministic Linear issues (14 in `ENG`, 6 in `DES`) with sub-issues and Markdown.
pub fn demo_issues() -> Vec<LinearIssue> {
    DEMO_ISSUES
        .iter()
        .map(build_issue)
        .enumerate()
        .map(|(index, mut issue)| {
            v03::seed_membership(index, &mut issue);
            issue
        })
        .collect()
}

fn build_issue(s: &DemoIssueSpec) -> LinearIssue {
    let (team_id, state_prefix) = if s.team == "ENG" {
        ("team-eng", "st-eng")
    } else {
        ("team-des", "st-des")
    };
    let (state_slug, state_name, state_type) = s.state;
    LinearIssue {
        id: s.id.into(),
        identifier: s.identifier.into(),
        title: s.title.into(),
        description: Some(s.description.into()),
        priority: s.priority,
        estimate: s.estimate,
        state_id: format!("{state_prefix}-{state_slug}"),
        state_name: state_name.into(),
        state_type,
        team_id: team_id.into(),
        team_key: s.team.into(),
        assignee_id: s.assignee.map(|(id, _)| id.into()),
        assignee_name: s.assignee.map(|(_, n)| n.into()),
        cycle_id: s.cycle.map(|(id, _)| id.into()),
        cycle_name: s.cycle.map(|(_, n)| n.into()),
        project_id: s.project.map(|(id, _)| id.into()),
        project_name: s.project.map(|(_, n)| n.into()),
        parent_id: s.parent.map(|(id, _)| id.into()),
        parent_identifier: s.parent.map(|(_, idf)| idf.into()),
        label_ids: s.labels.iter().map(|(id, _)| (*id).into()).collect(),
        label_names: s.labels.iter().map(|(_, n)| (*n).into()).collect(),
        url: Some(format!(
            "https://linear.app/bitefoundry-demo/issue/{}",
            s.identifier
        )),
        archived: false,
        created_at: "2026-11-24T09:00:00Z".into(),
        updated_at: s.updated_at.into(),
        due_date: None,
        branch_name: Some(format!("demo/{}", s.identifier.to_ascii_lowercase())),
        sort_order: 0.0,
        sub_issue_sort_order: None,
        sla_started_at: None,
        sla_medium_risk_at: None,
        sla_high_risk_at: None,
        sla_breaches_at: None,
        sla_type: None,
        completed_at: None,
        canceled_at: None,
        creator_id: Some("usr-alex".into()),
        creator_name: Some("Alex Kim".into()),
        project_milestone_id: None,
        project_milestone_name: None,
        snoozed_until_at: None,
        subscriber_ids: Vec::new(),
        subscriber_names: Vec::new(),
    }
}

fn demo_comments() -> Vec<(&'static str, Vec<LinearComment>)> {
    vec![
        (
            "iss-eng-1",
            vec![LinearComment {
                id: "cmt-1".into(),
                issue_id: "iss-eng-1".into(),
                body: "Confirmed against live Linear API: raw `lin_api_...` returns 200 while `Bearer lin_api_...` fails with 401.".into(),
                user_id: Some("usr-alex".into()),
                user_name: Some("Alex Kim".into()),
                created_at: "2026-11-28T14:15:00Z".into(),
                updated_at: "2026-11-28T14:15:00Z".into(),
                parent_id: None,
                edited_at: None,
                resolved_at: None,
                resolving_user_name: None,
            }],
        ),
        (
            "iss-eng-2",
            vec![
                LinearComment {
                    id: "cmt-2".into(),
                    issue_id: "iss-eng-2".into(),
                    body: "Relay `endCursor` pagination now caps at 100 issues per page and commits transactionally.".into(),
                    user_id: Some("usr-jordan".into()),
                    user_name: Some("Jordan Lee".into()),
                    created_at: "2026-11-29T10:00:00Z".into(),
                    updated_at: "2026-11-29T10:00:00Z".into(),
                    parent_id: None,
                    edited_at: None,
                resolved_at: None,
                resolving_user_name: None,
                },
                LinearComment {
                    id: "cmt-3".into(),
                    issue_id: "iss-eng-2".into(),
                    body: "Verified watermark advances strictly monotonically on `updatedAt`.".into(),
                    user_id: Some("usr-alex".into()),
                    user_name: Some("Alex Kim".into()),
                    created_at: "2026-11-30T08:30:00Z".into(),
                    updated_at: "2026-11-30T08:30:00Z".into(),
                    parent_id: None,
                    edited_at: None,
                resolved_at: None,
                resolving_user_name: None,
                },
            ],
        ),
        (
            "iss-eng-3",
            vec![LinearComment {
                id: "cmt-4".into(),
                issue_id: "iss-eng-3".into(),
                body: "한국어 복합어 테스트 케이스 (`결제 오류`, `오프라인 동기화`) 통과 확인 완료!".into(),
                user_id: Some("usr-minji".into()),
                user_name: Some("Minji Park".into()),
                created_at: "2026-11-30T09:15:00Z".into(),
                updated_at: "2026-11-30T09:15:00Z".into(),
                parent_id: None,
                edited_at: None,
                resolved_at: None,
                resolving_user_name: None,
            }],
        ),
    ]
}
