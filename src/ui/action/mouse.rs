//! Mouse dispatch with strict priority order:
//! `Overlay > PaneDividerDrag > ScrollbarDrag > item_drag > DragSelectionState`,
//! plus scroll-aware `Alt+Drag` text selection anywhere (held until `y` / `Ctrl+C` copies it),
//! right-click `ContextMenuState`, hover tracking, and wheel scrolling.

use bitefoundry_tui_chrome::{ContextMenuItem, ContextMenuState};
use bitefoundry_tui_mouse::ClickKind;
use ratatui::{
    crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::{Position, Rect},
};

use crate::ui::{
    action::{
        drag_drop::{arm_item_drag, handle_item_drag_move, handle_item_drag_up},
        execute_action_id,
        keyboard::LINEAR_API_SETTINGS_URL,
        overlays::{activate_overlay_item, apply_theme_picker_outcome, execute_archive_confirmed},
    },
    hitmap::{ButtonId, DividerId, HitTarget, ScrollbarId},
    registry::LinearActionId,
    state::{ContextAction, FocusPane, OverlayState, TuiState, UiEffect, ViewMode},
};

/// Processes a single terminal [`MouseEvent`] and returns `true` when the UI should repaint.
pub fn handle_mouse_event(state: &mut TuiState, mouse: MouseEvent) -> bool {
    let col = mouse.column;
    let row = mouse.row;
    match mouse.kind {
        MouseEventKind::Moved => handle_hover_move(state, col, row),
        MouseEventKind::Down(MouseButton::Left) => {
            handle_left_down(state, col, row, mouse.modifiers)
        }
        MouseEventKind::Drag(MouseButton::Left) => handle_left_drag(state, col, row),
        MouseEventKind::Up(MouseButton::Left) => handle_left_up(state, col, row),
        MouseEventKind::Down(MouseButton::Right) => handle_right_click(state, col, row),
        MouseEventKind::ScrollUp => handle_wheel(state, col, row, -3),
        MouseEventKind::ScrollDown => handle_wheel(state, col, row, 3),
        _ => false,
    }
}

/// Repaints only when the pointer reaches another hover target: rows, buttons and theme
/// rows light up whole, so moving inside one changes nothing on screen.
fn handle_hover_move(state: &mut TuiState, col: u16, row: u16) -> bool {
    if let OverlayState::ThemePicker {
        ref layout,
        ref mut hover,
        ..
    } = state.overlay
    {
        let next = layout.row_at(col, row);
        let changed = *hover != next;
        *hover = next;
        state.hover.set_coords(col, row);
        return changed;
    }
    state
        .hover
        .set_pos_changed_target(Some((col, row)), &state.hitmap)
}

