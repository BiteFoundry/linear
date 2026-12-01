//! Workspace bootstrap, filtering, Kanban projection, optimistic mutation + rollback,
//! and modal builder helpers for [`TuiState`].

use std::collections::HashMap;

use bitefoundry_tui_chrome::{FrameLruCache, IconSet, TaskBoard, ToastQueue};
use bitefoundry_tui_mouse::{
    ClickTracker, DragDropState, DragSelectionState, HoverState, LinkHitMap, PaneDividerDrag,
    ScrollbarDrag,
};

use crate::{
    demo,
    models::{
        IssueDetail, LinearComment, LinearIssue, RateLimitSnapshot, ViewerContext, WorkflowState,
        WorkflowStateType, WorkspaceMetadata,
    },
    service::{LinearService, UpdateIssueRequest},
    ui::{
        hitmap::LinearHitMap,
        state::{BoardColumnData, FocusPane, NavItem, OverlayState, TuiState, UiEffect, ViewMode},
        theme::LinearPalette,
    },
};

/// Canonical 5-column Kanban board definition (plus Triage when viewing Triage).
pub const BOARD_COLUMNS: &[(&str, WorkflowStateType)] = &[
    ("Backlog", WorkflowStateType::Backlog),
    ("Todo", WorkflowStateType::Unstarted),
    ("In Progress", WorkflowStateType::Started),
    ("In Review", WorkflowStateType::Started),
    ("Done", WorkflowStateType::Completed),
];

impl TuiState {
    /// Creates an empty unauthenticated TUI state (zero spinners, 0.0% idle CPU).
    #[must_use]
    pub fn new_unauthenticated(
        theme_id: &str,
        no_color: bool,
        no_nerd_fonts: bool,
        deterministic_truecolor: bool,
    ) -> Self {
        let catalog = LinearPalette::builtin_catalog();
        let palette = LinearPalette::resolve(theme_id, &catalog, no_color, deterministic_truecolor);
        let icons = IconSet::resolve_with_env(no_nerd_fonts, None, None);
        Self {
            viewer: None,
            authenticated: false,
            demo_mode: false,
            onboarding_api_key: String::new(),
            onboarding_error: None,
            onboarding_submitting: false,
            onboarding_browser_pending: false,
            onboarding_browser_abort: None,
            teams: Vec::new(),
            workflow_states: Vec::new(),
            cycles: Vec::new(),
            projects: Vec::new(),
            labels: Vec::new(),
            users: Vec::new(),
            issues: Vec::new(),
            comments_by_issue: HashMap::new(),
            rate_limit: RateLimitSnapshot::default(),
            nav_items: vec![
                NavItem::MyIssues,
                NavItem::Triage,
                NavItem::ActiveCycle,
                NavItem::AllIssues,
            ],
            selected_nav: 0,
            nav_scroll: 0,
            view_mode: ViewMode::List,
            focus: FocusPane::Main,
            zoomed_pane: None,
            selected_issue_idx: 0,
            list_scroll: 0,
            board_col: 0,
            board_row: 0,
            board_col_scrolls: vec![0; 6],
            board_horiz_offset: 0,
            detail_scroll: 0,
            detail_max_scroll: 0,
            search_query: String::new(),
            search_active: false,
            palette,
            theme_catalog: catalog,
            icons,
            no_color,
            detail_cache: FrameLruCache::new(48),
            toasts: ToastQueue::new(),
            tasks: TaskBoard::new(),
            syncing: false,
            leader: None,
            overlay: OverlayState::None,
            pending_effects: Vec::new(),
            should_quit: false,
            hitmap: LinearHitMap::new(),
            link_hits: LinkHitMap::new(),
            hover: HoverState::new(),
            clicks: ClickTracker::new(),
            divider_drag: PaneDividerDrag::new(),
            scrollbar_drag: ScrollbarDrag::new(),
            scrollbar_geoms: HashMap::new(),
            drag_selection: DragSelectionState::default(),
            item_drag: DragDropState::new(),
            nav_width_override: None,
            detail_width_override: None,
            last_nav_width: 24,
            last_detail_width: 48,
            pane_rects: Vec::new(),
            detail_rect: None,
            term_width: 120,
            term_height: 36,
            mouse_capture_enabled: true,
        }
    }

