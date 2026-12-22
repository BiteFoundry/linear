use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::{sync::oneshot, time::timeout};

use super::*;
use crate::{
    service::UpdateIssueRequest,
    tui::spawn::spawn_create_issue,
    ui::{
        action::{handle_key_event, handle_paste_event},
        NavItem, UiEffect,
    },
};

fn demo_state() -> TuiState {
    TuiState::new_demo("linear-dark", false, false)
}

fn press(state: &mut TuiState, code: KeyCode, modifiers: KeyModifiers) {
    handle_key_event(state, KeyEvent::new(code, modifiers));
}

#[tokio::test]
async fn create_and_quit_in_the_same_event_batch_drains_the_queued_write() {
    let mut state = demo_state();
    state.jump_to_nav(|nav| *nav == NavItem::MyIssues);
    press(&mut state, KeyCode::Char('c'), KeyModifiers::NONE);
    handle_paste_event(&mut state, "Same-batch issue");
    let mut backlog = TermEventBacklog::new();
    for key in ['s', 'c'] {
        backlog.push(Event::Key(KeyEvent::new(
            KeyCode::Char(key),
            KeyModifiers::CONTROL,
        )));
    }
    process_event_batch(&mut state, &mut backlog, &mut false);
    assert!(backlog.is_empty());
    assert!(state.quitting);
    assert!(!state.should_quit);
    assert_eq!(state.queued_writes(), 1);

    let mut service = Some(Arc::new(LinearService::demo().unwrap()));
    let (write_tx, mut write_rx) = unbounded_channel();
    let effects: [UiEffect; 1] = state.take_effects().try_into().unwrap();
    let [UiEffect::CreateIssue(request, draft)] = effects else {
        panic!("expected one queued create");
    };
    assert_eq!(request.priority, Some(0));
    spawn_create_issue(&mut state, service.as_ref(), request, draft, &write_tx);
    let result = timeout(Duration::from_secs(5), write_rx.recv())
        .await
        .expect("create should send its result")
        .unwrap();
    apply_async_result(&mut state, &mut service, result);
    assert_eq!(state.my_issues_tab, 1);
    assert_eq!(state.selected_issue().unwrap().title, "Same-batch issue");
    assert_eq!(state.selected_issue().unwrap().priority, 0);
    assert!(state
        .toasts
        .current()
        .unwrap()
        .message
        .contains("showing Created tab"));
    assert!(poll_write(&mut state, &write_tx, &mut write_rx).is_none());
    assert!(state.should_quit);
}

#[tokio::test]
async fn an_in_flight_write_keeps_quit_pending_and_wakes_the_loop() {
    let mut state = demo_state();
    let (write_tx, mut write_rx) = unbounded_channel();
    let (_term_tx, mut term_rx) = unbounded_channel();
    let (_async_tx, mut async_rx) = unbounded_channel();
    let (release, released) = oneshot::channel();
    let sender = write_tx.clone();
    let task = tokio::spawn(async move {
        released.await.unwrap();
        sender
            .send(AsyncResult::ViewChanged(Ok(Box::new(
                crate::ui::state_favorites::ViewChange::RemovedFavorite("example".into()),
            ))))
            .unwrap();
    });
    assert_eq!(write_tx.strong_count(), 2);
    assert!(poll_write(&mut state, &write_tx, &mut write_rx).is_none());
    press(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(state.quitting && !state.should_quit);
    assert_eq!(state.pending_writes, 1);

    release.send(()).unwrap();
    let outcome = timeout(
        Duration::from_secs(5),
        wait_into_backlog(
            &mut term_rx,
            &mut async_rx,
            &mut write_rx,
            None,
            &mut TermEventBacklog::new(),
        ),
    )
    .await
    .expect("write result should wake the loop");
    let WaitOutcome::Async(result) = outcome else {
        panic!("expected write result")
    };
    task.await.unwrap();
    apply_async_result(&mut state, &mut None, *result);
    assert!(poll_write(&mut state, &write_tx, &mut write_rx).is_none());
    assert_eq!(state.pending_writes, 0);
    assert!(state.should_quit);
}

#[test]
fn second_quit_key_forces_exit_with_a_pending_write() {
    for (key, modifiers) in [('q', KeyModifiers::NONE), ('c', KeyModifiers::CONTROL)] {
        let mut state = demo_state();
        let (write_tx, mut write_rx) = unbounded_channel();
        let _in_flight = write_tx.clone();
        poll_write(&mut state, &write_tx, &mut write_rx);
        press(&mut state, KeyCode::Char('q'), KeyModifiers::NONE);
        assert!(state.quitting && !state.should_quit);
        press(&mut state, KeyCode::Char(key), modifiers);
        assert!(state.should_quit);
        assert_eq!(state.pending_writes, 1);
    }
}

#[test]
fn ctrl_c_exits_immediately_when_only_a_read_is_queued() {
    let mut state = demo_state();
    state.push_effect(UiEffect::SyncWorkspace { open_branch: false });
    press(&mut state, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(state.should_quit && !state.quitting);
    assert_eq!(state.queued_writes(), 0);
}

#[test]
fn buffered_write_failure_rolls_back_before_quit_can_settle() {
    let mut state = demo_state();
    let previous = state.selected_issue().unwrap();
    let priority = (previous.priority + 1) % 5;
    state.optimistic_update_issue(
        &previous.id,
        UpdateIssueRequest {
            priority: Some(priority),
            ..Default::default()
        },
        "Change priority",
    );
    assert_eq!(state.selected_issue().unwrap().priority, priority);
    state.request_quit();
    assert!(state.quitting && !state.should_quit);
    let effects: [UiEffect; 1] = state.take_effects().try_into().unwrap();
    let [UiEffect::UpdateIssue { prev_snapshot, .. }] = effects else {
        panic!("expected optimistic write");
    };
    let (write_tx, mut write_rx) = unbounded_channel();
    write_tx
        .send(AsyncResult::IssueUpdated {
            task_id: "update".into(),
            prev_snapshot,
            result: Err("test failure".into()),
        })
        .unwrap();

    let result = poll_write(&mut state, &write_tx, &mut write_rx).expect("buffered failure");
    assert_eq!(state.pending_writes, 0);
    assert!(!state.should_quit);
    apply_async_result(&mut state, &mut None, result);
    poll_write(&mut state, &write_tx, &mut write_rx);
    assert!(!state.quitting && !state.should_quit);
    assert_eq!(state.selected_issue().unwrap().priority, previous.priority);
    assert!(state
        .toasts
        .current()
        .unwrap()
        .message
        .contains("Rolled back"));
}