fn handle_left_down(state: &mut TuiState, col: u16, row: u16, mods: KeyModifiers) -> bool {
    // Priority 1: Active modal overlay
    if state.overlay.is_open() {
        return handle_overlay_click(state, col, row);
    }

    let pos = Position::new(col, row);
    let click_kind = state.clicks.record(pos);
    let hit = state.hitmap.hit(col, row);
    // Any click drops a held text selection; a press inside a selectable pane starts a new one.
    state.drag_selection.clear();

    // Alt+Drag anywhere forces buffer text selection (bypassing divider/scrollbar/item_drag).
    if mods.contains(KeyModifiers::ALT) {
        state.item_drag.cancel();
        if let Some(pane) = selection_pane_at(state, col, row) {
            let scroll = pane_scroll(state, pane);
            state.drag_selection.on_down_at(pane, pos, scroll);
            return true;
        }
        return false;
    }

    // Priority 2: Pane divider resize drag
    if let Some(HitTarget::PaneDivider(div_id)) = hit {
        let initial = match div_id {
            DividerId::NavRail => state.last_nav_width,
            DividerId::DetailPane => state.last_detail_width,
        };
        state.divider_drag.start(div_id, col, initial);
        state.item_drag.cancel();
        return true;
    }

    // Priority 3: Scrollbar track/thumb drag
    if let Some(HitTarget::Scrollbar(sb_id)) = hit {
        if let Some(&geom) = state.scrollbar_geoms.get(&sb_id) {
            state.item_drag.cancel();
            if let Some(next_off) = state.scrollbar_drag.handle_click(sb_id, geom, row) {
                apply_scrollbar_offset(state, sb_id, next_off);
            }
            return true;
        }
    }

    // Normal click handling + Priority 4 (item_drag) vs Priority 5 (DragSelectionState)
    let Some(target) = hit else {
        return false;
    };
    if target == HitTarget::NavPane {
        return false;
    }
    if !matches!(target, HitTarget::SearchBar) {
        state.close_search();
    }

    match target {
        HitTarget::Tab(idx) => {
            state.set_view_layout(if idx == 1 {
                ViewMode::Board
            } else {
                ViewMode::List
            });
        }
        HitTarget::MyIssuesTab(idx) => state.select_my_issues_tab(idx),
        HitTarget::Button(btn) => handle_button_click(state, btn),
        HitTarget::NavRow(idx) => {
            state.focus = FocusPane::Nav;
            state.select_nav_row(idx);
            state.activate_favorite();
        }
        HitTarget::ListRow(idx) => {
            state.focus = FocusPane::Main;
            state.selected_issue_idx = idx;
            state.detail_scroll = 0;
            if mods.contains(KeyModifiers::CONTROL) {
                state.toggle_mark(false);
            } else if click_kind == ClickKind::Double {
                state.open_selected_issue();
            } else {
                let _ = arm_item_drag(&target, col, row, state);
            }
        }
        HitTarget::InboxRow(idx) => {
            state.focus = FocusPane::Main;
            state.selected_notification = idx;
            state.detail_scroll = 0;
            if click_kind == ClickKind::Double {
                state.open_selected_notification();
            }
        }
        HitTarget::CatalogRow(idx) => {
            state.focus = FocusPane::Main;
            state.select_catalog_row(idx);
            if click_kind == ClickKind::Double {
                state.open_selected_catalog_row();
            }
        }
        HitTarget::BoardCard { col: c, row: r } => {
            state.focus = FocusPane::Main;
            state.board_col = c;
            state.board_row = r;
            state.detail_scroll = 0;
            if mods.contains(KeyModifiers::CONTROL) {
                state.toggle_mark(false);
            } else if click_kind == ClickKind::Double {
                state.open_selected_issue();
            } else {
                let _ = arm_item_drag(&target, col, row, state);
            }
        }
        HitTarget::BoardColumn(c) => {
            state.focus = FocusPane::Main;
            state.board_col = c;
            state.clamp_selections();
        }
        HitTarget::DetailPane => {
            state.focus = FocusPane::Detail;
            if let Some(pane) = state.detail_rect {
                let scroll = pane_scroll(state, pane);
                state.drag_selection.on_down_at(pane, pos, scroll);
            }
        }
        HitTarget::DetailSubIssue(idx) => {
            let subs = state.selected_issue_detail().map(|d| d.sub_issues);
            if let Some(sub) = subs.as_ref().and_then(|s| s.get(idx)) {
                state.select_issue(&sub.id);
            }
        }
        HitTarget::DetailProjectLink(idx) => state.click_project_link(idx),
        HitTarget::DetailAttachment(idx) => {
            let attachments = state.selected_issue_detail().map(|d| d.attachments);
            if let Some(att) = attachments.as_ref().and_then(|a| a.get(idx)) {
                state.push_effect(UiEffect::OpenUrl(att.url.clone()));
            }
        }
        HitTarget::FilterBar => state.open_filter_picker(),
        HitTarget::SearchBar => {
            state.search_active = true;
            state.focus = FocusPane::Main;
        }
        _ => {}
    }
    true
}

fn handle_left_drag(state: &mut TuiState, col: u16, row: u16) -> bool {
    if state.overlay.is_open() {
        return false;
    }
    // Priority 2: Pane divider drag
    if let Some(div_id) = state.divider_drag.active_id() {
        match div_id {
            DividerId::NavRail => {
                let max_w = (state.term_width / 3).max(16);
                if let Some(w) = state.divider_drag.update(col, 16, max_w) {
                    state.nav_width_override = Some(w);
                }
            }
            DividerId::DetailPane => {
                let max_w = (state.term_width * 60 / 100).max(24);
                if let Some(w) = state.divider_drag.update_reversed(col, 24, max_w) {
                    state.detail_width_override = Some(w);
                }
            }
        }
        return true;
    }

    // Priority 3: Scrollbar drag
    if let Some(sb_id) = state.scrollbar_drag.active_id() {
        if let Some(offset) = state.scrollbar_drag.update(row) {
            apply_scrollbar_offset(state, sb_id, offset);
        }
        return true;
    }

    // Priority 4: Item drag-and-drop
    if handle_item_drag_move(col, row, state) {
        return true;
    }

    // Priority 5: Buffer text selection; dragging past the pane's edge scrolls it.
    let Some(pane) = state.drag_selection.pane() else {
        return false;
    };
    let pos = Position::new(col, row);
    let selecting = state
        .drag_selection
        .on_drag_at(pos, pane_scroll(state, pane));
    let delta = state.drag_selection.edge_scroll_delta(row);
    if let Some(id) = pane_scrollbar(state, pane).filter(|_| delta != 0) {
        wheel_scrollbar(state, id, scroll_of(state, id), delta);
        state.drag_selection.on_drag_at(pos, scroll_of(state, id));
    }
    selecting
}

