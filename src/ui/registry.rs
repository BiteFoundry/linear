//! Single-source-of-truth [`ActionRegistry`] for Linear TUI (`LINEAR_ACTIONS`).
//!
//! Drives the responsive bottom keycap hint bar, `Ctrl+K` Command Palette (`PaletteState`),
//! `?` Help modal (`render_help_modal`), and `g`/`y` `which-key` leader popups.

use bitefoundry_tui_chrome::{ActionDescriptor, ActionRegistry, PaletteEntry};

use crate::ui::state::FocusPane;

/// Canonical keyboard & Command Palette actions for Linear TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinearActionId {
    // Primary workspace & view controls
    ViewList,
    ViewBoard,
    CreateIssue,
    Search,
    CommandPalette,
    OpenStatusPicker,
    OpenPriorityPicker,
    OpenAssigneePicker,
    OpenCyclePicker,
    OpenProjectPicker,
    OpenLabelPicker,
    OpenCommentComposer,
    ArchiveIssue,
    CreateSubIssue,
    OpenRelationPicker,
    SetDueDate,
    SetEstimate,
    SubscribeIssue,
    DeleteIssue,
    RestoreIssue,
    RemindIssue,
    SetMilestone,
    MoveTeam,
    OpenCommentActions,
    OpenAttachments,
    ToggleIssueHistory,
    ReactToIssue,
    ToggleMark,
    MarkAll,
    OpenFilter,
    ResetView,
    OpenSort,
    OpenGroup,
    EditExternal,
    PrintIssue,
    OpenHtmlPreview,
    OpenIssueMedia,
    SyncWorkspace,
    ToggleZoom,
    OpenThemePicker,
    OpenHelp,
    CycleFocus,
    FocusBack,
    PreviewScrollDown,
    PreviewScrollUp,
    HalfPageDown,
    HalfPageUp,
    ResetPaneWidths,
    ToggleMouseCapture,
    Quit,
    // Inbox
    InboxToggleRead,
    InboxSnooze,
    InboxArchive,
    // Projects
    PostProjectUpdate,
    RestoreProject,
    RestoreDocument,
    // `g` Go leader chords
    GoInbox,
    GoCurrentBranch,
    GoMyIssues,
    GoTriage,
    GoActiveCycle,
    GoAllIssues,
    GoProjects,
    GoDocuments,
    GoMembers,
    CreateIssueDocument,
    GoInitiatives,
    SwitchCycle,
    ToggleFavorite,
    SaveView,
    PrevCycle,
    NextCycle,
    GoBoard,
    GoList,
    GoTop,
    // `y` Yank leader chords
    YankIdentifier,
    YankUrl,
    YankMarkdown,
    YankTitle,
    YankBranch,
}

use LinearActionId as Id;

type Action = ActionDescriptor<Id, FocusPane>;

const MAIN: &[FocusPane] = &[FocusPane::Main];
const DETAIL: &[FocusPane] = &[FocusPane::Detail];
const MAIN_OR_NAV: &[FocusPane] = &[FocusPane::Nav, FocusPane::Main];

/// An action available everywhere, bound to any of `keys`, without a hint-bar entry.
const fn action(
    id: LinearActionId,
    keys: &'static [&'static str],
    label: &'static str,
    group: &'static str,
    priority: u8,
) -> Action {
    Action {
        id,
        keys,
        leader: None,
        chord: None,
        label,
        group,
        scopes: &[],
        priority,
        hint_label: None,
    }
}

/// A two-key chord; `keys` is the leader followed by the follow-up key, one character each.
const fn chord(
    id: LinearActionId,
    keys: &'static [&'static str],
    label: &'static str,
    group: &'static str,
    priority: u8,
) -> Action {
    Action {
        leader: Some(keys[0].as_bytes()[0] as char),
        chord: Some(keys[1].as_bytes()[0] as char),
        ..action(id, keys, label, group, priority)
    }
}

/// Limits an action to the panes in `scopes`.
const fn scoped(action: Action, scopes: &'static [FocusPane]) -> Action {
    Action { scopes, ..action }
}

/// Gives an action an entry in the bottom hint bar.
const fn hinted(action: Action, hint_label: &'static str) -> Action {
    Action {
        hint_label: Some(hint_label),
        ..action
    }
}

