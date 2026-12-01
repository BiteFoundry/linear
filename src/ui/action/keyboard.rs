//! Keyboard event dispatch with Korean 2-beolsik IME normalization, `g`/`y` leader chords,
//! live `/` FTS5 search bar editing, and Linear-native keyboard shortcuts.

use std::time::Instant;

use bitefoundry_tui_chrome::{
    is_actionable_key, normalize_ime_key, printable_text_char, LeaderState,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::ui::{
    action::{execute_action_id, overlays::handle_overlay_key},
    registry::{LinearActionId, LINEAR_ACTIONS},
    state::{FocusPane, TuiState, UiEffect, ViewMode},
};

/// Linear page that hosts Personal API keys (Settings → Account → Security & access).
pub(super) const LINEAR_API_SETTINGS_URL: &str = "https://linear.app/settings/account/security";

/// Processes one terminal [`KeyEvent`] and returns `true` when the UI should repaint.
pub fn handle_key_event(state: &mut TuiState, raw_key: KeyEvent) -> bool {
    if !is_actionable_key(raw_key) {
        return false;
    }

    // Active floating overlay owns keyboard input exclusively.
    if state.overlay.is_open() {
        return handle_overlay_key(state, raw_key);
    }

    // Unauthenticated onboarding shortcuts
    if !state.authenticated && !state.demo_mode {
        return handle_onboarding_key(state, raw_key);
    }

    // Live inline `/` search bar editing mode
    if state.search_active {
        return handle_search_bar_key(state, raw_key);
    }

    let key = normalize_ime_key(raw_key);

    // `Esc` cancels drag-and-drop, leader chord, zoom, marks, or active search query in strict
    // order.
    if key.code == KeyCode::Esc {
        if state.item_drag.is_engaged() {
            state.item_drag.cancel();
            state.clicks = bitefoundry_tui_mouse::ClickTracker::new();
            state.toast_info("Drag cancelled");
            return true;
        }
        if state.leader.take().is_some() {
            return true;
        }
        if state.zoomed_pane.take().is_some() {
            return true;
        }
        if state.clear_marks() {
            return true;
        }
        if !state.search_query.is_empty() {
            state.search_query.clear();
            state.selected_issue_idx = 0;
            state.list_scroll = 0;
            state.clamp_selections();
            return true;
        }
        return false;
    }

    // Active `g`/`y` leader chord completion
    if let Some(leader) = state.leader.take() {
        if let KeyCode::Char(ch) = key.code {
            if let Some(action_id) =
                LINEAR_ACTIONS.resolve_leader_chord(leader.leader, ch, state.focus)
            {
                execute_action_id(state, action_id);
                return true;
            }
        }
        return true;
    }

    // Control / Alt modifier shortcuts
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return handle_ctrl_key(state, key.code);
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        return handle_alt_key(state, key.code);
    }
    if state.focus == FocusPane::Main && state.inbox_active() && handle_inbox_key(state, key.code) {
        return true;
    }
    if state.focus == FocusPane::Main
        && state.active_catalog().is_some()
        && handle_catalog_key(state, key.code)
    {
        return true;
    }

    handle_plain_key(state, key.code)
}

/// Keys the Inbox takes over while it has focus; every other key keeps its usual meaning.
fn handle_inbox_key(state: &mut TuiState, code: KeyCode) -> bool {
    match code {
        KeyCode::Char('j') | KeyCode::Down => state.move_notification_selection(1),
        KeyCode::Char('k') | KeyCode::Up => state.move_notification_selection(-1),
        KeyCode::Char('G') => state.move_notification_selection(isize::MAX),
        KeyCode::Enter => state.open_selected_notification(),
        KeyCode::Char('r') => execute_action_id(state, LinearActionId::InboxToggleRead),
        KeyCode::Char('h') => execute_action_id(state, LinearActionId::InboxSnooze),
        KeyCode::Char('e') => execute_action_id(state, LinearActionId::InboxArchive),
        _ => return false,
    }
    true
}