    /// Creates a deterministic `--demo` TUI state populated with the 20-issue workspace.
    #[must_use]
    pub fn new_demo(theme_id: &str, no_color: bool, no_nerd_fonts: bool) -> Self {
        let mut st = Self::new_unauthenticated(theme_id, no_color, no_nerd_fonts, true);
        st.load_demo_workspace();
        st
    }

    /// Loads the deterministic 20-issue demo workspace into memory.
    pub fn load_demo_workspace(&mut self) {
        self.demo_mode = true;
        self.authenticated = true;
        self.viewer = Some(demo::demo_viewer_context());
        let meta = demo::demo_workspace_metadata();
        let issues = demo::demo_issues();
        let mut comments_map: HashMap<String, Vec<LinearComment>> = HashMap::new();
        if let Ok(storage) = demo::load_demo_storage() {
            for iss in &issues {
                if let Ok(Some(det)) = storage.get_issue_detail(&iss.id) {
                    if !det.comments.is_empty() {
                        comments_map.insert(iss.id.clone(), det.comments);
                    }
                }
            }
        }
        self.apply_workspace_snapshot(
            meta,
            issues,
            comments_map,
            RateLimitSnapshot {
                requests_limit: Some(2500),
                requests_remaining: Some(2500),
                requests_reset_ms: None,
                complexity_limit: Some(250_000),
                complexity_remaining: Some(250_000),
            },
        );
        self.selected_nav = 3; // All Issues so all 20 issues are visible by default
        self.selected_issue_idx = 0;
        self.detail_scroll = 0;
    }

    /// Loads cached data from a [`LinearService`] (either demo or live SQLite cache).
    pub fn load_from_storage(&mut self, svc: &LinearService, viewer: Option<ViewerContext>) {
        let storage = svc.storage();
        self.demo_mode = svc.is_demo();
        self.authenticated = viewer.is_some() || svc.is_demo();
        self.viewer = viewer;
        let meta = WorkspaceMetadata {
            teams: storage.list_teams().unwrap_or_default(),
            workflow_states: storage.list_workflow_states(None).unwrap_or_default(),
            cycles: storage.list_cycles(None).unwrap_or_default(),
            projects: storage.list_projects().unwrap_or_default(),
            labels: storage.list_labels(None).unwrap_or_default(),
            users: storage.list_users().unwrap_or_default(),
        };
        let issues = storage
            .list_issues_filtered(&crate::models::IssueFilter {
                limit: 500,
                ..Default::default()
            })
            .unwrap_or_default();
        let mut comments = HashMap::new();
        for iss in &issues {
            if let Ok(Some(det)) = storage.get_issue_detail(&iss.id) {
                if !det.comments.is_empty() {
                    comments.insert(iss.id.clone(), det.comments);
                }
            }
        }
        self.apply_workspace_snapshot(meta, issues, comments, svc.rate_limit_status());
    }

    /// Replaces workspace metadata, issues, comments, and rebuilds the Left Rail items.
    pub fn apply_workspace_snapshot(
        &mut self,
        meta: WorkspaceMetadata,
        issues: Vec<LinearIssue>,
        comments: HashMap<String, Vec<LinearComment>>,
        rate_limit: RateLimitSnapshot,
    ) {
        self.teams = meta.teams;
        self.workflow_states = meta.workflow_states;
        self.cycles = meta.cycles;
        self.projects = meta.projects;
        self.labels = meta.labels;
        self.users = meta.users;
        self.issues = issues;
        self.comments_by_issue = comments;
        self.rate_limit = rate_limit;
        self.rebuild_nav_items();
        self.detail_cache.clear();
        self.clamp_selections();
    }

