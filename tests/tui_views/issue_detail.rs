//! Inspector power features: property prompts, relations, attachments, comment threads,
//! and reactions (Wave L2-2c).

use ratatui::crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use linear_cli::{
    models::{IssueReaction, IssueRelationKind, LinearComment},
    tui::effects::{apply_async_result, AsyncResult},
    ui::{
        action::handle_mouse_event,
        hitmap::HitTarget,
        state::{
            CommentTarget, DetailRequest, FocusPane, OverlayState, PickerKind, TuiState, UiEffect,
        },
    },
};

use crate::support::{buffer_to_text, ctrl, demo_state, draw, press, type_keys};

/// Demo state with `identifier` selected in All Issues.
fn state_on(identifier: &str) -> TuiState {
    let mut state = demo_state();
    let idx = state
        .visible_issues()
        .iter()
        .position(|i| i.identifier == identifier)
        .expect("demo issue");
    state.selected_issue_idx = idx;
    state
}

fn detail_requests(state: &mut TuiState) -> Vec<(String, DetailRequest)> {
    state
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            UiEffect::Detail {
                issue_id, request, ..
            } => Some((issue_id, request)),
            _ => None,
        })
        .collect()
}

fn picker_kind(state: &TuiState) -> Option<PickerKind> {
    match &state.overlay {
        OverlayState::ListPicker { kind, .. } => Some(*kind),
        _ => None,
    }
}

fn picker_rows(state: &TuiState) -> usize {
    match &state.overlay {
        OverlayState::ListPicker { state, .. } => state.items.len(),
        _ => 0,
    }
}

fn click(state: &mut TuiState, target: HitTarget) {
    let row = state
        .hitmap
        .find_rect(|t| *t == target)
        .expect("clickable inspector row");
    let event = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: row.x + 4,
        row: row.y,
        modifiers: KeyModifiers::NONE,
    };
    let _ = handle_mouse_event(state, event);
}

#[test]
fn refreshed_detail_renders_new_children_and_clears_truncation_notice() {
    let mut state = state_on("ENG-2");
    let mut detail = state.selected_issue_detail().unwrap();
    let mut new_child = detail.sub_issues[0].clone();
    new_child.id = "new-child".into();
    new_child.identifier = "ENG-101".into();
    detail.sub_issues.push(new_child);
    detail.truncated_collections.push("comments".into());
    state.apply_issue_detail(detail.clone());
    let text = buffer_to_text(&draw(&mut state, 140, 60));
    assert!(text.contains("Truncated collections: comments"), "{text}");
    assert!(
        text.contains("Sub-issues (3)") && text.contains("ENG-101"),
        "{text}"
    );
    detail.truncated_collections.clear();
    detail.sub_issues.pop();
    state.apply_issue_detail(detail);
    let text = buffer_to_text(&draw(&mut state, 140, 60));
    assert!(!text.contains("Truncated collections"));
    assert!(text.contains("Sub-issues (2)"));
}

#[test]
fn snapshot_issue_detail_sections_100x44() {
    let mut state = state_on("ENG-2");
    type_keys(&mut state, "D2026-12-24");
    press(&mut state, KeyCode::Enter);
    state
        .comments_by_issue
        .get_mut("iss-eng-2")
        .expect("ENG-2 comments")
        .push(LinearComment {
            id: "cmt-reply".into(),
            issue_id: "iss-eng-2".into(),
            body: "Agreed. Shipping it with the next sync build.".into(),
            user_id: Some("usr-minji".into()),
            user_name: Some("Minji Park".into()),
            created_at: "2026-11-29T11:00:00Z".into(),
            updated_at: "2026-11-29T11:30:00Z".into(),
            parent_id: Some("cmt-2".into()),
            edited_at: Some("2026-11-29T11:30:00Z".into()),
            resolved_at: None,
            resolving_user_name: None,
        });
    state
        .extras_by_issue
        .get_mut("iss-eng-2")
        .expect("ENG-2 extras")
        .reactions
        .push(IssueReaction {
            id: "rxn-reply".into(),
            issue_id: "iss-eng-2".into(),
            comment_id: Some("cmt-reply".into()),
            emoji: "rocket".into(),
            user_id: Some("usr-alex".into()),
            user_name: Some("Alex Kim".into()),
        });
    state.detail_cache.clear();
    press(&mut state, KeyCode::Enter);
    type_keys(&mut state, "z");
    state.toasts.clear();
    let buf = draw(&mut state, 100, 44);
    insta::assert_snapshot!("issue_detail_sections_100x44", buffer_to_text(&buf));
}

