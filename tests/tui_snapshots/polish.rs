use bitefoundry_tui_chrome::{ASCII_ICONS, UNICODE_ICONS};
use ratatui::style::Color;

use linear_cli::{
    demo::{demo_issues, demo_workspace_metadata},
    storage::Storage,
    ui::theme::LinearPalette,
};

use super::{
    buffer_to_text, demo_state, draw_to_buffer, handle_mouse_event, mouse_ev, press_key, FocusPane,
    HitTarget, KeyCode, KeyModifiers, MouseButton, MouseEventKind, NavItem, TuiState, UiEffect,
    ViewMode, WorkflowStateType,
};

#[test]
fn workflow_upsert_repairs_cached_duplicate_issues() {
    let storage = Storage::open_in_memory().unwrap();
    let mut meta = demo_workspace_metadata();
    let state = meta
        .workflow_states
        .iter_mut()
        .find(|s| s.id == "st-eng-canceled")
        .unwrap();
    state.name = "Duplicate".into();
    state.state_type = WorkflowStateType::Backlog;
    let mut issue = demo_issues().remove(0);
    issue.state_id.clone_from(&state.id);
    issue.state_name.clone_from(&state.name);
    issue.state_type = WorkflowStateType::Backlog;
    storage.upsert_workspace_metadata(&meta).unwrap();
    storage
        .upsert_issues_batch(std::slice::from_ref(&issue))
        .unwrap();
    let cached = || storage.get_issue(&issue.id).unwrap().unwrap();
    let mut expected = cached();
    assert_eq!(expected.state_type, WorkflowStateType::Backlog);

    meta.workflow_states
        .iter_mut()
        .find(|s| s.id == issue.state_id)
        .unwrap()
        .state_type = WorkflowStateType::Duplicate;
    storage.upsert_workspace_metadata(&meta).unwrap();

    expected.state_type = WorkflowStateType::Duplicate;
    assert_eq!(cached(), expected);
}

#[test]
fn board_uses_visible_teams_and_hides_empty_terminal_columns() {
    let mut state = demo_state();
    state.view_mode = ViewMode::Board;
    state.jump_to_nav(|nav| matches!(nav, NavItem::Team { key, .. } if key == "ENG"));
    state.workflow_states.retain(|s| s.id != "st-eng-in-review");
    let mut duplicate = state
        .workflow_states
        .iter()
        .find(|s| s.id == "st-eng-canceled")
        .unwrap()
        .clone();
    duplicate.id = "st-eng-duplicate".into();
    duplicate.name = "Duplicate".into();
    duplicate.state_type = WorkflowStateType::Duplicate;
    state.workflow_states.push(duplicate);

    let titles = |state: &TuiState| {
        state
            .board_columns()
            .into_iter()
            .map(|col| col.title)
            .collect::<Vec<_>>()
    };
    let defaults = ["Backlog", "Todo", "In Progress", "Done"];
    assert_eq!(titles(&state), defaults);
    assert!(state
        .visible_issues()
        .iter()
        .any(|i| i.state_name == "In Review"));
    assert!(state
        .board_columns()
        .iter()
        .flat_map(|c| &c.issues)
        .all(|i| i.state_name != "In Review"));

    for (id, slug, name, kind) in [
        (
            "iss-eng-1",
            "canceled",
            "Canceled",
            WorkflowStateType::Canceled,
        ),
        (
            "iss-eng-2",
            "duplicate",
            "Duplicate",
            WorkflowStateType::Duplicate,
        ),
    ] {
        let issue = state.issues.iter_mut().find(|i| i.id == id).unwrap();
        issue.state_id = format!("st-eng-{slug}");
        issue.state_name = name.into();
        issue.state_type = kind;
    }
    let cols = state.board_columns();
    assert_eq!(
        titles(&state),
        [
            "Backlog",
            "Todo",
            "In Progress",
            "Done",
            "Canceled",
            "Duplicate"
        ]
    );
    assert_eq!(cols[4].issues[0].id, "iss-eng-1");
    assert_eq!(cols[5].issues[0].id, "iss-eng-2");

    state.jump_to_nav(|nav| matches!(nav, NavItem::Triage));
    assert_eq!(titles(&state)[0], "Triage");
    state.search_query = "no such issue name".into();
    assert!(state.visible_issues().is_empty());
    assert!(titles(&state).contains(&"In Review".to_string()));
    state.workflow_states.clear();
    assert_eq!(titles(&state), defaults);
}

#[test]
fn all_issues_board_deduplicates_names_and_drag_uses_the_cards_team() {
    let mut state = demo_state();
    state.view_mode = ViewMode::Board;
    state.workflow_states.retain(|s| s.id != "st-des-in-review");
    let des_todo = state
        .workflow_states
        .iter_mut()
        .find(|s| s.id == "st-des-todo")
        .unwrap();
    des_todo.name = "tODO".into();
    des_todo.position = 0.0;
    let cols = state.board_columns();
    assert_eq!(cols[1].title, "tODO");
    assert_eq!(
        cols.iter()
            .filter(|c| c.title.eq_ignore_ascii_case("todo"))
            .count(),
        1
    );
    let card = cols[1]
        .issues
        .iter()
        .position(|i| i.id == "iss-des-2")
        .unwrap();
    let review = cols.iter().position(|c| c.title == "In Review").unwrap();

    let _ = draw_to_buffer(&mut state, 160, 40);
    let rect = |target| state.hitmap.find_rect(|t| *t == target).unwrap();
    let source = rect(HitTarget::BoardCard { col: 1, row: card });
    let target = rect(HitTarget::BoardColumn(review));
    for (kind, x, y) in [
        (
            MouseEventKind::Down(MouseButton::Left),
            source.x + 2,
            source.y + 1,
        ),
        (
            MouseEventKind::Drag(MouseButton::Left),
            target.x + 4,
            target.y + 3,
        ),
        (
            MouseEventKind::Up(MouseButton::Left),
            target.x + 4,
            target.y + 3,
        ),
    ] {
        handle_mouse_event(&mut state, mouse_ev(kind, x, y, KeyModifiers::NONE), None);
    }
    let issue = state.issues.iter().find(|i| i.id == "iss-des-2").unwrap();
    assert_eq!(issue.state_id, "st-des-in-progress");
    assert_eq!(issue.state_name, "In Progress");
    assert!(matches!(
        state.take_effects().as_slice(),
        [UiEffect::UpdateIssue { .. }]
    ));
}