    pub fn rebuild_nav_items(&mut self) {
        let mut items = vec![
            NavItem::MyIssues,
            NavItem::Triage,
            NavItem::ActiveCycle,
            NavItem::AllIssues,
        ];
        for team in &self.teams {
            items.push(NavItem::Team {
                id: team.id.clone(),
                key: team.key.clone(),
                name: team.name.clone(),
            });
        }
        for proj in &self.projects {
            items.push(NavItem::Project {
                id: proj.id.clone(),
                name: proj.name.clone(),
            });
        }
        self.nav_items = items;
        if self.selected_nav >= self.nav_items.len() {
            self.selected_nav = self.nav_items.len().saturating_sub(1);
        }
    }

    /// Counts non-archived issues belonging to a specific Left Rail item.
    #[must_use]
    pub fn count_for_nav(&self, nav: &NavItem) -> usize {
        self.issues
            .iter()
            .filter(|i| !i.archived && self.matches_nav(i, nav))
            .count()
    }

    #[must_use]
    pub fn active_nav(&self) -> &NavItem {
        self.nav_items
            .get(self.selected_nav)
            .unwrap_or(&NavItem::AllIssues)
    }

    fn matches_nav(&self, issue: &LinearIssue, nav: &NavItem) -> bool {
        match nav {
            NavItem::MyIssues => self
                .viewer
                .as_ref()
                .is_some_and(|v| issue.assignee_id.as_deref() == Some(v.viewer.id.as_str())),
            NavItem::Triage => issue.state_type == WorkflowStateType::Triage,
            NavItem::ActiveCycle => {
                let Some(cid) = issue.cycle_id.as_deref() else {
                    return false;
                };
                self.cycles.iter().any(|c| c.is_active && c.id == cid)
            }
            NavItem::AllIssues => true,
            NavItem::Team { id, .. } => issue.team_id == *id,
            NavItem::Project { id, .. } => issue.project_id.as_deref() == Some(id.as_str()),
        }
    }

