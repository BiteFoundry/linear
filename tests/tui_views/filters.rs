//! Filters, sort order and grouping of the issue views (Wave L2-2e).

use ratatui::crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use linear_cli::{
    models::WorkflowStateType,
    ui::{
        action::handle_mouse_event,
        filter_bar::{FilterDim, GroupKey, SortKey},
        hitmap::HitTarget,
        state::{OverlayState, PickerKind, TuiState},
    },
};

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

/// Types `keys`, then Enter.
fn choose(state: &mut TuiState, keys: &str) {
    type_keys(state, keys);
    press(state, KeyCode::Enter);
}

fn click(state: &mut TuiState, target: HitTarget) {
    let rect = state.hitmap.find_rect(|t| *t == target);
    let rect = rect.expect("clickable target");
    let event = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x + 4,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    };
    let _ = handle_mouse_event(state, event, None);
}

fn picker_kind(state: &TuiState) -> Option<PickerKind> {
    match &state.overlay {
        OverlayState::ListPicker { kind, .. } => Some(*kind),
        _ => None,
    }
}

#[test]
fn filters_narrow_within_a_property_by_any_and_across_properties_by_all() {
    let mut state = demo_state();

    // f, Status, then check "In Progress" (fourth row). The checklist stays open.
    choose(&mut state, "f");
    choose(&mut state, "jjj");
    assert_eq!(
        picker_kind(&state),
        Some(PickerKind::FilterValue(FilterDim::Status))
    );
    press(&mut state, KeyCode::Esc);
    let started = state.visible_issues();
    assert!(!started.is_empty() && started.len() < 20);
    assert!(started
        .iter()
        .all(|i| i.state_type == WorkflowStateType::Started));

    // f, Priority, "Urgent" (first row): both must hold.
    choose(&mut state, "fj");
    choose(&mut state, "");
    press(&mut state, KeyCode::Esc);
    let urgent = state.visible_issues();
    assert!(!urgent.is_empty() && urgent.len() < started.len());
    assert!(urgent
        .iter()
        .all(|i| i.state_type == WorkflowStateType::Started && i.priority == 1));
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(
        text.contains("Status: In Progress · Priority: Urgent  [F: reset]"),
        "{text}"
    );

    // Adding "Done" to the status values widens that property.
    choose(&mut state, "f");
    choose(&mut state, "jjjj");
    press(&mut state, KeyCode::Esc);
    let either = state.visible_issues();
    assert!(either.len() > urgent.len());
    assert!(either.iter().all(|i| i.priority == 1));
    assert!(either
        .iter()
        .any(|i| i.state_type == WorkflowStateType::Completed));

    // Checking a value again removes it; Shift+F drops everything.
    choose(&mut state, "f");
    choose(&mut state, "jjjj");
    press(&mut state, KeyCode::Esc);
    assert_eq!(state.visible_issues().len(), urgent.len());
    type_keys(&mut state, "F");
    assert_eq!(state.visible_issues().len(), 20);
    assert!(state.view.is_default());
}

#[test]
fn filter_that_matches_nothing_says_how_to_reset() {
    let mut state = demo_state();
    choose(&mut state, "f");
    choose(&mut state, "jjjjj");
    press(&mut state, KeyCode::Esc);
    assert!(state.visible_issues().is_empty());
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("No issues match the filters"), "{text}");
    assert!(state.selected_issue().is_none());
}

#[test]
fn sort_orders_issues_and_the_picker_remembers_the_choice() {
    let mut state = demo_state();
    choose(&mut state, "oj");
    assert_eq!(state.view.sort, SortKey::Priority);
    let ranks: Vec<i32> = state
        .visible_issues()
        .iter()
        .map(|i| if i.priority == 0 { 9 } else { i.priority })
        .collect();
    assert!(ranks.windows(2).all(|pair| pair[0] <= pair[1]), "{ranks:?}");
    assert_eq!(ranks[0], 1);

    // The picker opens on the current order: three rows further is "Due date".
    choose(&mut state, "ojjj");
    assert_eq!(state.view.sort, SortKey::DueDate);
    let due: Vec<bool> = state
        .visible_issues()
        .iter()
        .map(|i| i.due_date.is_some())
        .collect();
    let first_without = due.iter().position(|has| !has).unwrap_or(due.len());
    assert!(due[first_without..].iter().all(|has| !has));
}

#[test]
fn snapshot_grouped_list_with_options_bar_100x30() {
    let mut state = demo_state();
    choose(&mut state, "Oj");
    choose(&mut state, "oj");
    assert_eq!(state.view.group, GroupKey::Status);
    let buf = draw(&mut state, 100, 30);
    insta::assert_snapshot!("grouped_list_with_options_bar_100x30", buffer_to_text(&buf));
    assert!(!state.has_active_spinner());
}

#[test]
fn group_headings_do_not_shift_selection_or_clicks() {
    let mut state = demo_state();
    choose(&mut state, "Ojjj");
    assert_eq!(state.view.group, GroupKey::Assignee);
    let visible = state.visible_issues();
    let names: Vec<_> = visible.iter().map(|i| i.assignee_name.clone()).collect();
    let mut runs = names.clone();
    runs.dedup();
    let mut distinct = runs.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(runs.len(), distinct.len(), "each assignee is one run");
    assert_eq!(runs.last(), Some(&None), "unassigned issues come last");

    let buf = draw(&mut state, 120, 40);
    for idx in [0, 4, visible.len() - 1] {
        let row = state.hitmap.find_rect(|t| *t == HitTarget::ListRow(idx));
        let row = row.expect("issue row");
        let line: String = (row.x..row.right())
            .map(|x| buf[(x, row.y)].symbol())
            .collect();
        assert!(line.contains(&visible[idx].identifier), "{line}");
        click(&mut state, HitTarget::ListRow(idx));
        assert_eq!(
            state.selected_issue().expect("selection").id,
            visible[idx].id
        );
    }

    state.selected_issue_idx = 0;
    type_keys(&mut state, "j");
    assert_eq!(state.selected_issue().expect("selection").id, visible[1].id);
}

#[test]
fn board_takes_filters_and_sort_but_keeps_its_own_columns() {
    let mut state = demo_state();
    choose(&mut state, "Oj");
    choose(&mut state, "fj");
    choose(&mut state, "");
    press(&mut state, KeyCode::Esc);
    type_keys(&mut state, "2");

    let text = buffer_to_text(&draw(&mut state, 140, 36));
    assert!(text.contains("Priority: Urgent · Group: Status"), "{text}");
    let cards: usize = state.board_columns().iter().map(|c| c.issues.len()).sum();
    let visible = state.visible_issues();
    assert_eq!(
        cards,
        visible
            .iter()
            .filter(|i| i.state_type != WorkflowStateType::Triage)
            .count()
    );
    assert!(visible.iter().all(|i| i.priority == 1));
}

#[test]
fn clicking_the_bar_opens_the_filter_picker_and_the_inbox_ignores_view_keys() {
    let mut state = demo_state();
    choose(&mut state, "oj");
    let _ = draw(&mut state, 120, 36);
    click(&mut state, HitTarget::FilterBar);
    assert_eq!(picker_kind(&state), Some(PickerKind::Filter));

    // The Reset row clears every option.
    choose(&mut state, "jjjj");
    assert!(state.view.is_default());

    type_keys(&mut state, "gi");
    for key in ["f", "o", "O"] {
        type_keys(&mut state, key);
        assert!(
            !state.overlay.is_open(),
            "{key} opened a picker in the Inbox"
        );
    }
}