#[test]
fn snapshot_due_date_prompt_80x24() {
    let mut state = state_on("ENG-1");
    type_keys(&mut state, "D2026-12");
    let buf = draw(&mut state, 80, 24);
    insta::assert_snapshot!("due_date_prompt_80x24", buffer_to_text(&buf));
    assert!(!state.has_active_spinner());
}

#[test]
fn prompts_set_due_date_and_estimate_and_create_a_sub_issue() {
    let mut state = state_on("ENG-1");

    // A malformed date keeps the prompt open; a valid one is applied at once.
    type_keys(&mut state, "D2026-13-40");
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.overlay, OverlayState::Prompt(_)));
    for _ in 0..5 {
        press(&mut state, KeyCode::Backspace);
    }
    type_keys(&mut state, "12-24");
    press(&mut state, KeyCode::Enter);
    assert!(!state.overlay.is_open());
    let issue = state.selected_issue().expect("selected issue");
    assert_eq!(issue.due_date.as_deref(), Some("2026-12-24"));

    // The team-scale estimate picker starts from the current value.
    type_keys(&mut state, "E");
    let OverlayState::ListPicker {
        kind,
        state: picker,
        option_ids,
        ..
    } = &state.overlay
    else {
        panic!("estimate picker");
    };
    assert_eq!(*kind, PickerKind::Estimate);
    assert_eq!(option_ids[picker.selected], "2");
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.selected_issue().expect("issue").estimate, Some(5.0));

    // An empty due date clears it.
    type_keys(&mut state, "D");
    for _ in 0..10 {
        press(&mut state, KeyCode::Backspace);
    }
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.selected_issue().expect("issue").due_date, None);

    type_keys(&mut state, "SWrite the migration test");
    press(&mut state, KeyCode::Enter);

    let effects = state.take_effects();
    let patches: Vec<_> = effects
        .iter()
        .filter_map(|effect| match effect {
            UiEffect::UpdateIssue { patch, .. } => {
                Some((patch.due_date.as_deref(), patch.estimate))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        patches,
        [
            (Some("2026-12-24"), None),
            (None, Some(5.0)),
            (Some(""), None)
        ]
    );
    let created = effects.iter().find_map(|effect| match effect {
        UiEffect::CreateIssue(req, _) => Some(req),
        _ => None,
    });
    let created = created.expect("sub-issue request");
    assert_eq!(created.title, "Write the migration test");
    assert_eq!(created.team, "ENG");
    assert_eq!(created.parent.as_deref(), Some("iss-eng-1"));
}

#[test]
fn relation_picker_links_by_identifier_and_unlinks() {
    let mut state = state_on("ENG-1");

    type_keys(&mut state, "Rj");
    assert_eq!(picker_kind(&state), Some(PickerKind::Relation));
    assert_eq!(
        picker_rows(&state),
        5,
        "four kinds and the existing relation"
    );
    press(&mut state, KeyCode::Enter);
    type_keys(&mut state, "eng-3");
    press(&mut state, KeyCode::Enter);

    type_keys(&mut state, "Rjjjj");
    press(&mut state, KeyCode::Enter);

    assert_eq!(
        detail_requests(&mut state),
        [
            (
                "iss-eng-1".to_string(),
                DetailRequest::Link {
                    kind: IssueRelationKind::BlockedBy,
                    other: "eng-3".into()
                }
            ),
            (
                "iss-eng-1".to_string(),
                DetailRequest::Unlink {
                    relation_id: "rel-1".into()
                }
            ),
        ]
    );
}

#[test]
fn comment_actions_reply_react_edit_and_delete_an_own_comment() {
    // ENG-1 has one comment, written by the demo viewer, so `M` goes straight to its actions.
    let mut state = state_on("ENG-1");

    type_keys(&mut state, "M");
    assert_eq!(picker_kind(&state), Some(PickerKind::CommentAction));
    assert_eq!(picker_rows(&state), 5);
    press(&mut state, KeyCode::Enter);
    let OverlayState::CommentComposer(modal) = &state.overlay else {
        panic!("reply composer");
    };
    assert_eq!(modal.target, CommentTarget::Reply("cmt-1".into()));
    type_keys(&mut state, "ok");
    ctrl(&mut state, 's');

    type_keys(&mut state, "Mj");
    press(&mut state, KeyCode::Enter);
    assert_eq!(picker_kind(&state), Some(PickerKind::Reaction));
    press(&mut state, KeyCode::Enter);

    type_keys(&mut state, "Mjj");
    press(&mut state, KeyCode::Enter);
    let OverlayState::CommentComposer(modal) = &state.overlay else {
        panic!("edit composer");
    };
    assert!(modal.body.starts_with("Confirmed against live Linear API"));
    type_keys(&mut state, "!");
    ctrl(&mut state, 's');

    type_keys(&mut state, "Mjjj");
    press(&mut state, KeyCode::Enter);
    assert!(matches!(
        state.overlay,
        OverlayState::ConfirmDeleteComment { .. }
    ));
    type_keys(&mut state, "Y");
    assert!(!state.overlay.is_open());

    let requests = detail_requests(&mut state);
    assert!(requests.iter().all(|(issue_id, _)| issue_id == "iss-eng-1"));
    let requests: Vec<DetailRequest> = requests.into_iter().map(|(_, r)| r).collect();
    assert_eq!(requests.len(), 4);
    assert_eq!(
        requests[0],
        DetailRequest::Reply {
            comment_id: "cmt-1".into(),
            body: "ok".into()
        }
    );
    assert_eq!(
        requests[1],
        DetailRequest::React {
            comment_id: Some("cmt-1".into()),
            emoji: "👍".into()
        }
    );
    assert!(matches!(
        &requests[2],
        DetailRequest::EditComment { comment_id, body } if comment_id == "cmt-1" && body.ends_with('!')
    ));
    assert_eq!(
        requests[3],
        DetailRequest::DeleteComment {
            comment_id: "cmt-1".into()
        }
    );
}

#[test]
fn comment_picker_lists_threads_and_hides_edit_for_other_authors() {
    // ENG-2 has two comments; the first one is Jordan's, not the viewer's.
    let mut state = state_on("ENG-2");
    type_keys(&mut state, "M");
    assert_eq!(picker_kind(&state), Some(PickerKind::Comment));
    assert_eq!(picker_rows(&state), 2);
    press(&mut state, KeyCode::Enter);
    assert_eq!(picker_kind(&state), Some(PickerKind::CommentAction));
    assert_eq!(picker_rows(&state), 3, "reply, react, and resolve");
}

#[test]
fn reacting_twice_with_the_same_emoji_removes_the_reaction() {
    let mut state = state_on("ENG-1");
    type_keys(&mut state, "+j");
    press(&mut state, KeyCode::Enter);
    assert_eq!(
        detail_requests(&mut state),
        [(
            "iss-eng-1".to_string(),
            DetailRequest::React {
                comment_id: None,
                emoji: "🎉".into()
            }
        )]
    );

    // The write lands: the cache now holds the viewer's reaction under Linear's shortcode.
    let mut detail = state.selected_issue_detail().expect("detail");
    detail.reactions.push(IssueReaction {
        id: "rxn-mine".into(),
        issue_id: "iss-eng-1".into(),
        comment_id: None,
        emoji: "tada".into(),
        user_id: Some("usr-alex".into()),
        user_name: Some("Alex Kim".into()),
    });
    apply_async_result(
        &mut state,
        &mut None,
        AsyncResult::IssueDetailLoaded {
            task_id: "detail:iss-eng-1".into(),
            done: Some("Reaction added"),
            result: Ok(Box::new(detail)),
        },
    );
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("Reactions :tada: 2"), "{text}");

    type_keys(&mut state, "+j");
    press(&mut state, KeyCode::Enter);
    assert_eq!(
        detail_requests(&mut state),
        [(
            "iss-eng-1".to_string(),
            DetailRequest::Unreact {
                reaction_id: "rxn-mine".into()
            }
        )]
    );
}

