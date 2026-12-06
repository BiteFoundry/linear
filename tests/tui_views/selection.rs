//! Multi-select and batch actions (Wave L2-2d).

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use linear_cli::{
    models::LinearIssue,
    service::UpdateIssueRequest,
    tui::effects::{apply_async_result, AsyncResult},
    ui::{
        action::{handle_key_event, handle_mouse_event, overlays_v03::IssueOperation},
        filter_bar::{GroupKey, SortKey},
        hitmap::{HitTarget, ScrollbarId},
        state::{FocusPane, NavItem, OverlayState, TuiState, UiEffect, ViewMode},
    },
};

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

#[test]
fn wheel_on_a_nav_header_scrolls_the_rail_and_keeps_both_selections() {
    let mut state = demo_state();
    state
        .nav_items
        .extend(std::iter::repeat_n(NavItem::AllIssues, 24));
    draw(&mut state, 120, 14);
    let nav = state
        .hitmap
        .find_rect(|t| *t == HitTarget::NavPane)
        .unwrap();
    assert_eq!(state.hitmap.hit(nav.x, nav.y), Some(HitTarget::NavPane));
    let selection = (state.selected_nav, state.selected_issue_idx);
    let before = state.nav_scroll;

    assert!(handle_mouse_event(
        &mut state,
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: nav.x,
            row: nav.y,
            modifiers: KeyModifiers::NONE,
        }
    ));
    draw(&mut state, 120, 14);
    assert_eq!(state.nav_scroll, before + 3);
    assert_eq!((state.selected_nav, state.selected_issue_idx), selection);
}

#[test]
fn dragging_nav_and_main_scrollbars_persists_until_keyboard_navigation() {
    for (id, view_keys) in [
        (ScrollbarId::Nav, ""),
        (ScrollbarId::List, ""),
        (ScrollbarId::List, "gi"),
        (ScrollbarId::List, "gp"),
    ] {
        let mut state = demo_state();
        state
            .nav_items
            .extend(std::iter::repeat_n(NavItem::AllIssues, 24));
        state
            .notifications
            .extend(std::iter::repeat_n(state.notifications[0].clone(), 24));
        state
            .projects
            .extend(std::iter::repeat_n(state.projects[0].clone(), 24));
        type_keys(&mut state, view_keys);
        if id == ScrollbarId::Nav {
            state.focus = FocusPane::Nav;
        }
        let offset = |state: &TuiState| match id {
            ScrollbarId::Nav => state.nav_scroll,
            _ => state.list_scroll,
        };
        draw(&mut state, 120, 14);
        let geom = state.scrollbar_geoms[&id];
        let send = |state: &mut TuiState, kind, row| {
            assert!(handle_mouse_event(
                state,
                MouseEvent {
                    kind,
                    column: geom.track.x,
                    row,
                    modifiers: KeyModifiers::NONE,
                }
            ));
        };
        send(
            &mut state,
            MouseEventKind::Down(MouseButton::Left),
            geom.thumb_top,
        );
        let bottom = geom.track.bottom() - 1;
        send(&mut state, MouseEventKind::Drag(MouseButton::Left), bottom);
        draw(&mut state, 120, 14);
        assert_eq!(offset(&state), geom.max_scroll(), "{id:?} {view_keys}");
        send(&mut state, MouseEventKind::Up(MouseButton::Left), bottom);
        draw(&mut state, 120, 14);
        assert_eq!(offset(&state), geom.max_scroll(), "{id:?} {view_keys}");

        press(&mut state, KeyCode::Down);
        draw(&mut state, 120, 14);
        assert!(offset(&state) < geom.max_scroll(), "{id:?} {view_keys}");
    }
}

/// Demo state (All Issues) with each of `identifiers` marked through `Space`.
fn marked_state(identifiers: &[&str]) -> TuiState {
    let mut state = demo_state();
    for identifier in identifiers {
        let visible = state.visible_issues();
        let idx = visible.iter().position(|i| i.identifier == *identifier);
        state.selected_issue_idx = idx.expect("demo issue");
        type_keys(&mut state, " ");
    }
    state
}