#[test]
fn narrow_detail_esc_unzooms_then_returns_to_the_list() {
    let mut state = demo_state();
    let screen = buffer_to_text(&draw_to_buffer(&mut state, 60, 20));
    let header = screen.lines().next().unwrap();
    assert!(header.contains("1 List"));
    assert!(header.contains("2 Board"));
    assert!(screen.contains("All Issues ("));

    press_key(&mut state, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.focus, FocusPane::Detail);
    let screen = buffer_to_text(&draw_to_buffer(&mut state, 60, 20));
    assert!(!screen.contains("All Issues ("));
    assert!(screen.lines().nth(18).unwrap().contains("Esc Back"));

    press_key(&mut state, KeyCode::Char('z'), KeyModifiers::NONE);
    assert_eq!(state.zoomed_pane, Some(FocusPane::Detail));
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(state.zoomed_pane, None);
    assert_eq!(state.focus, FocusPane::Detail);
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(state.focus, FocusPane::Main);
    let screen = buffer_to_text(&draw_to_buffer(&mut state, 60, 20));
    assert!(screen.contains("All Issues ("));
    assert!(!screen.lines().nth(18).unwrap().contains("Esc Back"));

    let _ = draw_to_buffer(&mut state, 120, 36);
    press_key(&mut state, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(state.focus, FocusPane::Detail);
    press_key(&mut state, KeyCode::Left, KeyModifiers::NONE);
    assert_eq!(state.focus, FocusPane::Main);
}

#[test]
fn status_picker_number_applies_todo_and_closes() {
    let mut state = demo_state();
    let selected = state.selected_issue().unwrap();
    assert_ne!(selected.state_name, "Todo");
    press_key(&mut state, KeyCode::Char('s'), KeyModifiers::NONE);
    assert!(state.overlay.is_open());
    press_key(&mut state, KeyCode::Char('3'), KeyModifiers::NONE);
    assert!(!state.overlay.is_open());
    let selected = state.issues.iter().find(|i| i.id == selected.id).unwrap();
    assert_eq!(selected.state_id, "st-eng-todo");
    assert_eq!(selected.state_type, WorkflowStateType::Unstarted);
}

#[test]
fn tab_highlights_the_focused_divider_and_pane_heading() {
    let mut state = demo_state();
    state.icons = UNICODE_ICONS;
    let buf = draw_to_buffer(&mut state, 120, 36);
    let (nav, main, detail) = (
        state.pane_rects[0],
        state.pane_rects[1],
        state.pane_rects[2],
    );
    let styles = state.palette.frame_styles();
    let accent = styles.accent.fg.unwrap();
    let rule = styles.rule.fg.unwrap();
    assert_eq!(buf[(main.x, main.y)].symbol(), "▸");
    assert_eq!(buf[(main.x - 1, main.y)].fg, rule);
    assert_eq!(buf[(detail.x - 1, detail.y)].fg, rule);

    press_key(&mut state, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(state.focus, FocusPane::Detail);
    let buf = draw_to_buffer(&mut state, 120, 36);
    assert_eq!(buf[(main.x, main.y)].symbol(), " ");
    assert_eq!(buf[(main.x - 1, main.y)].fg, rule);
    assert_eq!(buf[(detail.x - 1, detail.y)].fg, accent);

    press_key(&mut state, KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(state.focus, FocusPane::Nav);
    let buf = draw_to_buffer(&mut state, 120, 36);
    assert_eq!(buf[(nav.x + 2, nav.y)].symbol(), "▸");
    assert_eq!(buf[(main.x - 1, main.y)].fg, accent);
    assert_eq!(buf[(detail.x - 1, detail.y)].fg, rule);
}

#[test]
fn pane_focus_markers_remain_visible_without_color() {
    let mut state = demo_state();
    state.palette = LinearPalette::resolve(
        "linear-dark",
        &LinearPalette::builtin_catalog(),
        !bitefoundry_theme::is_no_color_env(),
        false,
    );
    assert!(state.palette.no_color());
    for (icons, marker) in [(UNICODE_ICONS, "▸"), (ASCII_ICONS, ">")] {
        state.icons = icons;
        state.focus = FocusPane::Main;
        state.view_mode = ViewMode::Board;
        let buf = draw_to_buffer(&mut state, 120, 36);
        let main = state.pane_rects[1];
        assert_eq!(buf[(main.x, main.y)].symbol(), marker);
        assert!(buf
            .content()
            .iter()
            .all(|c| c.fg == Color::Reset && c.bg == Color::Reset));
    }
}