#[test]
fn failed_detail_request_leaves_the_issue_as_it_was() {
    let mut state = state_on("ENG-1");
    let before = state.selected_issue_detail();
    apply_async_result(
        &mut state,
        &mut None,
        AsyncResult::IssueDetailLoaded {
            task_id: "detail:iss-eng-1".into(),
            done: Some("Relation added"),
            result: Err((anyhow::anyhow!("Issue not found: ENG-99"), None)),
        },
    );
    assert_eq!(state.selected_issue_detail(), before);
}

#[test]
fn opening_an_issue_refreshes_it_when_signed_in_and_never_in_the_demo() {
    let mut state = state_on("ENG-1");
    press(&mut state, KeyCode::Enter);
    assert!(detail_requests(&mut state).is_empty());

    let mut state = state_on("ENG-1");
    state.demo_mode = false;
    press(&mut state, KeyCode::Enter);
    assert_eq!(
        detail_requests(&mut state),
        [("iss-eng-1".to_string(), DetailRequest::Refresh)]
    );
}

#[test]
fn branch_name_is_copied_and_attachments_open_from_keys_and_mouse() {
    let mut state = state_on("ENG-1");
    type_keys(&mut state, "yb");
    let effects = state.take_effects();
    assert!(effects
        .iter()
        .any(|e| matches!(e, UiEffect::CopyClipboard(text) if text == "demo/eng-1")));

    type_keys(&mut state, "Ajjj");
    assert_eq!(picker_kind(&state), Some(PickerKind::Attachment));
    press(&mut state, KeyCode::Enter);

    let _ = draw(&mut state, 120, 36);
    click(&mut state, HitTarget::DetailAttachment(0));

    let urls: Vec<String> = state
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            UiEffect::OpenUrl(url) => Some(url),
            _ => None,
        })
        .collect();
    assert_eq!(
        urls,
        [
            "https://linear.app/developers/graphql",
            "https://github.com/bitefoundry-demo/linear/pull/42"
        ]
    );
}