fn handle_left_up(state: &mut TuiState, col: u16, row: u16) -> bool {
    if state.overlay.is_open() {
        return false;
    }
    if let Some(div_id) = state.divider_drag.active_id() {
        if let Some(w) = state.divider_drag.end() {
            match div_id {
                DividerId::NavRail => state.nav_width_override = Some(w),
                DividerId::DetailPane => state.detail_width_override = Some(w),
            }
        }
        return true;
    }
    if state.scrollbar_drag.end().is_some() {
        return true;
    }
    if handle_item_drag_up(col, row, state) {
        return true;
    }
    // The selection stays highlighted until `y` / `Ctrl+C` copies it or `Esc` drops it.
    let scroll = selection_scroll(state);
    state
        .drag_selection
        .on_up_at(Position::new(col, row), scroll)
}

fn handle_right_click(state: &mut TuiState, col: u16, row: u16) -> bool {
    if state.item_drag.is_engaged() {
        state.item_drag.cancel();
        state.toast_info("Drag cancelled");
        return true;
    }
    if state.overlay.is_open() {
        state.close_overlay();
        return true;
    }
    if !state.authenticated && !state.demo_mode {
        return false;
    }
    if let Some(target) = state.hitmap.hit(col, row) {
        match target {
            HitTarget::ListRow(idx) => {
                state.focus = FocusPane::Main;
                state.selected_issue_idx = idx;
            }
            HitTarget::InboxRow(idx) => {
                state.focus = FocusPane::Main;
                state.selected_notification = idx;
            }
            HitTarget::CatalogRow(idx) => {
                state.focus = FocusPane::Main;
                state.select_catalog_row(idx);
            }
            HitTarget::BoardCard { col: c, row: r } => {
                state.focus = FocusPane::Main;
                state.board_col = c;
                state.board_row = r;
            }
            _ => {}
        }
    }
    open_context_menu_at(state, (col, row));
    true
}

fn open_context_menu_at(state: &mut TuiState, anchor: (u16, u16)) {
    let (title, pairs) = if let Some(issue) = state.selected_issue() {
        let id_str = issue.identifier.clone();
        let url_str = issue.url.clone().unwrap_or_default();
        (
            format!("Issue · {id_str}"),
            vec![
                (
                    ContextMenuItem::new("Change status", Some("s")),
                    ContextAction::Action(LinearActionId::OpenStatusPicker),
                ),
                (
                    ContextMenuItem::new("Set priority", Some("p")),
                    ContextAction::Action(LinearActionId::OpenPriorityPicker),
                ),
                (
                    ContextMenuItem::new("Assign issue", Some("a")),
                    ContextAction::Action(LinearActionId::OpenAssigneePicker),
                ),
                (
                    ContextMenuItem::new("Move to Cycle", Some("C")),
                    ContextAction::Action(LinearActionId::OpenCyclePicker),
                ),
                (
                    ContextMenuItem::new("Move to Project", Some("P")),
                    ContextAction::Action(LinearActionId::OpenProjectPicker),
                ),
                (
                    ContextMenuItem::new("Add comment", Some("m")),
                    ContextAction::Action(LinearActionId::OpenCommentComposer),
                ),
                (
                    ContextMenuItem::new("Copy identifier", Some("yi")),
                    ContextAction::CopyText {
                        label: "Identifier",
                        value: id_str,
                    },
                ),
                (
                    ContextMenuItem::new("Copy URL", Some("yu")),
                    ContextAction::CopyText {
                        label: "URL",
                        value: url_str,
                    },
                ),
                (
                    ContextMenuItem::new("Archive issue", Some("x")),
                    ContextAction::Action(LinearActionId::ArchiveIssue),
                ),
            ],
        )
    } else {
        (
            "Linear Actions".to_string(),
            vec![
                (
                    ContextMenuItem::new("New issue", Some("c")),
                    ContextAction::Action(LinearActionId::CreateIssue),
                ),
                (
                    ContextMenuItem::new("Command Palette", Some("^K")),
                    ContextAction::Action(LinearActionId::CommandPalette),
                ),
                (
                    ContextMenuItem::new("Theme Picker", Some("t")),
                    ContextAction::Action(LinearActionId::OpenThemePicker),
                ),
                (
                    ContextMenuItem::new("Sync workspace", Some("r")),
                    ContextAction::Action(LinearActionId::SyncWorkspace),
                ),
            ],
        )
    };
    let (items, actions): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
    let menu = ContextMenuState::new(title, anchor, items);
    state.open_overlay(OverlayState::ContextMenu {
        state: menu,
        actions,
    });
}

