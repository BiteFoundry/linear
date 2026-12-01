//! Core Linear TUI state, overlays, drag-and-drop payloads, and deferred side-effect intents.

use std::collections::HashMap;
use std::time::Instant;

use bitefoundry_theme::{ThemeCatalog, ThemePickerLayout, ThemePickerState};
use bitefoundry_tui_chrome::{
    ConfirmModalLayout, ConfirmSpec, ContextMenuState, FrameLruCache, IconSet, LeaderState,
    ListModalState, PaletteState, SegmentedLineStream, TaskBoard, ToastQueue, WHICH_KEY_TIMEOUT,
};
use bitefoundry_tui_mouse::{
    ClickTracker, DragDropState, DragSelectionState, HoverState, LinkHitMap, PaneDividerDrag,
    ScrollbarDrag, ScrollbarGeom,
};
use bitefoundry_tui_preview::{HtmlPreviewState, ImagePreviewState};
use ratatui::{layout::Rect, text::Line};

use crate::{
    models::{
        IssueAttachment, IssueReaction, IssueRelation, IssueRelationKind, LinearComment,
        LinearCycle, LinearDocument, LinearInitiative, LinearIssue, LinearLabel,
        LinearNotification, LinearProject, LinearTeam, LinearUser, ProjectHealth,
        RateLimitSnapshot, ViewerContext, WorkflowState, WorkflowStateType,
    },
    service::{CreateIssueRequest, UpdateIssueRequest},
    ui::{
        filter_bar::{FilterDim, ViewOptions},
        hitmap::{DividerId, LinearHitMap, ScrollbarId},
        registry::LinearActionId,
        state_catalog::{Catalog, ProjectExtras, ProjectRequest},
        state_knowledge::DocumentRequest,
        state_search::ServerSearch,
        state_views::SavedViews,
        theme::LinearPalette,
    },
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
            Self::SavedView { name, .. } | Self::Project { name, .. } => name.clone(),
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

/// Kind of quick property picker rendered through `ListModalState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Status,
    Priority,
    Assignee,
    Cycle,
    Project,
    Estimate,
    Reminder,
    Milestone,
    MoveTeam,
    /// Inbox snooze length; the picker's `issue_id` carries the notification id.
    Snooze,
    /// Health to report with a project status update; `issue_id` carries the project id.
    ProjectHealth,
    /// Relation kinds to add, followed by the issue's relations to remove.
    Relation,
    /// The issue's attachments; choosing one opens its URL.
    Attachment,
    /// The issue's comments; choosing one opens [`Self::CommentAction`] for it.
    Comment,
    /// Reply, react, edit, or delete; each option id is `<verb>:<comment id>`.
    CommentAction,
    /// Emoji to react with; each option id is `<comment id, or empty for the issue>|<emoji>`.
    Reaction,
    /// View options (see `filter_bar.rs`): the properties to filter by, the checklist of one
    /// property's values, the sort orders, and the groupings.
    Filter,
    FilterValue(FilterDim),
    Sort,
    Group,
    /// The cycles the Left Rail's cycle entry can show; `issue_id` is unused.
    CycleView,
}

/// Active input field inside the `c` Create Issue modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CreateField {
    #[default]
    Title,
    Team,
    Priority,
    Description,
}

impl CreateField {
    pub const fn next(self) -> Self {
        match self {
            Self::Title => Self::Team,
            Self::Team => Self::Priority,
            Self::Priority => Self::Description,
            Self::Description => Self::Title,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Title => Self::Description,
            Self::Team => Self::Title,
            Self::Priority => Self::Team,
            Self::Description => Self::Priority,
        }
    }
}

/// State for the `c` Create Issue modal.
#[derive(Debug, Clone)]
pub struct CreateIssueModal {
    pub teams: Vec<(String, String)>, // (key, name)
    pub team_idx: usize,
    pub title: String,
    pub priority: i32,
    pub description: String,
    pub field: CreateField,
}

impl CreateIssueModal {
    pub fn has_draft(&self) -> bool {
        !self.title.trim().is_empty() || !self.description.trim().is_empty()
    }
}

/// What the Comment composer writes when submitted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CommentTarget {
    /// A new top-level comment on the issue.
    #[default]
    New,
    /// A reply in the thread of this comment id.
    Reply(String),
    /// A new body for this comment id.
    Edit(String),
    /// A status update on a project, reporting this health; the modal's `issue_id` and
    /// `identifier` carry the project's id and name.
    ProjectUpdate(Option<ProjectHealth>),
}

/// State for the `m` Comment composer modal.
#[derive(Debug, Clone)]
pub struct CommentModal {
    pub issue_id: String,
    pub identifier: String,
    pub title: String,
    pub body: String,
    pub target: CommentTarget,
}

impl CommentModal {
    pub fn has_draft(&self) -> bool {
        !self.body.trim().is_empty()
    }
}

/// The single value a [`PromptModal`] asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// `YYYY-MM-DD`, or empty to clear the due date.
    DueDate,
    Reminder,
    RestoreIssue,
    /// Title of a new sub-issue.
    SubIssue,
    /// Identifier of the issue to relate to, read from the open issue's side.
    Relate(IssueRelationKind),
}

/// State for the one-line prompt that sets a property of an issue.
#[derive(Debug, Clone)]
pub struct PromptModal {
    pub kind: PromptKind,
    pub issue_id: String,
    pub identifier: String,
    pub value: String,
}

/// A read or write behind the inspector: when it lands, the issue's comments, relations,
/// attachments, and reactions are replaced by what the cache then holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailRequest {
    /// Re-read the issue from Linear.
    Refresh,
    Link {
        kind: IssueRelationKind,
        other: String,
    },
    Unlink {
        relation_id: String,
    },
    Reply {
        comment_id: String,
        body: String,
    },
    EditComment {
        comment_id: String,
        body: String,
    },
    DeleteComment {
        comment_id: String,
    },
    React {
        comment_id: Option<String>,
        emoji: String,
    },
    Unreact {
        reaction_id: String,
    },
}