#[test]
fn clicking_a_sub_issue_selects_it() {
    let mut state = state_on("ENG-2");
    let _ = draw(&mut state, 120, 36);
    let first = state.selected_issue_detail().expect("detail").sub_issues[0].clone();
    click(&mut state, HitTarget::DetailSubIssue(0));
    let selected = state.selected_issue().expect("selected issue");
    assert_eq!(selected.id, first.id);
    assert_eq!(selected.parent_identifier.as_deref(), Some("ENG-2"));
}

#[test]
fn wheel_over_a_sub_issue_scrolls_detail_without_selecting_another_issue() {
    let mut state = state_on("ENG-2");
    draw(&mut state, 120, 36);
    let row = state
        .hitmap
        .find_rect(|t| *t == HitTarget::DetailSubIssue(0))
        .unwrap();
    assert!(state.detail_max_scroll > 0);

    assert!(handle_mouse_event(
        &mut state,
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: row.x + 4,
            row: row.y,
            modifiers: KeyModifiers::NONE,
        },
    ));
    assert_eq!(state.detail_scroll, 3.min(state.detail_max_scroll));
    assert_eq!(state.selected_issue().unwrap().identifier, "ENG-2");
}

#[test]
fn markdown_detail_shows_tasks_and_empty_alt_images_after_an_unclosed_comment() {
    let mut state = state_on("ENG-1");
    let issue = state
        .issues
        .iter_mut()
        .find(|issue| issue.id == "iss-eng-1")
        .unwrap();
    issue.description = Some(
        concat!(
            "Heading <!-- unclosed\n\n- [x] done\n  - [ ] todo\n\n",
            "![](https://uploads.linear.app/a/shot.png)\n\n",
            "`![](https://uploads.linear.app/a/literal.png)`",
        )
        .into(),
    );
    state.focus = FocusPane::Detail;
    state.zoomed_pane = Some(FocusPane::Detail);
    let rendered = buffer_to_text(&draw(&mut state, 120, 36));
    for expected in [
        "Heading unclosed",
        "[x] done",
        "[ ] todo",
        "[image: shot.png]",
        "![](https://uploads.linear.app/a/literal.png)",
    ] {
        assert!(
            rendered.contains(expected),
            "missing {expected:?}\n{rendered}"
        );
    }
    let column = |needle| rendered.lines().find_map(|line| line.find(needle)).unwrap();
    assert_eq!(column("[ ] todo"), column("[x] done") + 2);
}