fn handle_overlay_click(state: &mut TuiState, col: u16, row: u16) -> bool {
    // Handle ThemePicker row clicks directly via ThemePickerLayout
    if let OverlayState::ThemePicker {
        state: ref mut picker,
        ref layout,
        ..
    } = state.overlay
    {
        if let Some(filtered_idx) = layout.row_at(col, row) {
            if let Some(entry) = picker.select_filtered(filtered_idx) {
                let id = entry.id.clone();
                let outcome = bitefoundry_theme::ThemePickerOutcome::Confirmed(id);
                let keep = apply_theme_picker_outcome(state, outcome);
                if !keep {
                    state.close_overlay();
                }
                return true;
            }
        }
        if !layout.is_in_modal(col, row) {
            let revert = picker.original_theme_id().to_string();
            let _ = apply_theme_picker_outcome(
                state,
                bitefoundry_theme::ThemePickerOutcome::Cancelled { revert_to: revert },
            );
            state.close_overlay();
            return true;
        }
        return true;
    }

    let hit = state.hitmap.hit(col, row);
    match hit {
        Some(HitTarget::OverlayBackdrop) => {
            state.close_overlay();
            true
        }
        Some(HitTarget::OverlayItem(idx)) => {
            activate_overlay_item(state, idx);
            true
        }
        Some(HitTarget::Button(ButtonId::ConfirmOk)) => {
            let cur = std::mem::take(&mut state.overlay);
            match cur {
                OverlayState::ConfirmArchive {
                    issue_id,
                    identifier,
                    ..
                } => execute_archive_confirmed(state, &issue_id, &identifier),
                OverlayState::ConfirmDeleteView { view_id, .. } => state.delete_view(view_id),
                OverlayState::ConfirmCatalogDelete { target, .. } => {
                    state.apply_catalog_delete(&target)
                }
                OverlayState::ConfirmDeleteIssue { issue_id, .. } => {
                    state.delete_issue_confirmed(&issue_id);
                }
                OverlayState::ConfirmDeleteComment {
                    issue_id,
                    comment_id,
                    ..
                } => state.delete_comment_confirmed(&issue_id, &comment_id),
                OverlayState::ConfirmQuit { .. } => state.begin_quit(),
                other => state.overlay = other,
            }
            true
        }
        Some(HitTarget::Button(ButtonId::ConfirmCancel)) => {
            state.close_overlay();
            true
        }
        _ => true,
    }
}

fn handle_button_click(state: &mut TuiState, btn: ButtonId) {
    match btn {
        ButtonId::SignInWithBrowser => state.start_onboarding_browser_login(),
        ButtonId::SubmitSignIn => state.submit_onboarding_api_key(),
        ButtonId::OpenApiKeySettings => {
            state.push_effect(UiEffect::OpenUrl(LINEAR_API_SETTINGS_URL.to_string()));
        }
        ButtonId::CreateIssue if state.authenticated || state.demo_mode => {
            if !state.catalog_shortcut(ratatui::crossterm::event::KeyCode::Char('c')) {
                execute_action_id(state, LinearActionId::CreateIssue);
            }
        }
        ButtonId::CommandPalette if state.authenticated || state.demo_mode => {
            execute_action_id(state, LinearActionId::CommandPalette);
        }
        ButtonId::ThemePicker => execute_action_id(state, LinearActionId::OpenThemePicker),
        ButtonId::Help => execute_action_id(state, LinearActionId::OpenHelp),
        ButtonId::Sync if state.authenticated || state.demo_mode => {
            execute_action_id(state, LinearActionId::SyncWorkspace);
        }
        ButtonId::Quit => state.request_quit(),
        ButtonId::Action(id) => execute_action_id(state, id),
        ButtonId::CreateIssue
        | ButtonId::CommandPalette
        | ButtonId::Sync
        | ButtonId::ConfirmOk
        | ButtonId::ConfirmCancel => {}
    }
}