/// Keys a catalog takes over while it has focus; every other key keeps its usual meaning.
fn handle_catalog_key(state: &mut TuiState, code: KeyCode) -> bool {
    match code {
        KeyCode::Char('j') | KeyCode::Down => state.move_catalog_selection(1),
        KeyCode::Char('k') | KeyCode::Up => state.move_catalog_selection(-1),
        KeyCode::Char('G') => state.move_catalog_selection(isize::MAX),
        KeyCode::Enter => state.open_selected_catalog_row(),
        _ => return false,
    }
    true
}

fn handle_onboarding_key(state: &mut TuiState, raw_key: KeyEvent) -> bool {
    let key = normalize_ime_key(raw_key);
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('c' | 'C') => {
                state.should_quit = true;
                true
            }
            KeyCode::Char('l' | 'L') => {
                state.start_onboarding_browser_login();
                true
            }
            KeyCode::Char('o' | 'O') => {
                state.push_effect(UiEffect::OpenUrl(LINEAR_API_SETTINGS_URL.to_string()));
                true
            }
            KeyCode::Char('t' | 'T') => {
                state.open_theme_picker();
                true
            }
            KeyCode::Char('u' | 'U') if !state.onboarding_submitting => {
                state.onboarding_api_key.clear();
                state.onboarding_error = None;
                true
            }
            _ => false,
        };
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        return false;
    }
    match key.code {
        KeyCode::Esc if state.onboarding_browser_pending => {
            state.cancel_onboarding_browser_login();
            true
        }
        KeyCode::Esc => {
            state.should_quit = true;
            true
        }
        // Enter signs in with the pasted API key, or with the browser when nothing was pasted.
        KeyCode::Enter if state.onboarding_api_key.trim().is_empty() => {
            state.start_onboarding_browser_login();
            true
        }
        KeyCode::Enter => {
            state.submit_onboarding_api_key();
            true
        }
        KeyCode::Backspace if !state.onboarding_submitting => {
            state.onboarding_api_key.pop();
            state.onboarding_error = None;
            true
        }
        KeyCode::Char('q')
            if state.onboarding_api_key.is_empty() && !state.onboarding_submitting =>
        {
            state.should_quit = true;
            true
        }
        KeyCode::Char('?')
            if state.onboarding_api_key.is_empty() && !state.onboarding_submitting =>
        {
            execute_action_id(state, LinearActionId::OpenHelp);
            true
        }
        _ if !state.onboarding_submitting => {
            if let Some(ch) = printable_text_char(raw_key) {
                state.onboarding_api_key.push(ch);
                state.onboarding_error = None;
                return true;
            }
            false
        }
        _ => false,
    }
}

fn handle_search_bar_key(state: &mut TuiState, key: KeyEvent) -> bool {
    if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c' | 'C'))
    {
        state.close_search();
        return true;
    }
    match key.code {
        KeyCode::Esc => {
            state.close_search();
            state.search_query.clear();
            state.selected_issue_idx = 0;
            state.list_scroll = 0;
            state.clamp_selections();
            true
        }
        KeyCode::Tab => {
            state.toggle_search_mode();
            true
        }
        KeyCode::Up | KeyCode::Down if state.server_search.is_some() => {
            let delta = if key.code == KeyCode::Up { -1 } else { 1 };
            state.move_server_search_selection(delta);
            true
        }
        KeyCode::Enter if state.server_search.is_some() => {
            state.submit_server_search();
            true
        }
        KeyCode::Enter => {
            state.close_search();
            state.clamp_selections();
            true
        }
        KeyCode::Backspace => {
            state.search_text_mut().pop();
            state.selected_issue_idx = 0;
            state.list_scroll = 0;
            state.clamp_selections();
            true
        }
        _ => {
            if let Some(ch) = printable_text_char(key) {
                state.search_text_mut().push(ch);
                state.selected_issue_idx = 0;
                state.list_scroll = 0;
                state.clamp_selections();
                return true;
            }
            false
        }
    }
}

