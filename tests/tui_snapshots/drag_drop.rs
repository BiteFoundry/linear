use super::{
    demo_state, draw_to_buffer, handle_mouse_event, mouse_ev, press_key, HitTarget, KeyCode,
    KeyModifiers, MouseButton, MouseEventKind, NavItem, TuiState,
};

#[test]
fn issue_row_drag_to_sidebar_cycle_and_project_with_same_target_invalid_and_esc_cancel() {
    let mut state = demo_state();
    let _ = draw_to_buffer(&mut state, 120, 36);

    // Pick ENG-13 (backlog, cycle=None, project=proj-sqlite)
    let visible = state.visible_issues();
    let row_idx = visible
        .iter()
        .position(|i| i.identifier == "ENG-13")
        .expect("ENG-13 in demo");
    // Ensure ENG-13 is scrolled into view and redrawn
    state.selected_issue_idx = row_idx;
    let _ = draw_to_buffer(&mut state, 120, 36);

    let row_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::ListRow(row_idx))
        .expect("ENG-13 row rect");
    let proj_sqlite_nav = state
        .nav_items
        .iter()
        .position(|n| matches!(n, NavItem::Project { id, .. } if id == "proj-sqlite"))
        .expect("proj-sqlite nav");
    let proj_kanban_nav = state
        .nav_items
        .iter()
        .position(|n| matches!(n, NavItem::Project { id, .. } if id == "proj-kanban"))
        .expect("proj-kanban nav");
    let active_cycle_nav = state
        .nav_items
        .iter()
        .position(|n| matches!(n, NavItem::ActiveCycle))
        .expect("ActiveCycle nav");

    let same_proj_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::NavRow(proj_sqlite_nav))
        .expect("same proj rect");
    let diff_proj_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::NavRow(proj_kanban_nav))
        .expect("diff proj rect");
    let cyc_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::NavRow(active_cycle_nav))
        .expect("active cycle rect");

    let mouse = |state: &mut TuiState, kind, x, y| {
        handle_mouse_event(state, mouse_ev(kind, x, y, KeyModifiers::NONE), None);
    };

    // 1. Drag onto same project -> invalid feedback, then cancel with Esc!
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        row_rect.x + 4,
        row_rect.y,
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        same_proj_rect.x + 2,
        same_proj_rect.y,
    );
    let invalid_fb = state
        .item_drag
        .active_feedback()
        .expect("same-target feedback");
    assert!(
        !invalid_fb.valid,
        "dropping on same project must be invalid"
    );

    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.item_drag.is_engaged(), "Esc must cancel active drag");

    // 2. Drag onto Active Cycle -> valid drop updates cycle_id optimistically!
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        row_rect.x + 4,
        row_rect.y,
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        cyc_rect.x + 2,
        cyc_rect.y,
    );
    assert!(state.item_drag.active_feedback().is_some_and(|f| f.valid));
    mouse(
        &mut state,
        MouseEventKind::Up(MouseButton::Left),
        cyc_rect.x + 2,
        cyc_rect.y,
    );
    let eng13 = state
        .issues
        .iter()
        .find(|i| i.identifier == "ENG-13")
        .expect("ENG-13");
    assert_eq!(eng13.cycle_id.as_deref(), Some("cyc-eng-14"));

    // 3. Drag onto different Project -> valid drop updates project_id optimistically!
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Left),
        row_rect.x + 4,
        row_rect.y,
    );
    mouse(
        &mut state,
        MouseEventKind::Drag(MouseButton::Left),
        diff_proj_rect.x + 2,
        diff_proj_rect.y,
    );
    assert!(state.item_drag.active_feedback().is_some_and(|f| f.valid));
    mouse(
        &mut state,
        MouseEventKind::Up(MouseButton::Left),
        diff_proj_rect.x + 2,
        diff_proj_rect.y,
    );
    let eng13 = state
        .issues
        .iter()
        .find(|i| i.identifier == "ENG-13")
        .expect("ENG-13");
    assert_eq!(eng13.project_id.as_deref(), Some("proj-kanban"));
}
