use linear_cli::ui::{
    action::{handle_key_event, handle_mouse_event, handle_paste_event},
    hitmap::{ButtonId, HitTarget},
    state::{CreateField, OverlayState, TuiState, UiEffect},
};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::support::{buffer_to_text, ctrl, demo_state, draw, press, type_keys};

fn close_modal(state: &mut TuiState, method: &str) {
    match method {
        "Esc" => press(state, KeyCode::Esc),
        "Ctrl+C" => ctrl(state, 'c'),
        "backdrop" => {
            draw(state, 100, 26);
            assert_eq!(state.hitmap.hit(0, 0), Some(HitTarget::OverlayBackdrop));
            assert!(handle_mouse_event(
                state,
                MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column: 0,
                    row: 0,
                    modifiers: KeyModifiers::NONE,
                },
            ));
        }
        _ => unreachable!(),
    }
    assert!(!state.overlay.is_open(), "{method}");
}

#[test]
fn description_enter_and_cr_paste_preserve_newlines_until_ctrl_s_creates() {
    let mut state = demo_state();
    type_keys(&mut state, "c");
    press(&mut state, KeyCode::Enter);
    assert!(state
        .toasts
        .current()
        .unwrap()
        .message
        .contains("Issue title is required"));
    assert!(state.take_effects().is_empty());
    type_keys(&mut state, "Multiline");
    press(&mut state, KeyCode::Tab);
    type_keys(&mut state, "first");
    press(&mut state, KeyCode::Enter);
    type_keys(&mut state, "second");
    handle_key_event(&mut state, KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
    handle_paste_event(&mut state, "third\r\nfourth\rfifth");
    assert!(state.take_effects().is_empty());
    let screen = buffer_to_text(&draw(&mut state, 100, 26));
    assert!(screen.contains("Priority: No priority"));
    assert!(screen.contains("Enter New line · Ctrl+S Create · Tab Next · ^U Clear · Esc Close"));
    ctrl(&mut state, 's');
    assert!(matches!(
        state.take_effects().as_slice(),
        [UiEffect::CreateIssue(request, _)]
            if request.title == "Multiline" && request.priority == Some(0)
                && request.description.as_deref() == Some("first\nsecond\nthird\nfourth\nfifth")
    ));
}

#[test]
fn title_enter_creates_with_no_priority() {
    let mut state = demo_state();
    type_keys(&mut state, "cTitle only");
    press(&mut state, KeyCode::Enter);
    assert!(matches!(
        state.take_effects().as_slice(),
        [UiEffect::CreateIssue(request, _)] if request.title == "Title only"
            && request.priority == Some(0) && request.description.is_none()
    ));
}

#[test]
fn comment_enter_and_cr_paste_keep_the_tail_visible_and_ctrl_s_posts() {
    let mut state = demo_state();
    type_keys(&mut state, "mBeginning");
    press(&mut state, KeyCode::Enter);
    let paste = format!("{}Last line", "Middle\r\nMiddle\r".repeat(12));
    handle_paste_event(&mut state, &paste);
    assert!(state.take_effects().is_empty());
    let screen = buffer_to_text(&draw(&mut state, 60, 20));
    assert!(screen.contains("Last line▏"));
    assert!(!screen.contains("Beginning"));
    assert!(screen.contains("Ctrl+S Post Comment"));
    ctrl(&mut state, 's');
    let expected = format!("Beginning\n{}Last line", "Middle\n".repeat(24));
    assert!(matches!(
        state.take_effects().as_slice(),
        [UiEffect::AddComment { body, .. }] if *body == expected
    ));
}

#[test]
fn focused_title_prompt_and_wrapped_description_show_the_cursor_tail() {
    let mut state = demo_state();
    type_keys(&mut state, "c");
    let long_input = format!("{}ENDMARK", "한글".repeat(40));
    handle_paste_event(&mut state, &long_input);
    assert!(buffer_to_text(&draw(&mut state, 60, 20)).contains("ENDMARK▏"));
    press(&mut state, KeyCode::Tab);
    let description = format!("First hidden line\n{}ENDMARK", "Some text\n".repeat(24));
    handle_paste_event(&mut state, &description);
    let screen = buffer_to_text(&draw(&mut state, 60, 20));
    assert!(screen.contains("ENDMARK▏"));
    assert!(!screen.contains("First hidden line"));
    press(&mut state, KeyCode::Enter);
    let screen = buffer_to_text(&draw(&mut state, 60, 20));
    assert!(screen.contains("ENDMARK"));
    assert!(screen.contains(" Some text"));
    assert!(screen.contains("  ▏"));
    assert!(!screen.contains("ENDMARK▏"));
    close_modal(&mut state, "Esc");

    type_keys(&mut state, "S");
    handle_paste_event(&mut state, &long_input);
    assert!(buffer_to_text(&draw(&mut state, 60, 20)).contains("ENDMARK▏"));
}

#[test]
fn create_drafts_survive_each_close_path_and_trigger_quit_confirmation() {
    for method in ["Esc", "Ctrl+C", "backdrop"] {
        let mut state = demo_state();
        type_keys(&mut state, "c");
        press(&mut state, KeyCode::BackTab);
        press(&mut state, KeyCode::BackTab);
        press(&mut state, KeyCode::Right);
        close_modal(&mut state, method);
        assert_eq!(
            state.toasts.current().unwrap().message,
            "Draft saved · press c to resume (^U clears)"
        );
        press(&mut state, KeyCode::Esc);
        type_keys(&mut state, "q");
        assert!(matches!(state.overlay, OverlayState::ConfirmQuit { .. }));
        press(&mut state, KeyCode::Esc);
        type_keys(&mut state, "c");
        let OverlayState::CreateIssue(draft) = &state.overlay else {
            panic!("restored create draft");
        };
        assert_eq!(draft.field, CreateField::Template);
        assert_eq!(draft.template_id.as_deref(), Some("tpl-bug"));
        assert_eq!(draft.title, "Report a bug");
        assert_eq!(draft.priority, 2);
        assert!(state
            .toasts
            .current()
            .unwrap()
            .message
            .contains("Draft restored"));
        ctrl(&mut state, 'u');
        assert!(matches!(&state.overlay, OverlayState::CreateIssue(draft) if
            draft.title.is_empty() && draft.description.is_empty() && draft.template_id.is_none()
                && draft.labels.is_none() && draft.priority == 0));
        close_modal(&mut state, method);
        ctrl(&mut state, 'c');
        assert!(state.should_quit && state.create_draft.is_none());
    }
}

#[test]
fn escape_shows_ascii_draft_toast_after_multiline_paste_and_after_reopening() {
    let mut state = TuiState::new_demo("linear-dark", false, true);
    type_keys(&mut state, "cTitle");
    press(&mut state, KeyCode::Tab);
    handle_paste_event(&mut state, "first\r\nsecond");
    for _ in 0..2 {
        assert!(matches!(&state.overlay, OverlayState::CreateIssue(draft) if
            draft.field == CreateField::Description && draft.title == "Title"
                && draft.description == "first\nsecond"));
        close_modal(&mut state, "Esc");
        assert!(buffer_to_text(&draw(&mut state, 100, 26))
            .contains("Draft saved | press c to resume (^U clears)"));
        type_keys(&mut state, "c");
    }
}

#[test]
fn new_comment_drafts_survive_each_close_path_and_restore_for_the_same_issue() {
    for method in ["Esc", "Ctrl+C", "backdrop"] {
        let mut state = demo_state();
        state.select_issue("iss-eng-1");
        type_keys(&mut state, "mDraft");
        close_modal(&mut state, method);
        state.select_issue("iss-eng-2");
        type_keys(&mut state, "m");
        assert!(
            matches!(&state.overlay, OverlayState::CommentComposer(draft) if
            draft.issue_id == "iss-eng-2" && draft.body.is_empty())
        );
        close_modal(&mut state, method);
        type_keys(&mut state, "q");
        assert!(matches!(state.overlay, OverlayState::ConfirmQuit { .. }));
        press(&mut state, KeyCode::Esc);
        state.select_issue("iss-eng-1");
        type_keys(&mut state, "m");
        assert!(
            matches!(&state.overlay, OverlayState::CommentComposer(draft) if
            draft.issue_id == "iss-eng-1" && draft.body == "Draft")
        );
        ctrl(&mut state, 'u');
        close_modal(&mut state, method);
        type_keys(&mut state, "q");
        assert!(state.should_quit && state.comment_draft.is_none());
    }
}

#[test]
fn confirming_draft_discard_by_key_or_mouse_still_waits_for_writes() {
    for mouse in [false, true] {
        let mut state = demo_state();
        type_keys(&mut state, "cDraft");
        press(&mut state, KeyCode::Esc);
        state.push_effect(UiEffect::SaveTheme("linear-dark".into()));
        type_keys(&mut state, "q");
        assert!(matches!(state.overlay, OverlayState::ConfirmQuit { .. }));
        if mouse {
            draw(&mut state, 100, 26);
            let button = state
                .hitmap
                .find_rect(|hit| *hit == HitTarget::Button(ButtonId::ConfirmOk))
                .unwrap();
            handle_mouse_event(
                &mut state,
                MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column: button.x,
                    row: button.y,
                    modifiers: KeyModifiers::NONE,
                },
            );
        } else {
            press(&mut state, KeyCode::Enter);
        }
        assert!(state.quitting && !state.should_quit);
        assert!(buffer_to_text(&draw(&mut state, 100, 26))
            .contains("Saving 1 change(s)… q/Ctrl+C again: quit without saving"));
    }
}