fn issue(state: &TuiState, identifier: &str) -> LinearIssue {
    let found = state.issues.iter().find(|i| i.identifier == identifier);
    found.expect("demo issue").clone()
}

fn marked_identifiers(state: &TuiState) -> Vec<String> {
    let marked = state.marked_issues();
    marked.into_iter().map(|i| i.identifier).collect()
}

/// The queued issue updates as `(issue id, patch, snapshot before the update)`.
fn updates(state: &mut TuiState) -> Vec<(String, UpdateIssueRequest, Box<LinearIssue>)> {
    let effects = state.take_effects().into_iter();
    effects
        .filter_map(|effect| match effect {
            UiEffect::UpdateIssue {
                issue_id,
                patch,
                prev_snapshot,
                ..
            } => Some((issue_id, patch, prev_snapshot)),
            _ => None,
        })
        .collect()
}

fn has_toast(state: &TuiState, message: &str) -> bool {
    state.toasts.visible().iter().any(|t| t.message == message)
}

fn ctrl(state: &mut TuiState, ch: char) -> bool {
    handle_key_event(
        state,
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL),
    )
}

#[test]
fn snapshot_marked_rows_100x20() {
    let mut state = demo_state();
    type_keys(&mut state, "   ");
    let buf = draw(&mut state, 100, 20);
    insta::assert_snapshot!("marked_rows_100x20", buffer_to_text(&buf));
    assert!(!state.has_active_spinner());
}

#[test]
fn space_marks_and_walks_the_list_and_esc_clears() {
    let mut state = demo_state();
    type_keys(&mut state, "  ");
    assert_eq!(marked_identifiers(&state), ["ENG-1", "ENG-2"]);
    assert_eq!(state.selected_issue_idx, 2);

    state.selected_issue_idx = 0;
    type_keys(&mut state, " ");
    assert_eq!(marked_identifiers(&state), ["ENG-2"]);

    press(&mut state, KeyCode::Esc);
    assert!(state.marked_issues().is_empty());

    assert!(ctrl(&mut state, 'a'));
    assert_eq!(state.marked_issues().len(), 20);
    assert!(ctrl(&mut state, 'a'));
    assert!(state.marked_issues().is_empty());
}

#[test]
fn marks_stay_with_the_view_they_were_made_in() {
    let mut state = marked_state(&["ENG-1", "ENG-2"]);
    type_keys(&mut state, "gm");
    assert!(state.marked_issues().is_empty());
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(!text.contains("selected"), "{text}");

    // Without marks in this view, an action is about the issue under the cursor alone.
    type_keys(&mut state, "p1");
    press(&mut state, KeyCode::Enter);
    assert_eq!(updates(&mut state).len(), 1);

    type_keys(&mut state, "ga");
    assert_eq!(marked_identifiers(&state), ["ENG-1", "ENG-2"]);
}

#[test]
fn batch_status_gives_each_issue_the_state_of_its_own_team() {
    let mut state = marked_state(&["ENG-1", "DES-2"]);
    type_keys(&mut state, "s");
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("Status · 2 issues"), "{text}");

    // ENG-1 is Done, so the cursor starts there; two rows up is In Progress.
    type_keys(&mut state, "kk");
    press(&mut state, KeyCode::Enter);

    let (eng, des) = (issue(&state, "ENG-1"), issue(&state, "DES-2"));
    assert_eq!(eng.state_name, "In Progress");
    assert_eq!(des.state_type.as_str(), "started");
    assert_ne!(eng.state_id, des.state_id);
    let des_state = state.workflow_states.iter().find(|s| s.id == des.state_id);
    assert_eq!(des_state.expect("DES state").team_id, des.team_id);

    let queued = updates(&mut state);
    let states: Vec<_> = queued
        .iter()
        .map(|(id, patch, _)| (id.as_str(), patch.state.as_deref()))
        .collect();
    assert_eq!(
        states,
        [
            ("iss-eng-1", Some(eng.state_id.as_str())),
            ("iss-des-2", Some(des.state_id.as_str()))
        ]
    );
    assert!(has_toast(&state, "Status -> In Progress · 2 issues"));
    assert_eq!(marked_identifiers(&state), ["ENG-1", "DES-2"]);
}