fn handle_ctrl_key(state: &mut TuiState, code: KeyCode) -> bool {
    match code {
        KeyCode::Char('c' | 'C') => {
            state.request_quit();
            true
        }
        KeyCode::Char('k' | 'K') | KeyCode::Char('p' | 'P') => {
            execute_action_id(state, LinearActionId::CommandPalette);
            true
        }
        KeyCode::Char('t' | 'T') => {
            execute_action_id(state, LinearActionId::OpenThemePicker);
            true
        }
        KeyCode::Char('a' | 'A') => {
            execute_action_id(state, LinearActionId::MarkAll);
            true
        }
        KeyCode::Char('d' | 'D') => {
            execute_action_id(state, LinearActionId::HalfPageDown);
            true
        }
        KeyCode::Char('u' | 'U') => {
            execute_action_id(state, LinearActionId::HalfPageUp);
            true
        }
        _ => false,
    }
}

fn handle_alt_key(state: &mut TuiState, code: KeyCode) -> bool {
    match code {
        KeyCode::Char('m' | 'M') => {
            execute_action_id(state, LinearActionId::ToggleMouseCapture);
            true
        }
        KeyCode::Char('p' | 'P') => {
            execute_action_id(state, LinearActionId::PrintIssue);
            true
        }
        _ => false,
    }
}

fn handle_plain_key(state: &mut TuiState, code: KeyCode) -> bool {
    match code {
        KeyCode::Tab => {
            execute_action_id(state, LinearActionId::CycleFocus);
            true
        }
        KeyCode::BackTab => {
            state.zoomed_pane = None;
            state.focus = state.focus.prev();
            true
        }
        KeyCode::Char('j') | KeyCode::Down => {
            move_vertical(state, 1);
            true
        }
        KeyCode::Char('k') | KeyCode::Up => {
            move_vertical(state, -1);
            true
        }
        KeyCode::Char('h') | KeyCode::Left => {
            move_horizontal(state, -1);
            true
        }
        KeyCode::Char('l') | KeyCode::Right => {
            if state.focus == FocusPane::Main && state.view_mode == ViewMode::Board {
                move_horizontal(state, 1);
            } else if code == KeyCode::Char('l') {
                execute_action_id(state, LinearActionId::OpenLabelPicker);
            } else {
                move_horizontal(state, 1);
            }
            true
        }
        KeyCode::Enter => {
            if state.focus == FocusPane::Nav {
                state.focus = FocusPane::Main;
            } else if state.focus == FocusPane::Main {
                state.open_selected_issue();
            }
            true
        }
        KeyCode::Char('G') => {
            jump_bottom(state);
            true
        }
        KeyCode::Char('g') => {
            state.leader = Some(LeaderState::new('g', Instant::now()));
            true
        }
        KeyCode::Char('y') => {
            state.leader = Some(LeaderState::new('y', Instant::now()));
            true
        }
        KeyCode::Delete => {
            execute_action_id(state, LinearActionId::ArchiveIssue);
            true
        }
        KeyCode::Char(key) => match action_for_key(key) {
            Some(action) => {
                execute_action_id(state, action);
                true
            }
            None => false,
        },
        _ => false,
    }
}

/// Single keys bound straight to one registry action.
fn action_for_key(key: char) -> Option<LinearActionId> {
    use LinearActionId as Id;
    Some(match key {
        '1' => Id::ViewList,
        '2' => Id::ViewBoard,
        'J' => Id::PreviewScrollDown,
        'K' => Id::PreviewScrollUp,
        'c' => Id::CreateIssue,
        's' => Id::OpenStatusPicker,
        'p' => Id::OpenPriorityPicker,
        'a' => Id::OpenAssigneePicker,
        'C' => Id::OpenCyclePicker,
        'P' => Id::OpenProjectPicker,
        'm' => Id::OpenCommentComposer,
        'M' => Id::OpenCommentActions,
        'S' => Id::CreateSubIssue,
        'R' => Id::OpenRelationPicker,
        'D' => Id::SetDueDate,
        'E' => Id::SetEstimate,
        'A' => Id::OpenAttachments,
        '+' => Id::ReactToIssue,
        ' ' => Id::ToggleMark,
        'f' => Id::OpenFilter,
        'F' => Id::ResetView,
        'o' => Id::OpenSort,
        'O' => Id::OpenGroup,
        '[' => Id::PrevCycle,
        ']' => Id::NextCycle,
        'u' => Id::PostProjectUpdate,
        'x' => Id::ArchiveIssue,
        'e' => Id::EditExternal,
        'H' => Id::OpenHtmlPreview,
        'v' => Id::OpenImagePreview,
        'r' => Id::SyncWorkspace,
        'z' => Id::ToggleZoom,
        't' => Id::OpenThemePicker,
        '/' => Id::Search,
        '0' => Id::ResetPaneWidths,
        '?' => Id::OpenHelp,
        'q' => Id::Quit,
        _ => return None,
    })
}