#[rustfmt::skip]
const ACTIONS: &[Action] = &[
    // Help displays groups in their first-seen order.
    action(Id::PrevCycle, &["["], "Prev tab (My Issues) / cycle", "View", 14),
    action(Id::NextCycle, &["]"], "Next tab (My Issues) / cycle", "View", 15),
    // Top-priority bottom hint bar entries (priorities 1..=6)
    hinted(action(Id::CreateIssue, &["c"], "Create new issue", "Issues", 1), "New"),
    hinted(action(Id::OpenStatusPicker, &["s"], "Change issue status", "Issues", 2), "Status"),
    hinted(action(Id::OpenPriorityPicker, &["p"], "Set issue priority (0..4)", "Issues", 3), "Priority"),
    hinted(action(Id::CommandPalette, &["Ctrl+K"], "Open Command Palette", "General", 4), "Cmd"),
    hinted(action(Id::Search, &["/"], "Search issues locally (FTS5 / CJK)", "Navigation", 5), "Search"),
    hinted(action(Id::Quit, &["q"], "Quit Linear TUI", "General", 6), "Quit"),
    // View switching
    action(Id::ViewList, &["1"], "Switch to Issue List view", "View", 10),
    action(Id::ViewBoard, &["2"], "Switch to Kanban Board view", "View", 11),
    action(Id::ToggleZoom, &["z"], "Toggle pane zoom (Esc unzoom)", "View", 12),
    action(Id::OpenThemePicker, &["t"], "Open Theme Picker (16+ presets)", "View", 13),
    // Issue mutations
    action(Id::OpenAssigneePicker, &["a"], "Assign issue", "Issues", 14),
    action(Id::OpenLabelPicker, &["l"], "Toggle issue labels", "Issues", 15),
    action(Id::OpenCyclePicker, &["Shift+C"], "Move issue to Cycle", "Issues", 16),
    action(Id::OpenProjectPicker, &["Shift+P"], "Move issue to Project", "Issues", 17),
    action(Id::OpenCommentComposer, &["m"], "Add comment to issue", "Issues", 18),
    action(Id::ArchiveIssue, &["x"], "Archive issue (Shift+Y confirm)", "Issues", 19),
    action(Id::EditExternal, &["e"], "Edit description or document in $EDITOR", "Issues", 20),
    action(Id::CreateSubIssue, &["Shift+S"], "Create sub-issue", "Issues", 60),
    action(Id::OpenRelationPicker, &["Shift+R"], "Edit issue relations", "Issues", 61),
    action(Id::SetDueDate, &["Shift+D"], "Set due date", "Issues", 62),
    action(Id::SetEstimate, &["Shift+E"], "Set estimate", "Issues", 63),
    action(Id::OpenCommentActions, &["Shift+M"], "Comment: reply/edit/react", "Issues", 64),
    action(Id::OpenAttachments, &["Shift+A"], "Open or add issue attachment", "Issues", 65),
    action(Id::ToggleIssueHistory, &["Shift+I"], "Toggle issue activity", "Issues", 82),
    action(Id::ReactToIssue, &["+"], "React to issue", "Issues", 66),
    action(Id::ToggleMark, &["Space"], "Select issue (Esc clears)", "Issues", 67),
    action(Id::MarkAll, &["Ctrl+A"], "Select all issues in view", "Issues", 68),
    action(Id::OpenHtmlPreview, &["H"], "Open Markdown/HTML reader modal", "Reader", 21),
    action(Id::OpenIssueMedia, &["v"], "Open first issue image or attachment in browser", "Reader", 22),
    action(Id::PrintIssue, &["Alt+P"], "Print issue with ANSI formatting", "Reader", 23),
    action(Id::SubscribeIssue, &["w"], "Toggle issue subscription", "Issues", 76),
    action(Id::DeleteIssue, &["Shift+X"], "Delete issue", "Issues", 77),
    action(Id::RestoreIssue, &[], "Restore issue", "Issues", 78),
    action(Id::RemindIssue, &["Shift+N"], "Remind me about issue", "Issues", 79),
    action(Id::SetMilestone, &["Shift+W"], "Set issue milestone", "Issues", 80),
    action(Id::MoveTeam, &["Shift+T"], "Move issue to another team", "Issues", 81),
    // Workspace & navigation
    action(Id::SyncWorkspace, &["r"], "Sync workspace delta", "General", 24),
    scoped(hinted(action(Id::FocusBack, &["Esc", "<-"], "Back to list", "Navigation", 0), "Back"), DETAIL),
    action(Id::CycleFocus, &["Tab"], "Cycle pane focus (Nav -> Main -> Detail)", "Navigation", 25),
    scoped(action(Id::PreviewScrollDown, &["J"], "Scroll detail preview down (+3)", "Navigation", 26), MAIN_OR_NAV),
    scoped(action(Id::PreviewScrollUp, &["K"], "Scroll detail preview up (-3)", "Navigation", 27), MAIN_OR_NAV),
    action(Id::HalfPageDown, &["Ctrl+D"], "Scroll detail half-page down", "Navigation", 28),
    action(Id::HalfPageUp, &["Ctrl+U"], "Scroll detail half-page up", "Navigation", 29),
    action(Id::ResetPaneWidths, &["0"], "Reset pane divider widths", "View", 30),
    action(Id::OpenFilter, &["f"], "Filter issues", "View", 70),
    action(Id::OpenSort, &["o"], "Sort issues", "View", 71),
    action(Id::OpenGroup, &["Shift+O"], "Group issue list", "View", 72),
    action(Id::ResetView, &["Shift+F"], "Reset filters, sort, grouping", "View", 73),
    action(Id::ToggleFavorite, &["*"], "Toggle favorite", "View", 82),
    action(Id::SaveView, &["Shift+V"], "Save view", "View", 83),
    action(Id::ToggleMouseCapture, &["Alt+M"], "Toggle terminal mouse capture", "General", 31),
    action(Id::OpenHelp, &["?"], "Show keyboard & mouse help", "General", 32),
    // Inbox: these keys replace their usual action while the Inbox has focus
    scoped(action(Id::InboxToggleRead, &["r"], "Mark read / unread", "Inbox", 33), MAIN),
    scoped(action(Id::InboxSnooze, &["h"], "Snooze notification", "Inbox", 34), MAIN),
    scoped(action(Id::InboxArchive, &["e"], "Archive notification", "Inbox", 35), MAIN),
    action(Id::PostProjectUpdate, &["u"], "Post project status update", "Projects", 36),
    action(Id::RestoreProject, &[], "Restore project", "Projects", 78),
    action(Id::RestoreDocument, &[], "Restore document", "General", 78),
    action(Id::CreateIssueDocument, &[], "Create issue document", "Issues", 79),
    // `g` Go leader chords
    chord(Id::GoInbox, &["g", "i"], "Go to Inbox", "Go (g)", 39),
    chord(Id::GoCurrentBranch, &["g", "."], "Go to current branch issue", "Go (g)", 50),
    chord(Id::GoMyIssues, &["g", "m"], "Go to My Issues", "Go (g)", 40),
    chord(Id::GoMembers, &["g", "u"], "Members workload", "Go (g)", 56),
    chord(Id::GoTriage, &["g", "t"], "Go to Triage", "Go (g)", 41),
    chord(Id::GoActiveCycle, &["g", "c"], "Go to Active Cycle", "Go (g)", 42),
    chord(Id::GoAllIssues, &["g", "a"], "Go to All Issues", "Go (g)", 43),
    chord(Id::GoProjects, &["g", "p"], "Go to Projects", "Go (g)", 47),
    chord(Id::GoDocuments, &["g", "d"], "Go to Documents", "Go (g)", 48),
    chord(Id::GoInitiatives, &["g", "n"], "Go to Initiatives", "Go (g)", 49),
    chord(Id::SwitchCycle, &["g", "v"], "Switch cycle", "Go (g)", 55),
    chord(Id::GoBoard, &["g", "b"], "Switch to Kanban Board", "Go (g)", 44),
    chord(Id::GoList, &["g", "l"], "Switch to Issue List", "Go (g)", 45),
    chord(Id::GoTop, &["g", "g"], "Jump to top", "Go (g)", 46),
    // `y` Yank leader chords
    chord(Id::YankIdentifier, &["y", "i"], "Copy issue identifier (ENG-12)", "Yank (y)", 50),
    chord(Id::YankUrl, &["y", "u"], "Copy issue URL", "Yank (y)", 51),
    chord(Id::YankMarkdown, &["y", "m"], "Copy issue Markdown", "Yank (y)", 52),
    chord(Id::YankTitle, &["y", "t"], "Copy issue title", "Yank (y)", 53),
    chord(Id::YankBranch, &["y", "b"], "Copy git branch name", "Yank (y)", 54),
];