#[test]
fn unchanged_edit_leaves_no_draft_and_changed_edit_and_reply_restore() {
    let mut state = state_on("ENG-1");
    type_keys(&mut state, "Mjj");
    press(&mut state, KeyCode::Enter);
    assert!(
        matches!(&state.overlay, OverlayState::CommentComposer(modal)
        if modal.target == CommentTarget::Edit("cmt-1".into()))
    );
    press(&mut state, KeyCode::Esc);
    assert!(state.comment_draft.is_none());

    for (picker, target) in [
        ("Mjj", CommentTarget::Edit("cmt-1".into())),
        ("M", CommentTarget::Reply("cmt-1".into())),
    ] {
        let open = |state: &mut TuiState| {
            type_keys(state, picker);
            press(state, KeyCode::Enter);
        };
        open(&mut state);
        type_keys(&mut state, "draft!");
        press(&mut state, KeyCode::Esc);
        let draft = state.comment_draft.as_ref().unwrap();
        assert_eq!(draft.target, target);
        let expected = draft.body.clone();
        open(&mut state);
        assert!(
            matches!(&state.overlay, OverlayState::CommentComposer(modal)
            if modal.target == target && modal.body == expected)
        );
        assert!(state.comment_draft.is_none());
        ctrl(&mut state, 'u');
        press(&mut state, KeyCode::Esc);
    }
}

#[test]
fn v_opens_the_first_web_image_then_falls_back_to_the_first_web_attachment() {
    let mut state = state_on("ENG-1");
    let mut detail = state.selected_issue_detail().unwrap();
    let attachment = detail.attachments.first().unwrap().url.clone();
    let image = "https://example.org/first.png";
    let markdown = format!(
        "![local](file:///local.png) ![first]({image}) ![next](https://example.org/next.png)"
    );
    for (description, expected) in [
        (markdown.as_str(), image),
        ("![local](file:///local.png)", attachment.as_str()),
    ] {
        detail.issue.description = Some(description.into());
        state.apply_issue_detail(detail.clone());
        type_keys(&mut state, "v");
        assert!(!state.overlay.is_open());
        assert!(state
            .take_effects()
            .iter()
            .any(|e| matches!(e, UiEffect::OpenUrl(url) if url == expected)));
    }
}