fn move_vertical(state: &mut TuiState, delta: isize) {
    match state.focus {
        FocusPane::Nav => {
            let len = state.nav_items.len();
            if len > 0 {
                let next =
                    (state.selected_nav as isize + delta).clamp(0, (len - 1) as isize) as usize;
                if next != state.selected_nav {
                    state.selected_nav = next;
                    state.selected_issue_idx = 0;
                    state.list_scroll = 0;
                    state.board_row = 0;
                    state.detail_scroll = 0;
                    state.clamp_selections();
                }
            }
        }
        FocusPane::Main => match state.view_mode {
            ViewMode::List => {
                let len = state.visible_issues().len();
                if len > 0 {
                    let next = (state.selected_issue_idx as isize + delta)
                        .clamp(0, (len - 1) as isize) as usize;
                    if next != state.selected_issue_idx {
                        state.selected_issue_idx = next;
                        state.detail_scroll = 0;
                    }
                }
            }
            ViewMode::Board => {
                let cols = state.board_columns();
                if let Some(col) = cols.get(state.board_col) {
                    if !col.issues.is_empty() {
                        let next = (state.board_row as isize + delta)
                            .clamp(0, (col.issues.len() - 1) as isize)
                            as usize;
                        if next != state.board_row {
                            state.board_row = next;
                            state.detail_scroll = 0;
                        }
                    }
                }
            }
        },
        FocusPane::Detail => {
            if delta > 0 {
                state.detail_scroll = state
                    .detail_scroll
                    .saturating_add(delta as usize)
                    .min(state.detail_max_scroll);
            } else {
                state.detail_scroll = state.detail_scroll.saturating_sub(delta.unsigned_abs());
            }
        }
    }
}

fn move_horizontal(state: &mut TuiState, delta: isize) {
    if state.focus == FocusPane::Main && state.view_mode == ViewMode::Board {
        let cols = state.board_columns();
        if !cols.is_empty() {
            let next =
                (state.board_col as isize + delta).clamp(0, (cols.len() - 1) as isize) as usize;
            if next != state.board_col {
                state.board_col = next;
                let max_r = cols[next].issues.len().saturating_sub(1);
                state.board_row = state.board_row.min(max_r);
                state.detail_scroll = 0;
            }
        }
        return;
    }
    if delta < 0 {
        state.focus = state.focus.prev();
    } else if delta > 0 {
        state.focus = state.focus.next();
    }
}

fn jump_bottom(state: &mut TuiState) {
    match state.focus {
        FocusPane::Nav => {
            state.selected_nav = state.nav_items.len().saturating_sub(1);
            state.selected_issue_idx = 0;
            state.clamp_selections();
        }
        FocusPane::Main => match state.view_mode {
            ViewMode::List => {
                let len = state.visible_issues().len();
                state.selected_issue_idx = len.saturating_sub(1);
                state.detail_scroll = 0;
            }
            ViewMode::Board => {
                let cols = state.board_columns();
                if let Some(col) = cols.get(state.board_col) {
                    state.board_row = col.issues.len().saturating_sub(1);
                    state.detail_scroll = 0;
                }
            }
        },
        FocusPane::Detail => state.detail_scroll = state.detail_max_scroll,
    }
}