/// Single-source-of-truth registry for Linear TUI.
pub static LINEAR_ACTIONS: ActionRegistry<LinearActionId, FocusPane> = ActionRegistry::new(ACTIONS);

/// Human-readable popup title for a registered leader prefix.
#[must_use]
pub const fn leader_title(leader: char) -> &'static str {
    match leader {
        'g' => "g · Go",
        'y' => "y · Yank",
        _ => "Leader",
    }
}

/// Builds `PaletteEntry` + parallel `LinearActionId` list for `PaletteState` (`Ctrl+K`).
#[must_use]
pub fn build_palette_entries(scope: FocusPane) -> (Vec<PaletteEntry>, Vec<LinearActionId>) {
    let mut entries = Vec::new();
    let mut ids = Vec::new();
    for desc in LINEAR_ACTIONS.palette_items(scope, "") {
        entries.push(
            PaletteEntry::new(desc.label, desc.keys.join(" "))
                .with_detail(desc.group)
                .with_priority(100 - i32::from(desc.priority)),
        );
        ids.push(desc.id);
    }
    (entries, ids)
}

/// Derives widest-first responsive bottom hint tiers directly from [`LINEAR_ACTIONS`].
#[must_use]
pub fn responsive_hint_tiers(scope: FocusPane) -> Vec<Vec<(String, &'static str)>> {
    let mut all = LINEAR_ACTIONS.hint_items(scope);
    // The status bar shows the primary key; help shows all bindings.
    for (keys, _) in &mut all {
        if let Some(end) = keys.find(' ') {
            keys.truncate(end);
        }
    }
    if all.is_empty() {
        return Vec::new();
    }
    let last = all.last().cloned();
    let mut tiers = Vec::with_capacity(4);
    tiers.push(all.clone());
    if all.len() > 4 {
        let mut med = all[..3].to_vec();
        if let Some(q) = last.clone() {
            med.push(q);
        }
        tiers.push(med);
    }
    if all.len() > 2 {
        let mut compact = vec![all[0].clone()];
        if let Some(q) = last.clone() {
            compact.push(q);
        }
        tiers.push(compact);
    }
    if let Some(q) = last {
        tiers.push(vec![q]);
    }
    tiers
}