    /// Returns filtered visible issues for the active Left Rail filter + live `/` search bar.
    #[must_use]
    pub fn visible_issues(&self) -> Vec<LinearIssue> {
        let nav = self.active_nav();
        let q = self.search_query.trim().to_lowercase();
        self.issues
            .iter()
            .filter(|i| !i.archived && self.matches_nav(i, nav))
            .filter(|i| {
                if q.is_empty() {
                    return true;
                }
                i.identifier.to_lowercase().contains(&q)
                    || i.title.to_lowercase().contains(&q)
                    || i.description
                        .as_deref()
                        .is_some_and(|d| d.to_lowercase().contains(&q))
                    || i.label_names.iter().any(|l| l.to_lowercase().contains(&q))
                    || i.assignee_name
                        .as_deref()
                        .is_some_and(|a| a.to_lowercase().contains(&q))
                    || i.state_name.to_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }

    /// Groups [`Self::visible_issues`] into workflow state Kanban columns.
    #[must_use]
    pub fn board_columns(&self) -> Vec<BoardColumnData> {
        let visible = self.visible_issues();
        let show_triage = matches!(self.active_nav(), NavItem::Triage);
        let mut defs: Vec<(&str, WorkflowStateType)> = Vec::new();
        if show_triage {
            defs.push(("Triage", WorkflowStateType::Triage));
        }
        defs.extend_from_slice(BOARD_COLUMNS);

        let mut cols: Vec<BoardColumnData> = defs
            .into_iter()
            .map(|(title, state_type)| BoardColumnData {
                title: title.to_string(),
                state_type,
                issues: Vec::new(),
            })
            .collect();

        for issue in visible {
            let target_idx = cols
                .iter()
                .position(|c| c.title.eq_ignore_ascii_case(&issue.state_name))
                .or_else(|| cols.iter().position(|c| c.state_type == issue.state_type))
                .unwrap_or(0);
            if let Some(col) = cols.get_mut(target_idx) {
                col.issues.push(issue);
            }
        }
        cols
    }

    /// Returns the currently selected issue in either List or Kanban Board view.
    #[must_use]
    pub fn selected_issue(&self) -> Option<LinearIssue> {
        match self.view_mode {
            ViewMode::List => {
                let list = self.visible_issues();
                list.get(self.selected_issue_idx.min(list.len().saturating_sub(1)))
                    .cloned()
            }
            ViewMode::Board => {
                let cols = self.board_columns();
                let col = cols.get(self.board_col)?;
                col.issues
                    .get(self.board_row.min(col.issues.len().saturating_sub(1)))
                    .cloned()
                    .or_else(|| cols.into_iter().flat_map(|c| c.issues).next())
            }
        }
    }

    /// Builds full [`IssueDetail`] (issue + comments + sub-issues) for the selected issue.
    #[must_use]
    pub fn selected_issue_detail(&self) -> Option<IssueDetail> {
        let issue = self.selected_issue()?;
        let comments = self
            .comments_by_issue
            .get(&issue.id)
            .cloned()
            .unwrap_or_default();
        let sub_issues = self
            .issues
            .iter()
            .filter(|i| !i.archived && i.parent_id.as_deref() == Some(issue.id.as_str()))
            .cloned()
            .collect();
        Some(IssueDetail {
            issue,
            comments,
            sub_issues,
            relations: Vec::new(),
            attachments: Vec::new(),
            reactions: Vec::new(),
        })
    }

    /// Clamps list and board selection indices within bounds.
    pub fn clamp_selections(&mut self) {
        let list_len = self.visible_issues().len();
        if list_len == 0 {
            self.selected_issue_idx = 0;
            self.list_scroll = 0;
        } else if self.selected_issue_idx >= list_len {
            self.selected_issue_idx = list_len - 1;
        }

        let cols = self.board_columns();
        if self.board_col >= cols.len() {
            self.board_col = cols.len().saturating_sub(1);
        }
        if let Some(col) = cols.get(self.board_col) {
            if col.issues.is_empty() {
                self.board_row = 0;
            } else if self.board_row >= col.issues.len() {
                self.board_row = col.issues.len() - 1;
            }
        }
    }

    /// Resolves a team-scoped [`WorkflowState`] matching `state_name` or `state_type`.
    #[must_use]
    pub fn resolve_team_state(
        &self,
        team_id: &str,
        state_name: &str,
        state_type: WorkflowStateType,
    ) -> Option<WorkflowState> {
        self.workflow_states
            .iter()
            .find(|s| s.team_id == team_id && s.name.eq_ignore_ascii_case(state_name))
            .or_else(|| {
                self.workflow_states
                    .iter()
                    .find(|s| s.team_id == team_id && s.state_type == state_type)
            })
            .cloned()
    }

    /// Resolves the active [`crate::models::LinearCycle`] for a team (or workspace fallback).
    #[must_use]
    pub fn active_cycle_for_team(&self, team_id: &str) -> Option<crate::models::LinearCycle> {
        self.cycles
            .iter()
            .find(|c| c.is_active && c.team_id == team_id)
            .or_else(|| self.cycles.iter().find(|c| c.is_active))
            .cloned()
    }

    /// Applies a 0ms optimistic update to an issue in memory and queues the persistence effect.
    pub fn optimistic_update_issue(
        &mut self,
        issue_id: &str,
        patch: UpdateIssueRequest,
        summary: impl Into<String>,
    ) -> bool {
        let Some(pos) = self.issues.iter().position(|i| i.id == issue_id) else {
            return false;
        };
        let prev = self.issues[pos].clone();
        let mut next = prev.clone();
        if let Some(ref st_spec) = patch.state {
            if let Some(st) = self
                .workflow_states
                .iter()
                .find(|s| {
                    s.id == *st_spec
                        || (s.team_id == next.team_id && s.name.eq_ignore_ascii_case(st_spec))
                })
                .or_else(|| {
                    self.workflow_states.iter().find(|s| {
                        s.team_id == next.team_id
                            && s.state_type.as_str().eq_ignore_ascii_case(st_spec)
                    })
                })
            {
                next.state_id = st.id.clone();
                next.state_name = st.name.clone();
                next.state_type = st.state_type;
            }
        }
        if let Some(p) = patch.priority {
            next.priority = p;
        }
        if let Some(ref title) = patch.title {
            next.title = title.clone();
        }
        if let Some(ref desc) = patch.description {
            next.description = Some(desc.clone());
        }
        if let Some(ref assignee_spec) = patch.assignee {
            if let Some(u) = self.users.iter().find(|u| u.id == *assignee_spec) {
                next.assignee_id = Some(u.id.clone());
                next.assignee_name = Some(u.display_name.clone());
            }
        }
        if let Some(ref cycle_spec) = patch.cycle {
            if let Some(c) = self.cycles.iter().find(|c| c.id == *cycle_spec) {
                next.cycle_id = Some(c.id.clone());
                next.cycle_name = Some(c.display_label());
            }
        }
        if let Some(ref proj_spec) = patch.project {
            if let Some(p) = self.projects.iter().find(|p| p.id == *proj_spec) {
                next.project_id = Some(p.id.clone());
                next.project_name = Some(p.name.clone());
            }
        }
        if let Some(ref lbl_ids) = patch.labels {
            next.label_ids = lbl_ids.clone();
            next.label_names = lbl_ids
                .iter()
                .filter_map(|id| {
                    self.labels
                        .iter()
                        .find(|l| l.id == *id)
                        .map(|l| l.name.clone())
                })
                .collect();
        }
        let identifier = next.identifier.clone();
        let summary_str = summary.into();
        self.issues[pos] = next;
        self.detail_cache.clear();
        self.clamp_selections();
        self.toast_info(summary_str.clone());
        self.push_effect(UiEffect::UpdateIssue {
            issue_id: issue_id.to_string(),
            identifier,
            prev_snapshot: Box::new(prev),
            patch,
            summary: summary_str,
        });
        true
    }

    /// Reverts an optimistic update or archive when the remote GraphQL call fails.
    pub fn rollback_issue(&mut self, prev: LinearIssue, reason: &str) {
        let identifier = prev.identifier.clone();
        if let Some(slot) = self.issues.iter_mut().find(|i| i.id == prev.id) {
            *slot = prev;
        } else {
            self.issues.push(prev);
        }
        self.detail_cache.clear();
        self.clamp_selections();
        self.toast_error(format!("Rolled back {identifier}: {reason}"));
    }

    /// Applies an authoritative issue record returned by GraphQL / SQLite.
    pub fn upsert_issue_in_memory(&mut self, updated: LinearIssue) {
        if let Some(slot) = self.issues.iter_mut().find(|i| i.id == updated.id) {
            *slot = updated;
        } else {
            self.issues.insert(0, updated);
        }
        self.detail_cache.clear();
        self.clamp_selections();
    }

    /// Selects a navigation item by variant matcher and resets issue selection cleanly.
    pub fn jump_to_nav(&mut self, matcher: impl Fn(&NavItem) -> bool) {
        if let Some(idx) = self.nav_items.iter().position(matcher) {
            self.selected_nav = idx;
            self.selected_issue_idx = 0;
            self.list_scroll = 0;
            self.board_col = 0;
            self.board_row = 0;
            self.detail_scroll = 0;
            self.clamp_selections();
        }
    }

    /// Validates and submits the unauthenticated onboarding API key input.
    pub fn submit_onboarding_api_key(&mut self) {
        if self.onboarding_submitting {
            return;
        }
        let trimmed = self.onboarding_api_key.trim().to_string();
        if trimmed.is_empty() {
            self.onboarding_error =
                Some("Paste your Linear Personal API Key (lin_api_...) first.".to_string());
            return;
        }
        self.onboarding_submitting = true;
        self.onboarding_error = None;
        self.push_effect(UiEffect::SubmitApiKeyLogin(trimmed));
    }

    /// Starts the one-click browser (OAuth) sign-in from the onboarding screen.
    pub fn start_onboarding_browser_login(&mut self) {
        if self.onboarding_submitting {
            return;
        }
        self.onboarding_submitting = true;
        self.onboarding_browser_pending = true;
        self.onboarding_error = None;
        self.push_effect(UiEffect::StartBrowserLogin);
    }

    /// Stops waiting for browser approval so the user can retry or paste an API key instead.
    pub fn cancel_onboarding_browser_login(&mut self) {
        if let Some(task) = self.onboarding_browser_abort.take() {
            task.abort();
        }
        self.onboarding_submitting = false;
        self.onboarding_browser_pending = false;
    }
}