/// Relations, attachments, and reactions of an issue, as far as the cache knows them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssueExtras {
    pub relations: Vec<IssueRelation>,
    pub attachments: Vec<IssueAttachment>,
    pub reactions: Vec<IssueReaction>,
}

/// Action triggered by an item inside the right-click [`ContextMenuState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextAction {
    Action(LinearActionId),
    CopyText { label: &'static str, value: String },
}

/// Active floating modal overlay (strictly one open at a time).
#[derive(Debug, Default)]
pub enum OverlayState {
    #[default]
    None,
    CommandPalette {
        state: PaletteState,
        actions: Vec<LinearActionId>,
    },
    ListPicker {
        kind: PickerKind,
        issue_id: String,
        state: ListModalState,
        option_ids: Vec<String>,
    },
    LabelPicker(super::action::overlays_v03::LabelPicker),
    CreateIssue(CreateIssueModal),
    CommentComposer(CommentModal),
    Prompt(PromptModal),
    ConfirmDeleteIssue {
        issue_id: String,
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    ConfirmDeleteComment {
        issue_id: String,
        comment_id: String,
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    ConfirmArchive {
        issue_id: String,
        identifier: String,
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    ConfirmQuit {
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    Help {
        scroll: usize,
    },
    ThemePicker {
        state: Box<ThemePickerState>,
        layout: ThemePickerLayout,
        hover: Option<usize>,
    },
    ContextMenu {
        state: ContextMenuState,
        actions: Vec<ContextAction>,
    },
    HtmlPreview {
        state: Box<HtmlPreviewState>,
        title: String,
    },
    ImagePreview {
        state: ImagePreviewState,
        cache_key: String,
    },
}

impl OverlayState {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }

    #[must_use]
    pub fn has_unsaved_edits(&self) -> bool {
        match self {
            Self::CreateIssue(m) => m.has_draft(),
            Self::CommentComposer(m) => m.has_draft(),
            _ => false,
        }
    }
}

/// An Inbox change already applied in memory and still to be written through the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboxWrite {
    SetRead { id: String, read: bool },
    Snooze { id: String, hours: i64 },
    Archive { id: String },
}

/// Side effect queued by pure UI reducers and executed by `src/tui/effects.rs`.
#[derive(Debug, Clone)]
pub enum UiEffect {
    SyncWorkspace,
    SearchRemote(std::sync::Arc<str>),
    IssueOperation(String, super::action::overlays_v03::IssueOperation),
    CreateIssue(CreateIssueRequest),
    UpdateIssue {
        issue_id: String,
        identifier: String,
        prev_snapshot: Box<LinearIssue>,
        patch: UpdateIssueRequest,
        summary: String,
    },
    AddComment {
        issue_id: String,
        identifier: String,
        body: String,
    },
    ArchiveIssue {
        issue_id: String,
        identifier: String,
        prev_snapshot: Box<LinearIssue>,
    },
    EditExternal {
        issue_id: String,
        identifier: String,
        current_description: String,
    },
    PrintIssue {
        issue_id: String,
    },
    SaveTheme(String),
    CopyClipboard(String),
    EmitOsc52(String),
    OpenUrl(String),
    ToggleMouseCapture(bool),
    SubmitApiKeyLogin(String),
    StartBrowserLogin,
    InboxWrite(InboxWrite),
    Project {
        project_id: String,
        request: ProjectRequest,
    },
    /// Ask Linear which issues a saved view lists now.
    LoadView {
        view_id: String,
    },
    Detail {
        issue_id: String,
        request: DetailRequest,
    },
    Document {
        document_id: String,
        request: DocumentRequest,
    },
    /// Edit a document's Markdown in `$EDITOR`, then save it.
    EditDocument {
        document_id: String,
        content: String,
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
    pub issues: Vec<LinearIssue>,
    pub comments_by_issue: HashMap<String, Vec<LinearComment>>,
    pub extras_by_issue: HashMap<String, IssueExtras>,
    pub saved_views: SavedViews,
    pub project_extras: HashMap<String, ProjectExtras>,
    /// Cached documents with their content, most recently updated first.
    pub documents: Vec<LinearDocument>,
    pub initiatives: Vec<LinearInitiative>,
    /// The cycle shown by the Left Rail's cycle entry; `None` shows the active cycles.
    pub cycle_view: Option<String>,
    /// Cursor of each catalog.
    pub catalog_rows: HashMap<Catalog, usize>,
    /// Inbox notifications that are not snoozed, newest first.
    pub notifications: Vec<LinearNotification>,
    pub rate_limit: RateLimitSnapshot,

    // Navigation & selection
    pub nav_items: Vec<NavItem>,
    pub selected_nav: usize,
    pub nav_scroll: usize,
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
    pub pending_effects: Vec<UiEffect>,
    pub(crate) label_tasks: HashMap<String, (u64, tokio::task::JoinHandle<()>)>,
    pub should_quit: bool,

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
    /// Returns `true` ONLY when an active sync or background mutation is running.
    ///
    /// Guarantees **0.0% idle CPU** (QA #6): when unauthenticated or idle, returns `false`
    /// so `next_loop_deadline` evaluates to `None` (infinite OS-blocking read).
    #[must_use]
    pub fn has_active_spinner(&self) -> bool {
        if !self.authenticated && !self.demo_mode {
            return self.onboarding_submitting;
        }
        self.syncing || self.tasks.first_running().is_some()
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
        self.overlay = OverlayState::None;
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
        self.toasts.error(msg);
    }
}