#[test]
fn clicking_rendered_palette_and_scrolled_picker_rows_activates_the_displayed_item() {
    let mut state = demo_state();
    let click_text = |state: &mut TuiState, label: &str| {
        let text = buffer_to_text(&draw(state, 112, 32));
        let (row, line) = text
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(label))
            .expect(label);
        let col = line[..line.find(label).unwrap()].chars().count();
        handle_mouse_event(
            state,
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: col as u16,
                row: row as u16,
                modifiers: KeyModifiers::NONE,
            },
        );
    };
    ctrl(&mut state, 'k');
    click_text(&mut state, "Create new issue");
    assert!(matches!(state.overlay, OverlayState::CreateIssue(_)));
    press(&mut state, KeyCode::Esc);
    state.open_property_picker(PickerKind::Priority);
    let OverlayState::ListPicker {
        state: list,
        option_ids,
        ..
    } = &mut state.overlay
    else {
        panic!("priority picker")
    };
    list.items = (0..24)
        .map(|i| bitefoundry_tui_chrome::ListModalItem::new(format!("Choice {i:02}"), ""))
        .collect();
    *option_ids = (0..24).map(|i| (i % 5).to_string()).collect();
    list.select(23);
    click_text(&mut state, "[Esc] Close");
    assert!(matches!(state.overlay, OverlayState::ListPicker { .. }));
    // With 16 visible rows, the first row is the ninth choice.
    click_text(&mut state, "Choice 08");
    assert!(!state.overlay.is_open());
    assert_eq!(state.selected_issue().unwrap().priority, 3);
}

/// The inspector's first line: identifier and team key of the selected issue.
fn inspector_header(state: &TuiState) -> String {
    let issue = state.selected_issue().expect("selected issue");
    format!("{}  [{}]", issue.identifier, issue.team_key)
}

#[test]
fn inspector_follows_each_frame_selection_and_detail_change() {
    let mut state = demo_state();
    state.focus = FocusPane::Main;
    let first = inspector_header(&state);
    assert!(buffer_to_text(&draw(&mut state, 120, 36)).contains(&first));

    // The list draws a new selection; the inspector drawn after it follows.
    press(&mut state, KeyCode::Down);
    let second = inspector_header(&state);
    assert_ne!(first, second);
    assert!(buffer_to_text(&draw(&mut state, 120, 36)).contains(&second));

    // A realtime insert at the front of the issues shifts every index between frames.
    let mut inserted = state.issues[0].clone();
    inserted.id = "iss-inserted".into();
    inserted.identifier = "ENG-900".into();
    state.issues.insert(0, inserted);
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains(&inspector_header(&state)), "{text}");

    // New comments and sub-issues of the shown issue rebuild its cached lines.
    let issue = state.selected_issue().unwrap();
    let mut child = issue.clone();
    child.id = "iss-child".into();
    child.identifier = "ENG-901".into();
    child.title = "Freshly added sub-issue".into();
    child.parent_id = Some(issue.id.clone());
    state.issues.push(child);
    state
        .comments_by_issue
        .entry(issue.id.clone())
        .or_default()
        .push(LinearComment {
            id: "cmt-new".into(),
            issue_id: issue.id.clone(),
            body: "Freshly added comment".into(),
            user_id: None,
            user_name: Some("Minji Park".into()),
            created_at: "2026-12-01T09:00:00Z".into(),
            updated_at: "2026-12-01T09:00:00Z".into(),
            parent_id: None,
            edited_at: None,
            resolved_at: None,
            resolving_user_name: None,
        });
    let text = buffer_to_text(&draw(&mut state, 120, 80));
    assert!(text.contains("Freshly added sub-issue"), "{text}");
    assert!(text.contains("Freshly added comment"), "{text}");

    // The board picks its own card for the inspector.
    state.view_mode = linear_cli::ui::state::ViewMode::Board;
    state.board_col = 1;
    let text = buffer_to_text(&draw(&mut state, 200, 40));
    assert!(text.contains(&inspector_header(&state)), "{text}");
}
