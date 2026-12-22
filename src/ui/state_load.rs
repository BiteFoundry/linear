//! [`TuiState`] construction and loading: the empty unauthenticated state, the demo
//! workspace, and snapshots read from the local cache or a finished sync.

use std::collections::HashMap;

use bitefoundry_tui_chrome::{FrameLruCache, IconSet, TaskBoard, ToastQueue};
use bitefoundry_tui_mouse::{
    ClickTracker, DragDropState, DragSelectionState, HoverState, LinkHitMap, PaneDividerDrag,
    ScrollbarDrag,
};

use crate::{
    demo,
    models::{LinearIssue, RateLimitSnapshot, ViewerContext, WorkspaceMetadata},
    service::LinearService,
    sync::now_rfc3339,
    ui::{
        hitmap::LinearHitMap,
        state::{FocusPane, NavItem, OverlayState, TuiState, ViewMode},
        state_detail::CachedDetails,
        theme::LinearPalette,
    },
};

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
        let icons = IconSet::resolve(no_nerd_fonts);
        Self {
            viewer: None,
            frame_utc: chrono::Utc::now(),
            frame_selected: None,
            sla_wake: None,
            view_pref_storage: None,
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
            templates: Vec::new(),
            activity: Default::default(),
            issues: Vec::new(),
            comments_by_issue: HashMap::new(),
            extras_by_issue: HashMap::new(),
            saved_views: Default::default(),
            favorites: Vec::new(),
            my_issues_tab: 0,
            project_extras: HashMap::new(),
            project_labels: Vec::new(),
            documents: Vec::new(),
            initiatives: Vec::new(),
            cycle_view: None,
            catalog_rows: HashMap::new(),
            marked: Default::default(),
            marked_nav: 0,
            view: Default::default(),
            notifications: Vec::new(),
            last_archived_notification: None,
            rate_limit: RateLimitSnapshot::default(),
            nav_items: vec![
                NavItem::Inbox,
                NavItem::MyIssues,
                NavItem::Triage,
                NavItem::ActiveCycle,
                NavItem::AllIssues,
            ],
            selected_nav: 1, // My Issues
            nav_scroll: 0,
            nav_follow_selection: true,
            view_mode: ViewMode::List,
            focus: FocusPane::Main,
            zoomed_pane: None,
            selected_issue_idx: 0,
            selected_notification: 0,
            list_scroll: 0,
            list_follow_selection: true,
            board_col: 0,
            board_row: 0,
            board_col_scrolls: vec![0; 6],
            board_horiz_offset: 0,
            detail_scroll: 0,
            detail_max_scroll: 0,
            search_query: String::new(),
            search_active: false,
            server_search: None,
            revealed_issue: None,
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
            label_tasks: HashMap::new(),
            create_draft: None,
            recovered_create_drafts: Default::default(),
            recovered_comment_drafts: Default::default(),
            comment_draft: None,
            should_quit: false,
            quitting: false,
            pending_writes: 0,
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
        let storage = demo::load_demo_storage().ok();
        let load = |storage| CachedDetails::load(storage, &issues);
        let details = storage.as_ref().map(load).unwrap_or_default();
        self.view_pref_storage = storage;
        self.apply_workspace_snapshot(
            meta,
            issues,
            details,
            RateLimitSnapshot {
                requests_limit: Some(2500),
                requests_remaining: Some(2500),
                requests_reset_ms: None,
                complexity_limit: Some(250_000),
                complexity_remaining: Some(250_000),
            },
        );
        self.set_notifications(demo::demo_notifications());
        // All Issues, so all 20 issues are visible by default
        self.jump_to_nav(|n| matches!(n, NavItem::AllIssues));
    }

    /// Loads cached data from a [`LinearService`] (either demo or live SQLite cache).
    pub fn load_from_storage(&mut self, svc: &LinearService, viewer: Option<ViewerContext>) {
        let storage = svc.storage();
        self.demo_mode = svc.is_demo();
        self.authenticated = viewer.is_some() || svc.is_demo();
        self.viewer = viewer;
        self.view_pref_storage = Some(storage.clone());
        let meta = WorkspaceMetadata {
            teams: storage.list_teams().unwrap_or_default(),
            workflow_states: storage.list_workflow_states(None).unwrap_or_default(),
            cycles: storage.list_cycles(None).unwrap_or_default(),
            projects: storage.list_projects().unwrap_or_default(),
            project_labels: storage.list_project_labels().ok(),
            labels: storage.list_labels(None).unwrap_or_default(),
            users: storage.list_users().unwrap_or_default(),
            templates: storage.list_templates().ok(),
        };
        let issues = storage
            .list_issues_filtered(&crate::models::IssueFilter {
                limit: 500,
                ..Default::default()
            })
            .unwrap_or_default();
        let details = CachedDetails::load(storage, &issues);
        self.apply_workspace_snapshot(meta, issues, details, svc.rate_limit_status());
        self.restore_view_pref();
        self.clamp_selections();
        self.set_notifications(
            storage
                .list_notifications(&now_rfc3339(), false)
                .unwrap_or_default(),
        );
    }

    /// Replaces workspace metadata, issues, and their cached details, and rebuilds the
    /// Left Rail items.
    pub fn apply_workspace_snapshot(
        &mut self,
        meta: WorkspaceMetadata,
        issues: Vec<LinearIssue>,
        details: CachedDetails,
        rate_limit: RateLimitSnapshot,
    ) {
        self.teams = meta.teams;
        self.workflow_states = meta.workflow_states;
        self.cycles = meta.cycles;
        self.projects = meta.projects;
        self.labels = meta.labels;
        self.users = meta.users;
        if let Some(templates) = meta.templates {
            self.templates = templates;
            self.templates.sort_by(|a, b| {
                a.sort_order
                    .total_cmp(&b.sort_order)
                    .then_with(|| a.name.cmp(&b.name))
            });
        }
        self.issues = issues;
        self.comments_by_issue = details.comments;
        self.extras_by_issue = details.extras;
        self.saved_views = details.views;
        self.favorites = details.favorites;
        self.project_extras = details.projects;
        self.project_labels = meta.project_labels.unwrap_or_default();
        self.documents = details.documents;
        self.initiatives = details.initiatives;
        self.rate_limit = rate_limit;
        self.rebuild_nav_items();
        self.detail_cache.clear();
        self.clamp_selections();
    }
}
