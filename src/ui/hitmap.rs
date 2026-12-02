//! Per-frame screen rectangle hit-testing types for `linear` TUI mouse & drag-and-drop.

use bitefoundry_tui_mouse::HitMap;
use ratatui::layout::Rect;

use crate::ui::registry::LinearActionId;

/// Clickable top-frame or overlay action buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonId {
    CreateIssue,
    CommandPalette,
    ThemePicker,
    Help,
    Sync,
    SignInWithBrowser,
    SubmitSignIn,
    OpenApiKeySettings,
    Quit,
    ConfirmOk,
    ConfirmCancel,
    /// A status-bar keycap hint; runs its registry action.
    Action(LinearActionId),
}

/// Draggable vertical pane dividers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DividerId {
    NavRail,
    DetailPane,
}

/// Interactive pane scrollbars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrollbarId {
    Nav,
    List,
    Detail,
}

/// Every clickable, hoverable, or droppable screen target registered per frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    Tab(usize),
    MyIssuesTab(usize),
    Button(ButtonId),
    NavPane,
    NavRow(usize),
    ListRow(usize),
    InboxRow(usize),
    /// A row of the open catalog (see `catalog_view.rs`).
    CatalogRow(usize),
    BoardColumn(usize),
    BoardCard {
        col: usize,
        row: usize,
    },
    DetailPane,
    DetailSubIssue(usize),
    DetailAttachment(usize),
    DetailProjectLink(usize),
    PaneDivider(DividerId),
    Scrollbar(ScrollbarId),
    SearchBar,
    /// The line naming active filters, sort and grouping; a click opens the filter picker.
    FilterBar,
    OverlayBackdrop,
    OverlayBody(Rect),
    OverlayItem(usize),
}

/// Typed per-frame z-order hit map backed by `bitefoundry-tui-mouse`.
pub type LinearHitMap = HitMap<HitTarget>;