fn handle_wheel(state: &mut TuiState, col: u16, row: u16, delta: isize) -> bool {
    if let OverlayState::Help { ref mut scroll } = state.overlay {
        if delta > 0 {
            *scroll = scroll.saturating_add(delta as usize);
        } else {
            *scroll = scroll.saturating_sub(delta.unsigned_abs());
        }
        return true;
    }
    if state.overlay.is_open() {
        return false;
    }
    match state.hitmap.hit(col, row) {
        Some(
            HitTarget::DetailPane
            | HitTarget::DetailSubIssue(_)
            | HitTarget::DetailAttachment(_)
            | HitTarget::DetailProjectLink(_)
            | HitTarget::Scrollbar(ScrollbarId::Detail),
        ) => {
            apply_scrollbar_offset(
                state,
                ScrollbarId::Detail,
                state.detail_scroll.saturating_add_signed(delta),
            );
            true
        }
        Some(
            HitTarget::NavPane | HitTarget::NavRow(_) | HitTarget::Scrollbar(ScrollbarId::Nav),
        ) => {
            wheel_scrollbar(state, ScrollbarId::Nav, state.nav_scroll, delta);
            true
        }
        Some(HitTarget::Scrollbar(ScrollbarId::List)) => {
            wheel_scrollbar(state, ScrollbarId::List, state.list_scroll, delta);
            true
        }
        _ => {
            state.drag_selection.clear();
            if state.inbox_active() {
                state.move_notification_selection(delta.signum());
            } else if state.active_catalog().is_some() {
                state.move_catalog_selection(delta.signum());
            } else if state.view_mode == ViewMode::List {
                let max_i = state.visible_issues().len().saturating_sub(1) as isize;
                state.selected_issue_idx =
                    (state.selected_issue_idx as isize + delta.signum()).clamp(0, max_i) as usize;
                state.detail_scroll = 0;
            } else {
                let cols = state.board_columns();
                if let Some(c) = cols.get(state.board_col) {
                    let max_r = c.issues.len().saturating_sub(1) as isize;
                    state.board_row =
                        (state.board_row as isize + delta.signum()).clamp(0, max_r) as usize;
                    state.detail_scroll = 0;
                }
            }
            true
        }
    }
}

fn wheel_scrollbar(state: &mut TuiState, id: ScrollbarId, offset: usize, delta: isize) {
    if let Some(geom) = state.scrollbar_geoms.get(&id) {
        let next = offset.saturating_add_signed(delta).min(geom.max_scroll());
        apply_scrollbar_offset(state, id, next);
    }
}

fn apply_scrollbar_offset(state: &mut TuiState, id: ScrollbarId, offset: usize) {
    match id {
        ScrollbarId::Nav => {
            state.nav_scroll = offset;
            state.nav_follow_selection = false;
        }
        ScrollbarId::List => {
            state.list_scroll = offset;
            state.list_follow_selection = false;
        }
        ScrollbarId::Detail => state.detail_scroll = offset.min(state.detail_max_scroll),
    }
}

/// The scrollbar inside `pane`; its offset is the pane's first visible line.
fn pane_scrollbar(state: &TuiState, pane: Rect) -> Option<ScrollbarId> {
    let mut bars = state.scrollbar_geoms.iter();
    bars.find(|(_, geom)| pane.contains(geom.track.as_position()))
        .map(|(&id, _)| id)
}

const fn scroll_of(state: &TuiState, id: ScrollbarId) -> usize {
    match id {
        ScrollbarId::Nav => state.nav_scroll,
        ScrollbarId::List => state.list_scroll,
        ScrollbarId::Detail => state.detail_scroll,
    }
}

fn pane_scroll(state: &TuiState, pane: Rect) -> usize {
    pane_scrollbar(state, pane).map_or(0, |id| scroll_of(state, id))
}

/// Scroll offset of the pane holding the text selection (a pane without a scrollbar is at 0).
pub(crate) fn selection_scroll(state: &TuiState) -> usize {
    state
        .drag_selection
        .pane()
        .map_or(0, |pane| pane_scroll(state, pane))
}

fn selection_pane_at(state: &TuiState, col: u16, row: u16) -> Option<Rect> {
    let pos = Position::new(col, row);
    state.pane_rects.iter().find(|r| r.contains(pos)).copied()
}
