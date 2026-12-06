//! Deterministic `insta` TUI snapshots + Day-1 Drag-and-Drop, text selection,
//! 0% idle CPU, and `SafeCursorBackend` resilience verification tests.

use std::io;
use std::time::Instant;

use bitefoundry_tui_chrome::{FramePacer, SafeCursorBackend};
use bitefoundry_tui_mouse::DropPosition;
use ratatui::{
    backend::{Backend, ClearType, TestBackend, WindowSize},
    buffer::Buffer,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::{Position, Size},
    style::Modifier,
    Terminal,
};

use linear_cli::{
    models::WorkflowStateType,
    tui::runner::compute_loop_deadline,
    ui::{
        action::{handle_key_event, handle_mouse_event},
        hitmap::{ButtonId, HitTarget},
        registry::LinearActionId,
        render,
        state::{FocusPane, LinearDropTarget, NavItem, OverlayState, TuiState, UiEffect, ViewMode},
    },
};

#[path = "tui_snapshots/drag_drop.rs"]
mod drag_drop;
#[path = "tui_snapshots/polish.rs"]
mod polish;

fn demo_state() -> TuiState {
    let mut state = TuiState::new_demo("linear-dark", false, false);
    state.icons = bitefoundry_tui_chrome::IconSet::unicode();
    state
}

fn draw_to_buffer(state: &mut TuiState, width: u16, height: u16) -> Buffer {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("create test terminal");
    terminal
        .draw(|frame| render(frame, state))
        .expect("draw frame");
    terminal.backend().buffer().clone()
}

