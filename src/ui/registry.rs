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
    EditExternal,
    PrintIssue,
    OpenHtmlPreview,
    OpenImagePreview,
    SyncWorkspace,
    ToggleZoom,
    OpenThemePicker,
    OpenHelp,
    CycleFocus,
    PreviewScrollDown,
    PreviewScrollUp,
    HalfPageDown,
    HalfPageUp,
    ResetPaneWidths,
    ToggleMouseCapture,
    Quit,
    // `g` Go leader chords
    GoMyIssues,
    GoTriage,
    GoActiveCycle,
    GoAllIssues,
    GoBoard,
    GoList,
    GoTop,
    // `y` Yank leader chords
    YankIdentifier,
    YankUrl,
    YankMarkdown,
    YankTitle,
}

const MAIN_OR_NAV: &[FocusPane] = &[FocusPane::Nav, FocusPane::Main];

const ACTIONS: &[ActionDescriptor<LinearActionId, FocusPane>] = &[
    // Top-priority bottom hint bar entries (priorities 1..=6)
    ActionDescriptor {
        id: LinearActionId::CreateIssue,
        keys: &["c"],
        leader: None,
        chord: None,
        label: "Create new issue",
        group: "Issues",
        scopes: &[],
        priority: 1,
        hint_label: Some("New"),
    },
    ActionDescriptor {
        id: LinearActionId::OpenStatusPicker,
        keys: &["s"],
        leader: None,
        chord: None,
        label: "Change issue status",
        group: "Issues",
        scopes: &[],
        priority: 2,
        hint_label: Some("Status"),
    },
    ActionDescriptor {
        id: LinearActionId::OpenPriorityPicker,
        keys: &["p"],
        leader: None,
        chord: None,
        label: "Set issue priority (0..4)",
        group: "Issues",
        scopes: &[],
        priority: 3,
        hint_label: Some("Priority"),
    },
    ActionDescriptor {
        id: LinearActionId::CommandPalette,
        keys: &["Ctrl+K"],
        leader: None,
        chord: None,
        label: "Open Command Palette",
        group: "General",
        scopes: &[],
        priority: 4,
        hint_label: Some("Cmd"),
    },
    ActionDescriptor {
        id: LinearActionId::Search,
        keys: &["/"],
        leader: None,
        chord: None,
        label: "Search issues locally (FTS5 / CJK)",
        group: "Navigation",
        scopes: &[],
        priority: 5,
        hint_label: Some("Search"),
    },
    ActionDescriptor {
        id: LinearActionId::Quit,
        keys: &["q"],
        leader: None,
        chord: None,
        label: "Quit Linear TUI",
        group: "General",
        scopes: &[],
        priority: 6,
        hint_label: Some("Quit"),
    },
    // View switching
    ActionDescriptor {
        id: LinearActionId::ViewList,
        keys: &["1"],
        leader: None,
        chord: None,
        label: "Switch to Issue List view",
        group: "View",
        scopes: &[],
        priority: 10,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::ViewBoard,
        keys: &["2"],
        leader: None,
        chord: None,
        label: "Switch to Kanban Board view",
        group: "View",
        scopes: &[],
        priority: 11,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::ToggleZoom,
        keys: &["z"],
        leader: None,
        chord: None,
        label: "Toggle pane zoom (Esc unzoom)",
        group: "View",
        scopes: &[],
        priority: 12,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::OpenThemePicker,
        keys: &["t"],
        leader: None,
        chord: None,
        label: "Open Theme Picker (16+ presets)",
        group: "View",
        scopes: &[],
        priority: 13,
        hint_label: None,
    },
    // Issue mutations
    ActionDescriptor {
        id: LinearActionId::OpenAssigneePicker,
        keys: &["a"],
        leader: None,
        chord: None,
        label: "Assign issue",
        group: "Issues",
        scopes: &[],
        priority: 14,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::OpenLabelPicker,
        keys: &["l"],
        leader: None,
        chord: None,
        label: "Toggle issue labels",
        group: "Issues",
        scopes: &[],
        priority: 15,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::OpenCyclePicker,
        keys: &["Shift+C"],
        leader: None,
        chord: None,
        label: "Move issue to Cycle",
        group: "Issues",
        scopes: &[],
        priority: 16,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::OpenProjectPicker,
        keys: &["Shift+P"],
        leader: None,
        chord: None,
        label: "Move issue to Project",
        group: "Issues",
        scopes: &[],
        priority: 17,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::OpenCommentComposer,
        keys: &["m"],
        leader: None,
        chord: None,
        label: "Add comment to issue",
        group: "Issues",
        scopes: &[],
        priority: 18,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::ArchiveIssue,
        keys: &["x"],
        leader: None,
        chord: None,
        label: "Archive issue (Shift+Y confirm)",
        group: "Issues",
        scopes: &[],
        priority: 19,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::EditExternal,
        keys: &["e"],
        leader: None,
        chord: None,
        label: "Edit description in $EDITOR",
        group: "Issues",
        scopes: &[],
        priority: 20,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::OpenHtmlPreview,
        keys: &["H"],
        leader: None,
        chord: None,
        label: "Open Markdown/HTML reader modal",
        group: "Reader",
        scopes: &[],
        priority: 21,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::OpenImagePreview,
        keys: &["v"],
        leader: None,
        chord: None,
        label: "Preview issue image attachment",
        group: "Reader",
        scopes: &[],
        priority: 22,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::PrintIssue,
        keys: &["Alt+P"],
        leader: None,
        chord: None,
        label: "Print issue with ANSI formatting",
        group: "Reader",
        scopes: &[],
        priority: 23,
        hint_label: None,
    },
    // Workspace & navigation
    ActionDescriptor {
        id: LinearActionId::SyncWorkspace,
        keys: &["r"],
        leader: None,
        chord: None,
        label: "Sync workspace delta",
        group: "General",
        scopes: &[],
        priority: 24,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::CycleFocus,
        keys: &["Tab"],
        leader: None,
        chord: None,
        label: "Cycle pane focus (Nav -> Main -> Detail)",
        group: "Navigation",
        scopes: &[],
        priority: 25,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::PreviewScrollDown,
        keys: &["J"],
        leader: None,
        chord: None,
        label: "Scroll detail preview down (+3)",
        group: "Navigation",
        scopes: MAIN_OR_NAV,
        priority: 26,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::PreviewScrollUp,
        keys: &["K"],
        leader: None,
        chord: None,
        label: "Scroll detail preview up (-3)",
        group: "Navigation",
        scopes: MAIN_OR_NAV,
        priority: 27,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::HalfPageDown,
        keys: &["Ctrl+D"],
        leader: None,
        chord: None,
        label: "Scroll detail half-page down",
        group: "Navigation",
        scopes: &[],
        priority: 28,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::HalfPageUp,
        keys: &["Ctrl+U"],
        leader: None,
        chord: None,
        label: "Scroll detail half-page up",
        group: "Navigation",
        scopes: &[],
        priority: 29,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::ResetPaneWidths,
        keys: &["0"],
        leader: None,
        chord: None,
        label: "Reset pane divider widths",
        group: "View",
        scopes: &[],
        priority: 30,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::ToggleMouseCapture,
        keys: &["Alt+M"],
        leader: None,
        chord: None,
        label: "Toggle terminal mouse capture",
        group: "General",
        scopes: &[],
        priority: 31,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::OpenHelp,
        keys: &["?"],
        leader: None,
        chord: None,
        label: "Show keyboard & mouse help",
        group: "General",
        scopes: &[],
        priority: 32,
        hint_label: None,
    },
    // `g` Go leader chords
    ActionDescriptor {
        id: LinearActionId::GoMyIssues,
        keys: &["g", "m"],
        leader: Some('g'),
        chord: Some('m'),
        label: "Go to My Issues",
        group: "Go (g)",
        scopes: &[],
        priority: 40,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::GoTriage,
        keys: &["g", "t"],
        leader: Some('g'),
        chord: Some('t'),
        label: "Go to Triage",
        group: "Go (g)",
        scopes: &[],
        priority: 41,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::GoActiveCycle,
        keys: &["g", "c"],
        leader: Some('g'),
        chord: Some('c'),
        label: "Go to Active Cycle",
        group: "Go (g)",
        scopes: &[],
        priority: 42,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::GoAllIssues,
        keys: &["g", "a"],
        leader: Some('g'),
        chord: Some('a'),
        label: "Go to All Issues",
        group: "Go (g)",
        scopes: &[],
        priority: 43,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::GoBoard,
        keys: &["g", "b"],
        leader: Some('g'),
        chord: Some('b'),
        label: "Switch to Kanban Board",
        group: "Go (g)",
        scopes: &[],
        priority: 44,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::GoList,
        keys: &["g", "l"],
        leader: Some('g'),
        chord: Some('l'),
        label: "Switch to Issue List",
        group: "Go (g)",
        scopes: &[],
        priority: 45,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::GoTop,
        keys: &["g", "g"],
        leader: Some('g'),
        chord: Some('g'),
        label: "Jump to top",
        group: "Go (g)",
        scopes: &[],
        priority: 46,
        hint_label: None,
    },
    // `y` Yank leader chords
    ActionDescriptor {
        id: LinearActionId::YankIdentifier,
        keys: &["y", "i"],
        leader: Some('y'),
        chord: Some('i'),
        label: "Copy issue identifier (ENG-12)",
        group: "Yank (y)",
        scopes: &[],
        priority: 50,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::YankUrl,
        keys: &["y", "u"],
        leader: Some('y'),
        chord: Some('u'),
        label: "Copy issue URL",
        group: "Yank (y)",
        scopes: &[],
        priority: 51,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::YankMarkdown,
        keys: &["y", "m"],
        leader: Some('y'),
        chord: Some('m'),
        label: "Copy issue Markdown",
        group: "Yank (y)",
        scopes: &[],
        priority: 52,
        hint_label: None,
    },
    ActionDescriptor {
        id: LinearActionId::YankTitle,
        keys: &["y", "t"],
        leader: Some('y'),
        chord: Some('t'),
        label: "Copy issue title",
        group: "Yank (y)",
        scopes: &[],
        priority: 53,
        hint_label: None,
    },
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
    let all = LINEAR_ACTIONS.hint_items(scope);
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
