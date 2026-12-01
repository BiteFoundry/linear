use linear_cli::{
    models::EstimationType,
    ui::{
        action::overlays_v03::IssueOperation,
        state::{OverlayState, PickerKind, TuiState, UiEffect},
    },
};
use ratatui::crossterm::event::KeyCode;

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

fn state_on_eng() -> TuiState {
    let mut state = demo_state();
    state.select_issue("iss-eng-1");
    state
}

#[test]
fn subscriptions_delete_and_restore_use_the_selected_issue() {
    let mut state = state_on_eng();
    type_keys(&mut state, "wX");
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(id, IssueOperation::ToggleSubscription(_))] if id == "iss-eng-1"));
    assert!(matches!(
        state.overlay,
        OverlayState::ConfirmDeleteIssue { .. }
    ));
    let snapshot = buffer_to_text(&draw(&mut state, 100, 24));
    assert!(snapshot.contains("Delete ENG-1?"));
    insta::assert_snapshot!("confirm_delete_issue_100x24", snapshot);

    press(&mut state, KeyCode::Esc);
    assert!(state.take_effects().is_empty());
    type_keys(&mut state, "X");
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(id, IssueOperation::Delete)] if id == "iss-eng-1"));

    state.open_command_palette();
    type_keys(&mut state, "Restore issue");
    press(&mut state, KeyCode::Enter);
    type_keys(&mut state, "ENG-1");
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(id, IssueOperation::Restore)] if id == "ENG-1"));
}

#[test]
fn label_picker_filters_and_creates_one_label() {
    let mut state = state_on_eng();
    type_keys(&mut state, "l");
    let OverlayState::LabelPicker(picker) = &state.overlay else {
        panic!("label picker");
    };
    let add = picker.list.items[picker.list.selected].checked != Some(true);
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(id, IssueOperation::Label { add: actual, .. })] if id == "iss-eng-1" && add == *actual));
    assert!(matches!(state.overlay, OverlayState::LabelPicker(_)));
    type_keys(&mut state, "follow-up");
    let snapshot = buffer_to_text(&draw(&mut state, 100, 24));
    assert!(snapshot.contains("+ Create label 'follow-up'"));
    insta::assert_snapshot!("create_label_row_100x24", snapshot);
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(id, IssueOperation::CreateLabel { name, team_id })]
        if id == "iss-eng-1" && name == "follow-up" && team_id == "team-eng"));
}

#[test]
fn reminder_milestone_and_team_pickers_send_the_selected_values() {
    let mut state = state_on_eng();
    type_keys(&mut state, "N");
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(_, IssueOperation::Remind(at))] if at == "tomorrow-9am"));
    type_keys(&mut state, "N4");
    press(&mut state, KeyCode::Enter);
    type_keys(&mut state, "2026-12-31 13:45");
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(_, IssueOperation::Remind(at))] if at == "2026-12-31 13:45"));

    type_keys(&mut state, "W");
    let OverlayState::ListPicker {
        kind: PickerKind::Milestone,
        option_ids,
        ..
    } = &state.overlay
    else {
        panic!("milestone picker");
    };
    assert!(option_ids.len() > 1);
    let milestone = option_ids[1].clone();
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(_, IssueOperation::SetMilestone(id))] if id == &milestone));

    type_keys(&mut state, "T");
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::IssueOperation(_, IssueOperation::MoveTeam(id))] if id == "team-des"));
}

#[test]
fn detail_shows_subscribers_and_estimate_picker_obeys_the_team_scale() {
    let mut state = state_on_eng();
    let mut issue = state.selected_issue().unwrap();
    issue.subscriber_names = vec!["Alex Kim".into(), "Sam Example".into()];
    state.upsert_issue_in_memory(issue);
    type_keys(&mut state, "E");
    let snapshot = buffer_to_text(&draw(&mut state, 100, 28));
    assert!(snapshot.contains("Clear estimate"));
    insta::assert_snapshot!("team_estimate_picker_100x28", snapshot);
    press(&mut state, KeyCode::Esc);
    press(&mut state, KeyCode::Enter);
    type_keys(&mut state, "z");
    let detail = buffer_to_text(&draw(&mut state, 100, 30));
    assert!(detail.contains("Subscribers: Alex Kim, Sam Example"));
    insta::assert_snapshot!("issue_subscribers_100x30", detail);

    state
        .teams
        .iter_mut()
        .find(|t| t.key == "ENG")
        .unwrap()
        .estimation_type = EstimationType::NotUsed;
    state.detail_cache.clear();
    type_keys(&mut state, "E");
    assert!(!state.overlay.is_open());
    let detail = buffer_to_text(&draw(&mut state, 100, 30));
    assert!(detail.contains("Estimates disabled for ENG"));
    assert!(!detail
        .lines()
        .any(|line| line.contains("Estimate ") && line.contains("2 pts")));
}
