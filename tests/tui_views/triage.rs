use std::time::Instant;

use bitefoundry_tui_chrome::FramePacer;
use chrono::{Duration, Utc};
use linear_cli::{
    service::{triage::TriageAction, LinearService},
    tui::runner::compute_loop_deadline,
    ui::{
        action::overlays_v03::IssueOperation,
        state::{OverlayState, UiEffect},
    },
};
use ratatui::crossterm::event::KeyCode;

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

#[tokio::test]
async fn triage_keys_and_pickers_apply_the_selected_action() {
    for (key, state_type) in [
        ("a", "backlog"),
        ("d", "canceled"),
        ("u", "canceled"),
        ("h", "triage"),
    ] {
        let mut state = demo_state();
        let service = LinearService::demo().unwrap();
        type_keys(&mut state, "gt");
        assert_eq!(state.visible_issues().len(), 1);
        let target = state.selected_issue().unwrap();
        type_keys(&mut state, key);
        if key == "u" || key == "h" {
            let OverlayState::ListPicker {
                state: picker,
                option_ids,
                ..
            } = &state.overlay
            else {
                panic!("expected a picker for {key}");
            };
            if key == "h" {
                assert_eq!(option_ids, &["1h", "4h", "tomorrow-9am", "next-monday-9am"]);
                let buf = draw(&mut state, 120, 36);
                insta::assert_snapshot!("triage_snooze_picker_120x36", buffer_to_text(&buf));
            } else {
                assert_eq!(picker.title, "Canonical issue");
                assert!(!option_ids.contains(&target.id));
            }
            press(&mut state, KeyCode::Enter);
        }
        let effects = state.take_effects();
        let [UiEffect::IssueOperation(id, IssueOperation::Triage(action))] = effects.as_slice()
        else {
            panic!("expected an issue operation: {effects:?}");
        };
        assert_eq!(id, &target.id);
        match (key, action) {
            ("a", TriageAction::Accept) | ("d", TriageAction::Decline) => {}
            ("u", TriageAction::Duplicate(other)) => assert_ne!(other, id),
            ("h", TriageAction::Snooze(until)) => assert!(*until > Utc::now()),
            _ => panic!("unexpected triage operation: {action:?}"),
        }
        let updated = service.apply_triage(id, action.clone()).await.unwrap();
        assert_eq!(updated.state_type.as_str(), state_type);
        state.upsert_issue_in_memory(updated);
        assert!(state.visible_issues().iter().all(|i| i.id != *id));
    }
}

#[test]
fn snoozed_triage_issue_schedules_a_wakeup_and_returns_after_expiry() {
    let mut state = demo_state();
    type_keys(&mut state, "gt");
    let mut issue = state.selected_issue().unwrap();
    issue.snoozed_until_at = Some((Utc::now() + Duration::hours(1)).to_rfc3339());
    state.upsert_issue_in_memory(issue.clone());
    assert_eq!(state.visible_issues().len(), 0);
    assert!(compute_loop_deadline(&state, false, &FramePacer::default(), Instant::now()).is_some());

    issue.snoozed_until_at = Some((Utc::now() - Duration::hours(1)).to_rfc3339());
    state.upsert_issue_in_memory(issue);
    assert_eq!(state.visible_issues().len(), 1);
    assert!(compute_loop_deadline(&state, false, &FramePacer::default(), Instant::now()).is_none());
}
