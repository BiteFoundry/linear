//! Core Linear TUI state, overlays, drag-and-drop payloads, and deferred side-effect intents.

use std::collections::HashMap;
use std::time::Instant;

use bitefoundry_theme::ThemeCatalog;
use bitefoundry_tui_chrome::{
    FrameLruCache, IconSet, LeaderState, SegmentedLineStream, TaskBoard, ToastQueue,
    WHICH_KEY_TIMEOUT,
};
use bitefoundry_tui_mouse::{
    ClickTracker, DragDropState, DragSelectionState, HoverState, LinkHitMap, PaneDividerDrag,
    ScrollbarDrag, ScrollbarGeom,
};
use ratatui::{layout::Rect, text::Line};

use crate::{
    models::{
        LinearComment, LinearCycle, LinearDocument, LinearInitiative, LinearIssue, LinearLabel,
        LinearNotification, LinearProject, LinearTeam, LinearUser, RateLimitSnapshot,
        ViewerContext, WorkflowState, WorkflowStateType,
    },
    ui::{
        filter_bar::ViewOptions,
        hitmap::{DividerId, LinearHitMap, ScrollbarId},
        state_catalog::{Catalog, ProjectExtras},
        state_search::ServerSearch,
        state_views::SavedViews,
        theme::LinearPalette,
    },
};

pub use super::state_search::RankedSearch;
pub use super::state_types::{
    CommentModal, CommentTarget, ContextAction, CreateField, CreateIssueModal, DetailRequest,
    InboxWrite, IssueExtras, OverlayState, PickerKind, PromptKind, PromptModal, UiEffect,
};

/// Active keyboard focus pane in the 3-pane Linear workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FocusPane {
    Nav,
    #[default]
    Main,
    Detail,
}

impl FocusPane {
    pub const fn next(self) -> Self {
        match self {
            Self::Nav => Self::Main,
            Self::Main => Self::Detail,
            Self::Detail => Self::Nav,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Nav => Self::Detail,
            Self::Main => Self::Nav,
            Self::Detail => Self::Main,
        }
    }
}

/// Center main pane display mode (`1` List <-> `2` Kanban Board).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ViewMode {
    #[default]
    List,
    Board,
}

/// Selectable & droppable entry in the Left Rail (`nav_pane.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavItem {
    /// The viewer's notifications; replaces the issue list in the main pane.
    Inbox,
    MyIssues,
    Triage,
    ActiveCycle,
    AllIssues,
    /// A workspace list that replaces the issue list; see `state_catalog.rs`.
    Catalog(Catalog),
    /// A custom view saved in Linear; see `state_views.rs`.
    SavedView {
        id: String,
        name: String,
    },
    Favorite {
        id: String,
        name: String,
    },
    Team {
        id: String,
        key: String,
        name: String,
    },
    Project {
        id: String,
        name: String,
    },
}

impl NavItem {
    pub fn label(&self) -> String {
        match self {
            Self::Inbox => "Inbox".to_string(),
            Self::MyIssues => "My Issues".to_string(),
            Self::Triage => "Triage".to_string(),
            Self::ActiveCycle => "Active Cycle".to_string(),
            Self::AllIssues => "All Issues".to_string(),
            Self::Catalog(catalog) => catalog.title().to_string(),
            Self::Team { key, name, .. } => format!("{key} · {name}"),
            Self::SavedView { name, .. }
            | Self::Project { name, .. }
            | Self::Favorite { name, .. } => name.clone(),
        }
    }
}

/// Payload carried during a native item drag-and-drop operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinearDragPayload {
    Issue {
        issue_id: String,
        identifier: String,
        title: String,
        team_id: String,
        current_state_id: String,
        current_state_type: WorkflowStateType,
        current_cycle_id: Option<String>,
        current_project_id: Option<String>,
        current_assignee_id: Option<String>,
        source_board_col: Option<usize>,
    },
}

/// Valid drop destination resolved under the pointer during drag-and-drop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinearDropTarget {
    IssuePosition {
        anchor_id: String,
        board_col: Option<usize>,
    },
    BoardColumn {
        col_idx: usize,
        state_name: String,
        state_type: WorkflowStateType,
    },
    NavActiveCycle,
    NavTriage,
    NavMyIssues,
    NavProject {
        project_id: String,
        project_name: String,
    },
}

/// Cache key for rendered Markdown detail lines in [`FrameLruCache`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DetailCacheKey {
    pub issue_id: String,
    pub updated_at: String,
    pub comment_count: usize,
    pub sub_issue_count: usize,
    /// Relations, attachments, and reactions.
    pub extras_count: (usize, usize, usize),
    pub width: u16,
    pub theme_id: String,
    pub ascii_icons: bool,
}

/// Part of the inspector a line belongs to, so clicks on list rows can be told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailSegment {
    Text,
    /// A blank line and a heading, then one line per sub-issue.
    SubIssues,
    /// A blank line and a heading, then one line per attachment.
    Attachments,
    ProjectLinks,
    Activity,
}