#[test]
fn batch_cycle_leaves_issues_of_other_teams_alone() {
    let mut state = marked_state(&["ENG-1", "DES-2"]);
    let des_cycle = issue(&state, "DES-2").cycle_id;
    type_keys(&mut state, "C");
    press(&mut state, KeyCode::Enter);

    let queued = updates(&mut state);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].0, "iss-eng-1");
    assert_eq!(issue(&state, "DES-2").cycle_id, des_cycle);
    let warned = state.toasts.visible().iter();
    assert!(warned
        .into_iter()
        .any(|t| t.message.ends_with("1 of 2 issues")));
}

#[test]
fn failed_batch_write_rolls_back_only_that_issue() {
    let mut state = marked_state(&["ENG-3", "ENG-4"]);
    type_keys(&mut state, "p1");
    press(&mut state, KeyCode::Enter);
    assert_eq!(issue(&state, "ENG-3").priority, 1);
    assert_eq!(issue(&state, "ENG-4").priority, 1);

    let mut queued = updates(&mut state);
    assert_eq!(queued.len(), 2);
    let (issue_id, _, prev_snapshot) = queued.remove(1);
    let before = prev_snapshot.priority;
    assert_ne!(before, 1);
    apply_async_result(
        &mut state,
        &mut None,
        AsyncResult::IssueUpdated {
            task_id: format!("update:{issue_id}"),
            prev_snapshot,
            result: Err("429 rate limited".into()),
        },
    );
    assert_eq!(issue(&state, "ENG-3").priority, 1);
    assert_eq!(issue(&state, "ENG-4").priority, before);
}

#[test]
fn batch_label_toggle_follows_the_first_marked_issue() {
    // ENG-1 carries `security`; ENG-2 does not.
    let mut state = marked_state(&["ENG-1", "ENG-2"]);
    let row = state
        .labels
        .iter()
        .filter(|l| l.team_id.as_deref().is_none_or(|team| team == "team-eng"))
        .position(|l| l.id == "lbl-security");
    let has = |state: &TuiState, identifier: &str| {
        let labels = issue(state, identifier).label_ids;
        labels.iter().any(|id| id == "lbl-security")
    };

    type_keys(&mut state, "l");
    type_keys(&mut state, &"j".repeat(row.expect("security label")));
    press(&mut state, KeyCode::Enter);
    assert!(!has(&state, "ENG-1") && !has(&state, "ENG-2"));
    assert!(
        matches!(
            state.take_effects().as_slice(),
            [UiEffect::IssueOperation(id, IssueOperation::Label { label, add: false })]
            if id == "iss-eng-1" && label == "lbl-security"
        ),
        "ENG-2 had nothing to remove"
    );

    press(&mut state, KeyCode::Enter);
    assert!(has(&state, "ENG-1") && has(&state, "ENG-2"));
    let effects = state.take_effects();
    assert_eq!(effects.len(), 2);
    assert!(effects.iter().all(|effect| matches!(
        effect, UiEffect::IssueOperation(_, IssueOperation::Label { label, add: true })
        if label == "lbl-security"
    )));
    assert!(has_toast(&state, "Added label · 2 issues"));
}

#[test]
fn batch_due_date_then_batch_archive_with_one_confirmation() {
    let mut state = marked_state(&["ENG-1", "ENG-2"]);
    type_keys(&mut state, "D2026-12-24");
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("Due date · 2 issues"), "{text}");
    press(&mut state, KeyCode::Enter);
    assert_eq!(
        issue(&state, "ENG-1").due_date.as_deref(),
        Some("2026-12-24")
    );
    assert_eq!(
        issue(&state, "ENG-2").due_date.as_deref(),
        Some("2026-12-24")
    );
    assert_eq!(updates(&mut state).len(), 2);

    type_keys(&mut state, "x");
    assert!(matches!(state.overlay, OverlayState::ConfirmArchive { .. }));
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("Archive 2 Linear Issues"), "{text}");
    assert!(text.contains("ENG-1, ENG-2"), "{text}");
    type_keys(&mut state, "Y");

    assert_eq!(state.visible_issues().len(), 18);
    assert!(state.marked_issues().is_empty());
    assert!(has_toast(&state, "Archived 2 issues"));
    let archives: Vec<_> = state
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            UiEffect::ArchiveIssue {
                issue_id,
                identifier,
                prev_snapshot,
            } => Some((issue_id, identifier, prev_snapshot)),
            _ => None,
        })
        .collect();
    assert_eq!(archives.len(), 2);

    // One archive fails remotely: that issue comes back, the other stays archived.
    let (issue_id, identifier, prev_snapshot) = archives.into_iter().next().expect("ENG-1");
    apply_async_result(
        &mut state,
        &mut None,
        AsyncResult::IssueArchived {
            task_id: format!("archive:{issue_id}"),
            identifier,
            prev_snapshot,
            result: Err("network unreachable".into()),
        },
    );
    assert_eq!(state.visible_issues().len(), 19);
}