fn buffer_to_text(buf: &Buffer) -> String {
    let area = buf.area;
    let mut out = String::new();
    for y in area.y..area.bottom() {
        let mut line = String::new();
        for x in area.x..area.right() {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        if y + 1 < area.bottom() {
            out.push('\n');
        }
    }
    out
}

fn press_key(state: &mut TuiState, code: KeyCode, mods: KeyModifiers) {
    let _ = handle_key_event(state, KeyEvent::new(code, mods));
}

fn mouse_ev(kind: MouseEventKind, col: u16, row: u16, mods: KeyModifiers) -> MouseEvent {
    MouseEvent {
        kind,
        column: col,
        row,
        modifiers: mods,
    }
}

// ============================================================================
// Deterministic `insta` TUI Snapshots (Pure LF)
// ============================================================================

#[test]
fn snapshot_01_list_view_120x36() {
    let mut state = demo_state();
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("01_list_view_120x36", buffer_to_text(&buf));
}

#[test]
fn no_nerd_fonts_renders_ascii_demo_list_help_and_create_issue() {
    let mut state = TuiState::new_demo("linear-dark", false, true);
    for key in [None, Some('?'), Some('c')] {
        if let Some(key) = key {
            press_key(&mut state, KeyCode::Char(key), KeyModifiers::NONE);
        }
        for (width, height) in [(120, 36), (80, 24)] {
            let buf = draw_to_buffer(&mut state, width, height);
            let screen = buffer_to_text(&buf);
            assert!(
                buf.content.iter().all(|cell| cell.symbol().is_ascii()),
                "{screen}"
            );
            assert!(screen.contains(match key {
                Some('?') => "Linear TUI Help",
                Some('c') => "New Linear Issue",
                _ => "All Issues",
            }));
        }
        press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    }
}

#[test]
fn snapshot_02_kanban_board_140x36() {
    let mut state = demo_state();
    press_key(&mut state, KeyCode::Char('2'), KeyModifiers::NONE);
    assert_eq!(state.view_mode, ViewMode::Board);
    let buf = draw_to_buffer(&mut state, 140, 36);
    insta::assert_snapshot!("02_kanban_board_140x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_03_detail_zoom_120x36() {
    let mut state = demo_state();
    state.focus = FocusPane::Detail;
    press_key(&mut state, KeyCode::Char('z'), KeyModifiers::NONE);
    assert_eq!(state.zoomed_pane, Some(FocusPane::Detail));
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("03_detail_zoom_120x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_04_triage_view_120x36() {
    let mut state = demo_state();
    state.jump_to_nav(|n| matches!(n, NavItem::Triage));
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("04_triage_view_120x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_05_command_palette_120x36() {
    let mut state = demo_state();
    press_key(&mut state, KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert!(matches!(state.overlay, OverlayState::CommandPalette { .. }));
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("05_command_palette_120x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_06_status_picker_120x36() {
    let mut state = demo_state();
    press_key(&mut state, KeyCode::Char('s'), KeyModifiers::NONE);
    assert!(matches!(state.overlay, OverlayState::ListPicker { .. }));
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("06_status_picker_120x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_07_create_issue_modal_120x36() {
    let mut state = demo_state();
    press_key(&mut state, KeyCode::Char('c'), KeyModifiers::NONE);
    for ch in "Fix Relay cursor timeout".chars() {
        press_key(&mut state, KeyCode::Char(ch), KeyModifiers::NONE);
    }
    assert!(matches!(state.overlay, OverlayState::CreateIssue(_)));
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("07_create_issue_modal_120x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_08_help_modal_120x36() {
    let mut state = demo_state();
    press_key(&mut state, KeyCode::Char('?'), KeyModifiers::NONE);
    assert!(matches!(state.overlay, OverlayState::Help { .. }));
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("08_help_modal_120x36", buffer_to_text(&buf));
}

#[test]
fn help_modal_60x20() {
    let mut state = demo_state();
    press_key(&mut state, KeyCode::Char('?'), KeyModifiers::NONE);
    let screen = buffer_to_text(&draw_to_buffer(&mut state, 60, 20));
    assert!(screen.contains("Prev tab (My Issues) / cycle"));
    assert!(screen.contains("Switch to Kanban Board view"));
    insta::assert_snapshot!("help_modal_60x20", screen);
}

#[test]
fn snapshot_09_theme_picker_120x36() {
    let mut state = demo_state();
    press_key(&mut state, KeyCode::Char('t'), KeyModifiers::NONE);
    assert!(matches!(state.overlay, OverlayState::ThemePicker { .. }));
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("09_theme_picker_120x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_10_archive_confirm_modal_120x36() {
    let mut state = demo_state();
    press_key(&mut state, KeyCode::Char('x'), KeyModifiers::NONE);
    assert!(matches!(state.overlay, OverlayState::ConfirmArchive { .. }));
    let buf = draw_to_buffer(&mut state, 120, 36);
    insta::assert_snapshot!("10_archive_confirm_modal_120x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_11_kanban_drag_drop_overlay_140x36() {
    let mut state = demo_state();
    state.view_mode = ViewMode::Board;
    // First draw builds hitmap with BoardCard and BoardColumn regions
    let _ = draw_to_buffer(&mut state, 140, 36);

    let card_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::BoardCard { col: 1, row: 0 })
        .expect("Todo col card 0 rect");
    let dst_col_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::BoardColumn(2))
        .expect("In Progress column rect");

    let start_x = card_rect.x + 2;
    let start_y = card_rect.y + 1;
    let drag_x = dst_col_rect.x + 4;
    let drag_y = dst_col_rect.y + 4;

    let _ = handle_mouse_event(
        &mut state,
        mouse_ev(
            MouseEventKind::Down(MouseButton::Left),
            start_x,
            start_y,
            KeyModifiers::NONE,
        ),
    );
    let _ = handle_mouse_event(
        &mut state,
        mouse_ev(
            MouseEventKind::Drag(MouseButton::Left),
            drag_x,
            drag_y,
            KeyModifiers::NONE,
        ),
    );
    assert!(state.item_drag.is_active(), "drag ghost should be active");
    let buf = draw_to_buffer(&mut state, 140, 36);
    insta::assert_snapshot!("11_kanban_drag_drop_overlay_140x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_12_narrow_responsive_80x24() {
    let mut state = demo_state();
    let buf = draw_to_buffer(&mut state, 80, 24);
    insta::assert_snapshot!("12_narrow_responsive_80x24", buffer_to_text(&buf));
}

// ============================================================================
// Behavioral Tests: Day-1 DnD, Rollback, Esc Cancel, Text Selection, Idle CPU, SafeCursorBackend
// ============================================================================

#[test]
fn kanban_card_drag_drop_updates_optimistically_and_rolls_back_on_error() {
    let mut state = demo_state();
    state.view_mode = ViewMode::Board;
    let _ = draw_to_buffer(&mut state, 140, 36);

    let cols_before = state.board_columns();
    let moved_issue = cols_before[1].issues[0].clone(); // First card in Todo column
    let orig_state_id = moved_issue.state_id.clone();

    let card_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::BoardCard { col: 1, row: 0 })
        .expect("card rect");
    let dst_col_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::BoardColumn(2))
        .expect("In Progress col rect");

    let _ = handle_mouse_event(
        &mut state,
        mouse_ev(
            MouseEventKind::Down(MouseButton::Left),
            card_rect.x + 2,
            card_rect.y + 1,
            KeyModifiers::NONE,
        ),
    );
    let _ = handle_mouse_event(
        &mut state,
        mouse_ev(
            MouseEventKind::Drag(MouseButton::Left),
            dst_col_rect.x + 4,
            dst_col_rect.y + 3,
            KeyModifiers::NONE,
        ),
    );
    assert!(state.item_drag.is_active());
    let fb = state.item_drag.active_feedback().expect("drop feedback");
    assert!(fb.valid);
    assert!(matches!(
        fb.position,
        DropPosition::Into(LinearDropTarget::BoardColumn { col_idx: 2, .. })
    ));

    // Drop onto In Progress column -> 0ms optimistic update + UiEffect::UpdateIssue
    let _ = handle_mouse_event(
        &mut state,
        mouse_ev(
            MouseEventKind::Up(MouseButton::Left),
            dst_col_rect.x + 4,
            dst_col_rect.y + 3,
            KeyModifiers::NONE,
        ),
    );
    assert!(!state.item_drag.is_engaged());

    let updated = state
        .issues
        .iter()
        .find(|i| i.id == moved_issue.id)
        .expect("issue present");
    assert_eq!(updated.state_type, WorkflowStateType::Started);
    assert_ne!(updated.state_id, orig_state_id);

    let effects = state.take_effects();
    let prev_snap = effects
        .into_iter()
        .find_map(|e| match e {
            UiEffect::UpdateIssue { prev_snapshot, .. } => Some(*prev_snapshot),
            _ => None,
        })
        .expect("expected UiEffect::UpdateIssue");

    // Simulate GraphQL error rollback
    state.rollback_issue(prev_snap, "429 rate limited");
    let rolled = state
        .issues
        .iter()
        .find(|i| i.id == moved_issue.id)
        .expect("issue still present");
    assert_eq!(rolled.state_id, orig_state_id);
}

/// Presses at `from`, drags to `to` and releases there, rendering between events like the
/// event loop does.
fn drag_select(state: &mut TuiState, mods: KeyModifiers, from: (u16, u16), to: (u16, u16)) {
    let ev = |kind, (col, row): (u16, u16)| mouse_ev(kind, col, row, mods);
    let _ = handle_mouse_event(state, ev(MouseEventKind::Down(MouseButton::Left), from));
    let _ = draw_to_buffer(state, 120, 36);
    let _ = handle_mouse_event(state, ev(MouseEventKind::Drag(MouseButton::Left), to));
    let _ = draw_to_buffer(state, 120, 36);
    let _ = handle_mouse_event(state, ev(MouseEventKind::Up(MouseButton::Left), to));
}

fn copied_text(state: &mut TuiState) -> Option<String> {
    let effects = state.take_effects();
    assert_eq!(
        effects
            .iter()
            .any(|e| matches!(e, UiEffect::EmitOsc52(seq) if seq.contains("52;c;"))),
        effects
            .iter()
            .any(|e| matches!(e, UiEffect::CopyClipboard(_))),
        "clipboard and OSC 52 copy go together"
    );
    effects.into_iter().find_map(|e| match e {
        UiEffect::CopyClipboard(text) => Some(text),
        _ => None,
    })
}

#[test]
fn drag_selection_stays_highlighted_until_y_or_ctrl_c_copies_it() {
    let mut state = demo_state();
    let _ = draw_to_buffer(&mut state, 120, 36);

    // 1. A plain drag inside the Detail pane holds the selection on release, copying nothing.
    let detail = state.detail_rect.expect("detail rect");
    drag_select(
        &mut state,
        KeyModifiers::NONE,
        (detail.x + 1, detail.y),
        (detail.x + 14, detail.y),
    );
    assert!(state.drag_selection.has_selection());
    assert_eq!(copied_text(&mut state), None, "no copy on mouse-up");
    let buf = draw_to_buffer(&mut state, 120, 36);
    let cell = &buf[(detail.x + 5, detail.y)];
    assert!(cell.modifier.contains(Modifier::REVERSED), "held highlight");

    // `y` copies it (instead of starting the yank leader) and drops it.
    press_key(&mut state, KeyCode::Char('y'), KeyModifiers::NONE);
    let text = copied_text(&mut state).expect("y copies the selection");
    assert!(!text.is_empty());
    assert!(state.leader.is_none());
    assert!(!state.drag_selection.has_selection());
    assert!(state
        .toasts
        .visible()
        .iter()
        .any(|t| t.message.starts_with("Copied selection")));

    // 2. Alt+Drag over a draggable ListRow bypasses item_drag; `Ctrl+C` copies without quitting.
    let row0 = state
        .hitmap
        .find_rect(|t| *t == HitTarget::ListRow(0))
        .expect("list row 0");
    drag_select(
        &mut state,
        KeyModifiers::ALT,
        (row0.x + 2, row0.y),
        (row0.x + 14, row0.y),
    );
    assert!(!state.item_drag.is_engaged());
    assert!(state.drag_selection.has_selection());
    press_key(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(copied_text(&mut state).is_some_and(|t| !t.is_empty()));
    assert!(!state.should_quit && !state.quitting);
    assert!(!state.overlay.is_open());
}

#[test]
fn esc_a_new_click_or_switching_issue_drops_a_held_selection() {
    let mut state = demo_state();
    let _ = draw_to_buffer(&mut state, 120, 36);
    let detail = state.detail_rect.expect("detail rect");
    let select = |state: &mut TuiState| {
        drag_select(
            state,
            KeyModifiers::NONE,
            (detail.x + 1, detail.y),
            (detail.x + 14, detail.y + 1),
        );
        assert!(state.drag_selection.has_selection());
    };

    // `Esc` only drops the selection: Detail keeps focus.
    select(&mut state);
    assert_eq!(state.focus, FocusPane::Detail);
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.drag_selection.has_selection());
    assert_eq!(state.focus, FocusPane::Detail);

    // A click elsewhere drops it.
    select(&mut state);
    let row1 = state
        .hitmap
        .find_rect(|t| *t == HitTarget::ListRow(1))
        .expect("list row 1");
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        let click = mouse_ev(kind, row1.x + 2, row1.y, KeyModifiers::NONE);
        let _ = handle_mouse_event(&mut state, click);
        assert!(!state.drag_selection.has_selection());
    }

    // Moving to another issue drops it; scrolling the preview keeps it.
    select(&mut state);
    press_key(&mut state, KeyCode::Char('J'), KeyModifiers::SHIFT);
    assert!(state.drag_selection.has_selection());
    state.focus = FocusPane::Main;
    press_key(&mut state, KeyCode::Char('j'), KeyModifiers::NONE);
    assert!(!state.drag_selection.has_selection());
    assert_eq!(copied_text(&mut state), None);
}

#[test]
fn dragging_past_the_detail_edge_scrolls_and_copies_offscreen_lines() {
    let mut state = demo_state();
    let first = draw_to_buffer(&mut state, 120, 35);
    let detail = state.detail_rect.expect("detail rect");
    assert!(
        state.detail_max_scroll >= 3,
        "demo issue overflows the pane"
    );
    let first_row: String = (detail.x + 1..detail.right() - 1)
        .map(|x| first[(x, detail.y)].symbol())
        .collect();

    let ev = |kind, row| mouse_ev(kind, detail.x + 1, row, KeyModifiers::NONE);
    let _ = handle_mouse_event(
        &mut state,
        ev(MouseEventKind::Down(MouseButton::Left), detail.y),
    );
    let _ = draw_to_buffer(&mut state, 120, 35);
    for _ in 0..3 {
        let below = ev(MouseEventKind::Drag(MouseButton::Left), detail.bottom());
        let _ = handle_mouse_event(&mut state, below);
        let _ = draw_to_buffer(&mut state, 120, 35);
    }
    assert_eq!(
        state.detail_scroll, 3,
        "edge drag scrolls one line per move"
    );
    let up = ev(MouseEventKind::Up(MouseButton::Left), detail.bottom());
    let _ = handle_mouse_event(&mut state, up);
    let _ = draw_to_buffer(&mut state, 120, 35);
    assert!(state.drag_selection.has_selection());

    press_key(&mut state, KeyCode::Char('y'), KeyModifiers::NONE);
    let text = copied_text(&mut state).expect("copied");
    assert_eq!(text.lines().count(), usize::from(detail.height) + 3);
    assert!(
        text.starts_with(first_row.trim_end()),
        "line scrolled off screen is copied: {text:?}"
    );
}

#[test]
fn status_bar_keycap_hints_are_clickable() {
    let mut state = demo_state();
    let _ = draw_to_buffer(&mut state, 120, 36);
    let status_y = 35;
    let hint_at = |state: &TuiState, button: ButtonId| {
        (0..120)
            .find(|&x| state.hitmap.hit(x, status_y) == Some(HitTarget::Button(button)))
            .expect("hint registered on the status bar")
    };
    let action = ButtonId::Action;
    for button in [
        ButtonId::CreateIssue,
        action(LinearActionId::OpenStatusPicker),
        action(LinearActionId::OpenPriorityPicker),
        action(LinearActionId::CommandPalette),
        action(LinearActionId::Search),
        action(LinearActionId::Quit),
    ] {
        let _ = hint_at(&state, button);
    }
    let click = |state: &mut TuiState, x| {
        let down = mouse_ev(
            MouseEventKind::Down(MouseButton::Left),
            x,
            status_y,
            KeyModifiers::NONE,
        );
        assert!(handle_mouse_event(state, down));
    };

    let x = hint_at(&state, action(LinearActionId::OpenStatusPicker));
    click(&mut state, x);
    assert!(matches!(state.overlay, OverlayState::ListPicker { .. }));
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    let _ = draw_to_buffer(&mut state, 120, 36);

    let x = hint_at(&state, action(LinearActionId::Search));
    click(&mut state, x);
    assert!(state.search_active);
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);

    state.focus = FocusPane::Detail;
    let _ = draw_to_buffer(&mut state, 120, 36);
    let x = hint_at(&state, action(LinearActionId::FocusBack));
    click(&mut state, x);
    assert_eq!(state.focus, FocusPane::Main);

    let _ = draw_to_buffer(&mut state, 120, 36);
    let x = hint_at(&state, action(LinearActionId::Quit));
    click(&mut state, x);
    assert!(state.should_quit || matches!(state.overlay, OverlayState::ConfirmQuit { .. }));
}

#[test]
fn unauthenticated_and_idle_tui_has_zero_spinner_and_infinite_wait_deadline() {
    let state = TuiState::new_unauthenticated("linear-dark", false, false, true);
    let pacer = FramePacer::default();
    let now = Instant::now();

    assert!(
        !state.has_active_spinner(),
        "unauthenticated TUI must never run a spinner (QA #6)"
    );
    assert_eq!(
        compute_loop_deadline(&state, false, &pacer, now),
        None,
        "idle unauthenticated TUI must block infinitely (0.0% idle CPU)"
    );

    let demo = demo_state();
    assert!(!demo.has_active_spinner());
    assert_eq!(compute_loop_deadline(&demo, false, &pacer, now), None);
}

struct FailingDsrBackend(TestBackend);

impl Backend for FailingDsrBackend {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.0.draw(content).map_err(io::Error::other)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        Err(io::Error::other(
            "The cursor position could not be read within a normal duration",
        ))
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, _position: P) -> Result<(), Self::Error> {
        Ok(())
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.0.clear().map_err(io::Error::other)
    }

    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.0.clear_region(clear_type).map_err(io::Error::other)
    }

    fn size(&self) -> Result<Size, Self::Error> {
        self.0.size().map_err(io::Error::other)
    }

    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.0.window_size().map_err(io::Error::other)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

#[test]
fn safe_cursor_backend_survives_dsr_cursor_timeout_without_crashing() {
    let safe = SafeCursorBackend::new_with_fallback(
        FailingDsrBackend(TestBackend::new(100, 30)),
        Position::ORIGIN,
        false,
    );
    let mut terminal = Terminal::new(safe).expect("SafeCursorBackend must survive DSR timeout");
    let pos = terminal
        .get_cursor_position()
        .expect("SafeCursorBackend must fall back instead of erroring on DSR timeout");
    assert_eq!(pos, Position::ORIGIN);
    assert!(
        terminal.backend().cursor_query_unsupported(),
        "SafeCursorBackend must latch cursor_query_unsupported after timeout"
    );

    let mut state = demo_state();
    terminal
        .draw(|frame| render(frame, &mut state))
        .expect("render must succeed with SafeCursorBackend");
}

#[test]
fn manual_keyboard_reorder_uses_midpoint_and_keeps_selection_through_rollback() {
    let mut state = demo_state();
    state.issues.truncate(3);
    for (issue, rank) in state.issues.iter_mut().zip([0.0, 10.0, 20.0]) {
        issue.sort_order = rank;
    }
    state.focus = FocusPane::Main;
    press_key(&mut state, KeyCode::Down, KeyModifiers::ALT);
    assert!(state.take_effects().is_empty());

    state.view.sort = linear_cli::ui::filter_bar::SortKey::Manual;
    let id = state.selected_issue().unwrap().id;
    press_key(&mut state, KeyCode::Up, KeyModifiers::ALT);
    assert!(state.take_effects().is_empty());
    press_key(&mut state, KeyCode::Down, KeyModifiers::ALT);
    assert_eq!(state.selected_issue_idx, 1);
    assert_eq!(state.selected_issue().unwrap().id, id);
    let effects = state.take_effects();
    let [UiEffect::UpdateIssue {
        patch,
        prev_snapshot,
        ..
    }] = effects.as_slice()
    else {
        panic!("expected one issue update");
    };
    assert_eq!(patch.sort_order, Some(15.0));
    assert!(patch.state.is_none());
    state.rollback_issue((**prev_snapshot).clone(), "mutation rejected");
    assert_eq!(state.selected_issue_idx, 0);
    assert_eq!(state.selected_issue().unwrap().id, id);
}

#[test]
fn manual_card_drops_resolve_same_and_cross_column_placement() {
    let mut state = demo_state();
    state.view_mode = ViewMode::Board;
    state.view.sort = linear_cli::ui::filter_bar::SortKey::Manual;
    for (issue, rank) in state
        .issues
        .iter_mut()
        .zip((0..).map(|n| f64::from(n) * 10.0))
    {
        issue.sort_order = rank;
    }

    let drop_on = |state: &mut TuiState, dst_col, dst_row, drop_after| {
        let _ = draw_to_buffer(state, 140, 36);
        let rect = |col, row| {
            state
                .hitmap
                .find_rect(|t| *t == HitTarget::BoardCard { col, row })
                .unwrap()
        };
        let source = rect(1, 0);
        let dest = rect(dst_col, dst_row);
        let drop_y = if drop_after {
            dest.bottom() - 1
        } else {
            dest.y
        };
        for (kind, x, y) in [
            (
                MouseEventKind::Down(MouseButton::Left),
                source.x + 2,
                source.y,
            ),
            (MouseEventKind::Drag(MouseButton::Left), dest.x + 2, drop_y),
            (MouseEventKind::Up(MouseButton::Left), dest.x + 2, drop_y),
        ] {
            handle_mouse_event(state, mouse_ev(kind, x, y, KeyModifiers::NONE));
        }
        state.take_effects()
    };

    let before = state.board_columns();
    let id = before[1].issues[0].id.clone();
    let adjacent = before[1].issues[1].sort_order;
    let next = before[1].issues.get(2).map(|i| i.sort_order);
    let same_column_rank = next.map_or(adjacent + 1.0, |rank| adjacent.midpoint(rank));
    let effects = drop_on(&mut state, 1, 1, true);
    let [UiEffect::UpdateIssue {
        patch,
        prev_snapshot,
        ..
    }] = effects.as_slice()
    else {
        panic!("expected one rank update");
    };
    assert_eq!(patch.sort_order, Some(same_column_rank));
    assert!(patch.state.is_none());
    assert_eq!(state.selected_issue().unwrap().id, id);
    state.rollback_issue((**prev_snapshot).clone(), "reset test position");

    let anchor = &before[2].issues[0];
    let effects = drop_on(&mut state, 2, 0, false);
    let [UiEffect::UpdateIssue { patch, .. }] = effects.as_slice() else {
        panic!("expected one combined rank and state update");
    };
    assert_eq!(patch.sort_order, Some(anchor.sort_order - 1.0));
    assert!(patch.state.is_some());
    assert_eq!(state.selected_issue().unwrap().id, id);
    assert_eq!(state.board_col, 2);
}

#[test]
fn sla_badges_schedule_a_one_shot_wake_and_render_the_exact_deadline() {
    let mut state = demo_state();
    let now = Instant::now();
    let pacer = FramePacer::default();
    let breach = chrono::Utc::now() + chrono::Duration::hours(3);
    let deadline = breach.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let expected_wake: chrono::DateTime<chrono::Utc> = deadline.parse().unwrap();
    state.issues[0].sla_type = Some("all".into());
    assert_eq!(compute_loop_deadline(&state, false, &pacer, now), None);

    state.issues[0].sla_breaches_at = Some(deadline.clone());
    state.issues[0].sla_medium_risk_at =
        Some((chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339());
    let text = buffer_to_text(&draw_to_buffer(&mut state, 150, 36));
    assert!(
        text.contains("SLA~") && text.contains("SLA deadline") && text.contains(&deadline),
        "{text}"
    );
    assert_eq!(state.sla_wake, Some(expected_wake));
    let before_utc = chrono::Utc::now();
    let wake = compute_loop_deadline(&state, false, &pacer, now).unwrap();
    let after_utc = chrono::Utc::now();
    let bounds = (expected_wake - after_utc).to_std().unwrap()
        ..=(expected_wake - before_utc).to_std().unwrap();
    let delay = wake.duration_since(now);
    assert!(bounds.contains(&delay), "{delay:?} outside {bounds:?}");

    state.issues[0].sla_breaches_at = None;
    state.view_mode = ViewMode::Board;
    let backlog_card = &state.board_columns()[0].issues[0].id;
    let card = state
        .issues
        .iter_mut()
        .find(|i| &i.id == backlog_card)
        .unwrap();
    card.sla_breaches_at = Some((chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339());
    let text = buffer_to_text(&draw_to_buffer(&mut state, 150, 36));
    assert!(text.contains("SLA!"), "{text}");
    assert_eq!(
        compute_loop_deadline(&state, false, &pacer, Instant::now()),
        None
    );
}