/// Rendered inspector lines, grouped by [`DetailSegment`].
pub type DetailStream = SegmentedLineStream<Line<'static>, DetailSegment>;

/// Computed Kanban column grouping workflow states cleanly across teams.
#[derive(Debug, Clone)]
pub struct BoardColumnData {
    pub title: String,
    pub state_type: WorkflowStateType,
    pub issues: Vec<LinearIssue>,
}

/// Complete deterministic UI state for the 60fps Linear TUI.
pub struct TuiState {
    // Session & workspace data
    pub viewer: Option<ViewerContext>,
    pub(crate) frame_utc: chrono::DateTime<chrono::Utc>,
    /// Id of the issue the list or board drew as selected this frame, for the inspector
    /// drawn after it; cleared as each frame starts.
    pub(crate) frame_selected: Option<String>,
    /// Next SLA badge change among the issues the last frame drew.
    pub sla_wake: Option<chrono::DateTime<chrono::Utc>>,
    pub(crate) view_pref_storage: Option<crate::storage::Storage>,
    pub authenticated: bool,
    pub demo_mode: bool,
    pub onboarding_api_key: String,
    pub onboarding_error: Option<String>,
    pub onboarding_submitting: bool,
    /// `true` while a one-click browser sign-in is waiting for approval.
    pub onboarding_browser_pending: bool,
    /// Cancels the background browser sign-in task (set when the effect is dispatched).
    pub onboarding_browser_abort: Option<tokio::task::AbortHandle>,
    pub teams: Vec<LinearTeam>,
    pub workflow_states: Vec<WorkflowState>,
    pub cycles: Vec<LinearCycle>,
    pub projects: Vec<LinearProject>,
    pub labels: Vec<LinearLabel>,
    pub users: Vec<LinearUser>,
    pub(crate) templates: Vec<crate::models::IssueTemplate>,
    pub(crate) activity: super::state_detail_v03::Activity,
    pub issues: Vec<LinearIssue>,
    pub comments_by_issue: HashMap<String, Vec<LinearComment>>,
    pub extras_by_issue: HashMap<String, IssueExtras>,
    pub saved_views: SavedViews,
    pub favorites: Vec<crate::models::Favorite>,
    pub my_issues_tab: usize,
    pub project_extras: HashMap<String, ProjectExtras>,
    pub project_labels: Vec<crate::models::ProjectLabel>,
    /// Cached documents with their content, most recently updated first.
    pub documents: Vec<LinearDocument>,
    pub initiatives: Vec<LinearInitiative>,
    /// The cycle shown by the Left Rail's cycle entry; `None` shows the active cycles.
    pub cycle_view: Option<String>,
    /// Cursor of each catalog.
    pub catalog_rows: HashMap<Catalog, usize>,
    /// Inbox notifications that are not snoozed, newest first.
    pub notifications: Vec<LinearNotification>,
    pub(crate) last_archived_notification: Option<String>,
    pub rate_limit: RateLimitSnapshot,

    // Navigation & selection
    pub nav_items: Vec<NavItem>,
    pub selected_nav: usize,
    pub nav_scroll: usize,
    pub(crate) nav_follow_selection: bool,
    pub view_mode: ViewMode,
    pub focus: FocusPane,
    pub zoomed_pane: Option<FocusPane>,
    pub selected_issue_idx: usize,
    /// Issues marked with `Space`, and the navigation item they were marked under.
    pub marked: std::collections::HashSet<String>,
    pub marked_nav: usize,
    /// Filters, sort order and grouping of the issue views.
    pub view: ViewOptions,
    /// Selected row of the Inbox, which shares `list_scroll` with the issue list.
    pub selected_notification: usize,
    pub list_scroll: usize,
    pub(crate) list_follow_selection: bool,
    pub board_col: usize,
    pub board_row: usize,
    pub board_col_scrolls: Vec<usize>,
    pub board_horiz_offset: usize,
    pub detail_scroll: usize,
    pub detail_max_scroll: usize,
    pub search_query: String,
    pub search_active: bool,
    pub(crate) server_search: Option<ServerSearch>,
    pub(crate) revealed_issue: Option<String>,

    // Appearance & caches
    pub palette: LinearPalette,
    pub theme_catalog: ThemeCatalog,
    pub icons: IconSet,
    pub no_color: bool,
    pub detail_cache: FrameLruCache<DetailCacheKey, DetailStream>,

    // Feedback, timers, and lifecycle
    pub toasts: ToastQueue,
    pub tasks: TaskBoard,
    pub syncing: bool,
    pub leader: Option<LeaderState>,
    pub overlay: OverlayState,
    pub recovered_create_drafts: std::collections::VecDeque<CreateIssueModal>,
    pub recovered_comment_drafts: std::collections::VecDeque<CommentModal>,
    pub create_draft: Option<CreateIssueModal>,
    pub comment_draft: Option<CommentModal>,
    pub pending_effects: Vec<UiEffect>,
    pub(crate) label_tasks: HashMap<String, (u64, tokio::task::JoinHandle<()>)>,
    pub should_quit: bool,
    pub quitting: bool,
    pub pending_writes: usize,