#[test]
fn ctrl_click_marks_a_row_and_board_cards_can_be_marked() {
    let mut state = demo_state();
    let _ = draw(&mut state, 120, 36);
    let row = state
        .hitmap
        .find_rect(|t| *t == HitTarget::ListRow(3))
        .expect("fourth issue row");
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: row.x + 4,
        row: row.y,
        modifiers: KeyModifiers::CONTROL,
    };
    let _ = handle_mouse_event(&mut state, click);
    assert_eq!(marked_identifiers(&state), ["ENG-4"]);
    assert_eq!(state.selected_issue_idx, 3);

    type_keys(&mut state, "2 ");
    assert_eq!(state.marked_issues().len(), 2);
    let text = buffer_to_text(&draw(&mut state, 140, 36));
    assert!(text.contains("2 selected  [Esc: clear]"), "{text}");
    assert!(text.contains('✓'), "{text}");
}

#[test]
fn pointer_moves_repaint_only_when_they_reach_another_row() {
    let mut state = demo_state();
    draw(&mut state, 120, 36);
    let row = state
        .hitmap
        .find_rect(|t| *t == HitTarget::ListRow(1))
        .unwrap();
    let mut move_to = |x, y| {
        let event = MouseEvent {
            kind: MouseEventKind::Moved,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        handle_mouse_event(&mut state, event)
    };
    assert!(move_to(row.x + 2, row.y));
    assert!(!move_to(row.x + 8, row.y));
    assert!(move_to(row.x + 8, row.y + 1));
    let pos = state.hover.pos.map(|p| (p.x, p.y));
    assert_eq!(pos, Some((row.x + 8, row.y + 1)));
}

fn on_screen(state: &TuiState, target: HitTarget) -> bool {
    state.hitmap.find_rect(|t| *t == target).is_some()
}

#[test]
fn keyboard_moves_scroll_the_row_card_column_and_rail_item_into_view() {
    let mut state = demo_state();
    draw(&mut state, 120, 14);
    for _ in 0..19 {
        type_keys(&mut state, "j");
        draw(&mut state, 120, 14);
        let row = state.selected_issue_idx;
        assert!(on_screen(&state, HitTarget::ListRow(row)), "row {row}");
    }
    assert_eq!(state.selected_issue_idx, 19);

    state.view_mode = ViewMode::Board;
    let cols = state.board_columns();
    let tallest = (0..cols.len()).max_by_key(|&c| cols[c].issues.len());
    (state.board_col, state.board_row) = (tallest.expect("board columns"), 0);
    for _ in 1..cols[state.board_col].issues.len() {
        type_keys(&mut state, "j");
        draw(&mut state, 120, 14);
        let (col, row) = (state.board_col, state.board_row);
        assert!(
            on_screen(&state, HitTarget::BoardCard { col, row }),
            "card {row}"
        );
    }
    assert_eq!(state.board_row + 1, cols[state.board_col].issues.len());

    // Narrow enough that the columns scroll sideways.
    state.board_col = 0;
    for _ in 1..cols.len() {
        press(&mut state, KeyCode::Right);
        draw(&mut state, 60, 14);
        let col = state.board_col;
        assert!(
            on_screen(&state, HitTarget::BoardColumn(col)),
            "column {col}"
        );
    }
    assert_eq!(state.board_col + 1, cols.len());

    let mut state = demo_state();
    state
        .nav_items
        .extend(std::iter::repeat_n(NavItem::AllIssues, 24));
    state.focus = FocusPane::Nav;
    draw(&mut state, 120, 14);
    for _ in 1..state.nav_items.len() {
        type_keys(&mut state, "j");
        draw(&mut state, 120, 14);
        let nav = state.selected_nav;
        assert!(on_screen(&state, HitTarget::NavRow(nav)), "nav {nav}");
    }
    assert_eq!(state.selected_nav + 1, state.nav_items.len());
}

fn select(state: &mut TuiState, identifier: &str) {
    let visible = state.visible_issues();
    let idx = visible.iter().position(|i| i.identifier == identifier);
    state.selected_issue_idx = idx.expect("visible issue");
}

fn selected(state: &TuiState) -> String {
    state.selected_issue().expect("selected issue").identifier
}

#[test]
fn priority_and_status_changes_keep_the_cursor_on_the_moved_issue() {
    // Sorted by priority, Urgent moves ENG-5 up the list.
    let mut state = demo_state();
    state.view.sort = SortKey::Priority;
    select(&mut state, "ENG-5");
    let row = state.selected_issue_idx;
    type_keys(&mut state, "p1");
    press(&mut state, KeyCode::Enter);
    assert_eq!(issue(&state, "ENG-5").priority, 1);
    assert_ne!(state.selected_issue_idx, row);
    assert_eq!(selected(&state), "ENG-5");

    // Grouped by status, a new status moves ENG-5 into another group.
    let mut state = demo_state();
    state.view.group = GroupKey::Status;
    select(&mut state, "ENG-5");
    let (row, status) = (state.selected_issue_idx, issue(&state, "ENG-5").state_id);
    type_keys(&mut state, "sj");
    press(&mut state, KeyCode::Enter);
    assert_ne!(issue(&state, "ENG-5").state_id, status);
    assert_ne!(state.selected_issue_idx, row);
    assert_eq!(selected(&state), "ENG-5");
}

#[test]
fn a_cursor_moved_during_the_write_stays_put_when_it_lands_or_rolls_back() {
    for accept in [true, false] {
        let mut state = demo_state();
        state.view.sort = SortKey::Priority;
        select(&mut state, "ENG-5");
        type_keys(&mut state, "p1");
        press(&mut state, KeyCode::Enter);
        let (issue_id, _, prev_snapshot) = updates(&mut state).remove(0);

        // While ENG-5 is in flight the user moves on to the issue below it.
        state.focus = FocusPane::Main;
        type_keys(&mut state, "j");
        let (other, row) = (selected(&state), state.selected_issue_idx);
        assert_ne!(other, "ENG-5");
        let result = if accept {
            // The server's record wins: someone lowered the priority meanwhile.
            let mut server = issue(&state, "ENG-5");
            server.priority = 4;
            Ok(server)
        } else {
            Err("429 rate limited".into())
        };
        apply_async_result(
            &mut state,
            &mut None,
            AsyncResult::IssueUpdated {
                task_id: format!("update:{issue_id}"),
                prev_snapshot,
                result,
            },
        );
        assert_ne!(state.selected_issue_idx, row, "accept={accept}");
        assert_eq!(selected(&state), other, "accept={accept}");
    }
}

#[test]
fn a_record_landing_in_place_leaves_a_wheel_scrolled_list_where_it_is() {
    let mut state = demo_state();
    draw(&mut state, 120, 14);
    let track = state.scrollbar_geoms[&ScrollbarId::List].track;
    assert!(handle_mouse_event(
        &mut state,
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: track.x,
            row: track.y,
            modifiers: KeyModifiers::NONE,
        }
    ));
    draw(&mut state, 120, 14);
    let scrolled = state.list_scroll;
    assert!(scrolled > 0);

    let unchanged = state.selected_issue().expect("selected issue");
    state.upsert_issue_in_memory(unchanged);
    draw(&mut state, 120, 14);
    assert_eq!(state.list_scroll, scrolled);
}
