use std::sync::Arc;

use linear_cli::{
    service::{LinearService, UpdateIssueRequest},
    tui::effects::{apply_async_result, AsyncResult},
    ui::{
        action::{execute_action_id, handle_paste_event},
        registry::{build_palette_entries, LinearActionId},
        state::{DetailRequest, FocusPane, OverlayState, TuiState, UiEffect},
    },
};
use ratatui::crossterm::event::KeyCode;

use crate::support::{buffer_to_text, ctrl, demo_state, draw, press, type_keys};

fn issue_state() -> TuiState {
    let mut state = demo_state();
    state.select_issue("iss-eng-1");
    state
}

#[tokio::test]
async fn activity_and_resolved_thread_snapshot() {
    let mut state = issue_state();
    let service = Arc::new(LinearService::demo().unwrap());
    let mut active = Some(Arc::clone(&service));

    type_keys(&mut state, "M");
    let OverlayState::ListPicker { option_ids, .. } = &state.overlay else {
        panic!("comment actions")
    };
    assert_eq!(option_ids.last().unwrap(), "resolve:cmt-1");
    press(&mut state, KeyCode::Char('5'));
    press(&mut state, KeyCode::Enter);
    assert!(state.take_effects().iter().any(|effect| matches!(effect,
        UiEffect::Detail { request: DetailRequest::SetCommentResolved { comment_id, resolved: true }, .. }
        if comment_id == "cmt-1"
    )));
    service.set_comment_resolved("cmt-1", true).await.unwrap();
    state.apply_issue_detail(service.get_issue("ENG-1").await.unwrap());

    service
        .update_issue(
            "ENG-1",
            &UpdateIssueRequest {
                priority: Some(4),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let mut entries = service.get_issue_history("ENG-1", 5).await.unwrap();
    assert_eq!(entries[0].changes, ["Changed priority: Urgent → Low"]);
    entries[0].created_at = "2026-12-01T09:00:00Z".into();
    type_keys(&mut state, "I");
    assert!(state
        .take_effects()
        .iter()
        .any(|effect| matches!(effect, UiEffect::LoadIssueHistory(id) if id == "iss-eng-1")));
    apply_async_result(
        &mut state,
        &mut active,
        AsyncResult::IssueHistoryLoaded("iss-eng-1".into(), Ok(entries)),
    );
    let text = buffer_to_text(&draw(&mut state, 120, 44));
    assert!(text.contains("Activity") && text.contains("[Resolved]"));
    insta::assert_snapshot!("activity_and_resolved_thread_120x44", text);

    type_keys(&mut state, "I");
    assert!(!buffer_to_text(&draw(&mut state, 120, 44)).contains("Activity  [I: hide]"));
    type_keys(&mut state, "M");
    let OverlayState::ListPicker { option_ids, .. } = &state.overlay else {
        panic!("comment actions")
    };
    assert_eq!(option_ids.last().unwrap(), "unresolve:cmt-1");
}

#[test]
fn template_prefills_fields_and_submits_defaults() {
    let mut state = issue_state();
    type_keys(&mut state, "c");
    press(&mut state, KeyCode::BackTab);
    press(&mut state, KeyCode::BackTab);
    press(&mut state, KeyCode::Right);
    let text = buffer_to_text(&draw(&mut state, 100, 26));
    assert!(text.contains("Bug report") && text.contains("Labels:   bug"));
    insta::assert_snapshot!("create_from_template_100x26", text);
    ctrl(&mut state, 's');
    let effects = state.take_effects();
    let request = effects
        .iter()
        .find_map(|effect| match effect {
            UiEffect::CreateIssue(request, _) => Some(request),
            _ => None,
        })
        .expect("create request");
    assert_eq!(request.template_id.as_deref(), Some("tpl-bug"));
    assert_eq!(request.title, "Report a bug");
    assert!(request
        .description
        .as_ref()
        .unwrap()
        .contains("Steps to reproduce"));
    assert_eq!(request.priority, Some(2));
    assert_eq!(request.labels.as_deref(), Some(&["lbl-bug".to_owned()][..]));
}

#[test]
fn mention_completion_inserts_plain_profile_url_without_submitting() {
    let mut state = issue_state();
    type_keys(&mut state, "mHi @mi");
    let text = buffer_to_text(&draw(&mut state, 100, 26));
    assert!(text.contains("@Minji Park") && !text.contains("@Alex Kim"));
    insta::assert_snapshot!("mention_autocomplete_100x26", text);
    press(&mut state, KeyCode::Enter);
    assert!(state.take_effects().is_empty());
    assert!(
        matches!(&state.overlay, OverlayState::CommentComposer(modal)
        if modal.body == "Hi https://linear.app/bitefoundry-demo/profiles/minji-park ")
    );
    type_keys(&mut state, "and @");
    press(&mut state, KeyCode::Esc);
    assert!(
        matches!(&state.overlay, OverlayState::CommentComposer(modal) if modal.mention_selection.is_none())
    );
    type_keys(&mut state, "Ju");
    ctrl(&mut state, 's');
    assert!(state.take_effects().iter().any(|effect| matches!(effect,
        UiEffect::AddComment { body, .. } if body.ends_with("and @Ju")
    )));
}

#[tokio::test]
async fn go_branch_and_attach_file_work_through_the_demo_service() {
    let mut state = issue_state();
    type_keys(&mut state, "g.");
    assert!(state
        .take_effects()
        .iter()
        .any(|effect| matches!(effect, UiEffect::CurrentBranchIssue { quiet: false })));
    assert!(build_palette_entries(FocusPane::Main)
        .1
        .contains(&LinearActionId::GoCurrentBranch));
    execute_action_id(&mut state, LinearActionId::GoCurrentBranch);
    assert!(state
        .take_effects()
        .iter()
        .any(|effect| matches!(effect, UiEffect::CurrentBranchIssue { quiet: false })));
    let service = Arc::new(LinearService::demo().unwrap());
    let issue = service
        .current_branch_issue(Some("demo/eng-2"))
        .await
        .unwrap();
    let mut active = Some(Arc::clone(&service));
    apply_async_result(
        &mut state,
        &mut active,
        AsyncResult::CurrentBranchLoaded {
            quiet: false,
            result: Ok(Box::new(issue)),
        },
    );
    assert_eq!(state.selected_issue().unwrap().identifier, "ENG-2");
    assert_eq!(state.focus, FocusPane::Detail);

    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("disk attachment.txt");
    std::fs::write(&file, b"demo upload").unwrap();
    type_keys(&mut state, "A");
    press(&mut state, KeyCode::Enter);
    handle_paste_event(&mut state, &format!("\"{}\"", file.display()));
    press(&mut state, KeyCode::Enter);
    let effects = state.take_effects();
    let (id, path) = effects
        .iter()
        .find_map(|effect| match effect {
            UiEffect::Detail {
                issue_id,
                request: DetailRequest::AttachFile(path),
                ..
            } => Some((issue_id, path)),
            _ => None,
        })
        .expect("file attachment request");
    assert_eq!(path, &file);
    let attached = service.upload_attachment(id, path, None).await.unwrap();
    assert_eq!(attached.title, "disk attachment.txt");
    state.apply_issue_detail(service.get_issue(id).await.unwrap());
    type_keys(&mut state, "A");
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("disk attachment.txt") && text.contains("+ Link URL"));
}