    // Mouse, layout & Day-1 drag-and-drop
    pub hitmap: LinearHitMap,
    pub link_hits: LinkHitMap,
    pub hover: HoverState,
    pub clicks: ClickTracker,
    pub divider_drag: PaneDividerDrag<DividerId>,
    pub scrollbar_drag: ScrollbarDrag<ScrollbarId>,
    pub scrollbar_geoms: HashMap<ScrollbarId, ScrollbarGeom>,
    pub drag_selection: DragSelectionState,
    pub item_drag: DragDropState<LinearDragPayload, LinearDropTarget>,
    pub nav_width_override: Option<u16>,
    pub detail_width_override: Option<u16>,
    pub last_nav_width: u16,
    pub last_detail_width: u16,
    pub pane_rects: Vec<Rect>,
    pub detail_rect: Option<Rect>,
    pub term_width: u16,
    pub term_height: u16,
    pub mouse_capture_enabled: bool,
}

impl TuiState {
    /// Returns `true` while work or quit draining needs animation ticks.
    ///
    /// Guarantees **0.0% idle CPU** (QA #6): when unauthenticated or idle, returns `false`
    /// so `next_loop_deadline` evaluates to `None` (infinite OS-blocking read).
    #[must_use]
    pub fn has_active_spinner(&self) -> bool {
        if !self.authenticated && !self.demo_mode {
            return self.onboarding_submitting || self.quitting;
        }
        self.syncing || self.tasks.first_running().is_some() || self.quitting
    }

    /// Expires an active `which-key` leader chord if older than `WHICH_KEY_TIMEOUT`.
    pub fn expire_leader(&mut self, now: Instant) -> bool {
        if self
            .leader
            .is_some_and(|l| l.is_expired(now, WHICH_KEY_TIMEOUT))
        {
            self.leader = None;
            return true;
        }
        false
    }

    /// Next UI deadline from active leader chord or toast expiry (None when completely idle).
    #[must_use]
    pub fn next_ui_deadline(&self) -> Option<Instant> {
        let leader_dl = self.leader.map(|l| l.expiry(WHICH_KEY_TIMEOUT));
        let toast_dl = self.toasts.next_expiry();
        match (leader_dl, toast_dl) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    /// Cancels any pending/active drag-and-drop and opens `overlay`.
    pub fn open_overlay(&mut self, overlay: OverlayState) {
        self.item_drag.cancel();
        self.drag_selection.clear();
        self.leader = None;
        self.overlay = overlay;
    }

    /// Closes the active overlay cleanly.
    pub fn close_overlay(&mut self) {
        match std::mem::take(&mut self.overlay) {
            OverlayState::CreateIssue(modal) if modal.has_draft() => {
                if let Some(old) = self.create_draft.replace(modal) {
                    self.recovered_create_drafts.push_front(old);
                }
                self.toast_draft_saved("press c to resume");
            }
            OverlayState::CommentComposer(modal) if modal.has_draft() => {
                self.toast_comment_draft_saved(&modal.target);
                if let Some(old) = self.comment_draft.replace(modal) {
                    self.recovered_comment_drafts.push_front(old);
                }
            }
            _ => {}
        }
    }

    pub(super) fn toast_draft_saved(&mut self, resume: &str) {
        let sep = if self.icons.is_ascii() { "|" } else { "·" };
        self.toast_info(format!("Draft saved {sep} {resume} (^U clears)"));
    }

    pub(super) fn toast_comment_draft_saved(&mut self, target: &CommentTarget) {
        self.toast_draft_saved(match target {
            CommentTarget::New => "press m to resume",
            _ => "reopen the composer to resume",
        });
    }

    /// Queues a deferred side effect for execution by the TUI runner.
    pub fn push_effect(&mut self, effect: UiEffect) {
        self.pending_effects.push(effect);
    }

    /// Drains all pending side effects, first queueing the fetch a newly selected saved view
    /// needs: the Left Rail selection changes in too many places to hook each one.
    pub fn take_effects(&mut self) -> Vec<UiEffect> {
        self.request_active_view();
        std::mem::take(&mut self.pending_effects)
    }

    /// Pushes an info toast.
    pub fn toast_info(&mut self, msg: impl Into<String>) {
        self.toasts.info(msg);
    }

    /// Pushes a warning toast.
    pub fn toast_warn(&mut self, msg: impl Into<String>) {
        self.toasts.warn(msg);
    }

    /// Pushes an error toast.
    pub fn toast_error(&mut self, msg: impl Into<String>) {
        self.quitting = false;
        self.toasts.error(msg);
    }
}
