//! Inbox view: rendering, keys, mouse, and rollback of a failed write (Wave L2-2b).

use std::time::Instant;

use bitefoundry_tui_chrome::FramePacer;
use ratatui::crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use linear_cli::{
    demo::demo_notifications,
    tui::{
        effects::{apply_async_result, AsyncResult, InboxChange},
        runner::compute_loop_deadline,
    },
    ui::{
        action::handle_mouse_event,
        hitmap::HitTarget,
        state::{FocusPane, InboxWrite, NavItem, OverlayState, TuiState, UiEffect},
    },
};

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

fn inbox_state() -> TuiState {
    let mut state = demo_state();
    type_keys(&mut state, "gi");
    assert!(state.inbox_active());
    state
}

fn inbox_writes(state: &mut TuiState) -> Vec<InboxWrite> {
    state
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            UiEffect::InboxWrite(write) => Some(write),
            _ => None,
        })
        .collect()
}

#[test]
fn snapshot_inbox_view_120x36() {
    let mut state = inbox_state();
    let buf = draw(&mut state, 120, 36);
    insta::assert_snapshot!("inbox_view_120x36", buffer_to_text(&buf));
}

#[test]
fn snapshot_inbox_notification_without_issue_80x24() {
    let mut state = inbox_state();
    type_keys(&mut state, "G");
    press(&mut state, KeyCode::Tab);
    assert_eq!(state.focus, FocusPane::Detail);
    let buf = draw(&mut state, 80, 24);
    insta::assert_snapshot!(
        "inbox_notification_without_issue_80x24",
        buffer_to_text(&buf)
    );
}

#[test]
fn rail_counts_unread_and_idle_inbox_keeps_the_loop_asleep() {
    let state = inbox_state();
    assert_eq!(state.count_for_nav(&NavItem::Inbox), 3);
    assert!(!state.has_active_spinner());
    let deadline = compute_loop_deadline(&state, false, &FramePacer::default(), Instant::now());
    assert_eq!(deadline, None);
}

#[test]
fn inbox_keys_toggle_read_open_snooze_and_archive() {
    let mut state = inbox_state();

    // `r` toggles the read state of the selected notification, both ways.
    type_keys(&mut state, "r");
    assert!(!state.notifications[0].is_unread());
    type_keys(&mut state, "r");
    assert!(state.notifications[0].is_unread());
    assert_eq!(
        inbox_writes(&mut state),
        [
            InboxWrite::SetRead {
                id: "ntf-1".into(),
                read: true
            },
            InboxWrite::SetRead {
                id: "ntf-1".into(),
                read: false
            },
        ]
    );

    // Enter opens the next one: it becomes read, and the inspector shows its issue.
    type_keys(&mut state, "j");
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.focus, FocusPane::Detail);
    assert_eq!(state.count_for_nav(&NavItem::Inbox), 2);
    assert_eq!(
        state.selected_issue().map(|i| i.identifier).as_deref(),
        Some("ENG-2")
    );
    assert_eq!(
        inbox_writes(&mut state),
        [InboxWrite::SetRead {
            id: "ntf-2".into(),
            read: true
        }]
    );

    // `h` asks how long to snooze; the second option is four hours.
    state.focus = FocusPane::Main;
    type_keys(&mut state, "h");
    assert!(matches!(state.overlay, OverlayState::ListPicker { .. }));
    type_keys(&mut state, "j");
    press(&mut state, KeyCode::Enter);
    assert!(!state.overlay.is_open());
    assert!(state.notifications.iter().all(|n| n.id != "ntf-2"));
    assert_eq!(
        inbox_writes(&mut state),
        [InboxWrite::Snooze {
            id: "ntf-2".into(),
            hours: 4
        }]
    );

    // `e` archives whatever is now under the cursor.
    let archived = state.selected_notification().expect("selection").id.clone();
    type_keys(&mut state, "e");
    assert_eq!(state.notifications.len(), 6);
    assert_eq!(
        inbox_writes(&mut state),
        [InboxWrite::Archive { id: archived }]
    );
}

#[test]
fn inbox_keys_keep_their_usual_meaning_outside_the_inbox() {
    let mut state = demo_state();
    type_keys(&mut state, "r");
    assert!(state.syncing, "`r` syncs when the issue list has focus");
    assert!(inbox_writes(&mut state).is_empty());
    assert_eq!(state.notifications.len(), 8);
}

#[test]
fn failed_inbox_write_restores_the_cached_inbox() {
    let mut state = inbox_state();
    type_keys(&mut state, "e");
    assert_eq!(state.notifications.len(), 7);

    apply_async_result(
        &mut state,
        &mut None,
        AsyncResult::InboxWritten {
            task_id: "inbox:ntf-1".into(),
            result: Err(("429 rate limited".into(), demo_notifications())),
        },
    );
    assert_eq!(state.notifications.len(), 8);
    assert_eq!(state.notifications[0].id, "ntf-1");
}

#[test]
fn clicking_a_notification_selects_it_and_double_click_opens_it() {
    let mut state = inbox_state();
    let _ = draw(&mut state, 120, 36);
    let row = state
        .hitmap
        .find_rect(|t| *t == HitTarget::InboxRow(2))
        .expect("third notification row");
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: row.x + 4,
        row: row.y,
        modifiers: KeyModifiers::NONE,
    };

    let _ = handle_mouse_event(&mut state, click, None);
    assert_eq!(state.selected_notification, 2);
    assert!(state.notifications[2].is_unread());

    let _ = handle_mouse_event(&mut state, click, None);
    assert_eq!(state.focus, FocusPane::Detail);
    assert!(!state.notifications[2].is_unread());
}

#[test]
fn search_filters_the_inbox() {
    let mut state = inbox_state();
    type_keys(&mut state, "/jordan");
    press(&mut state, KeyCode::Enter);
    let visible: Vec<&str> = state
        .visible_notifications()
        .iter()
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(visible, ["ntf-2", "ntf-5"]);
}

#[test]
fn enter_opens_catalog_entities_and_external_urls() {
    use linear_cli::ui::state_catalog::Catalog;

    for (notification, catalog, entity) in [
        ("ntf-5", Catalog::Projects, "proj-sqlite"),
        ("ntf-6", Catalog::Documents, "doc-sync-design"),
        ("ntf-7", Catalog::Initiatives, "init-offline"),
    ] {
        let mut state = inbox_state();
        state.search_query = state
            .notifications
            .iter()
            .find(|n| n.id == notification)
            .unwrap()
            .subject_title()
            .unwrap()
            .into();
        assert_eq!(state.selected_notification().unwrap().id, notification);
        press(&mut state, KeyCode::Enter);
        assert_eq!(state.focus, FocusPane::Detail);
        assert_eq!(state.active_catalog(), Some(catalog));
        let selected = match catalog {
            Catalog::Projects => &state.selected_project().unwrap().id,
            Catalog::Documents => &state.selected_document().unwrap().id,
            Catalog::Initiatives => &state.selected_initiative().unwrap().id,
        };
        assert_eq!(selected, entity);
    }

    let mut state = inbox_state();
    type_keys(&mut state, "G");
    assert_eq!(state.selected_notification().unwrap().subject_kind(), "PR");
    press(&mut state, KeyCode::Enter);
    assert!(
        matches!(state.take_effects().as_slice(), [UiEffect::OpenUrl(url)] if url == "https://github.com/BiteFoundry/linear/pull/17")
    );
}

#[test]
fn inbox_bulk_keys_and_undo_apply_the_service_results() {
    let mut state = inbox_state();
    type_keys(&mut state, "R");
    assert_eq!(inbox_writes(&mut state), [InboxWrite::ReadAll]);
    let mut read = demo_notifications();
    for n in &mut read {
        n.read_at = Some(n.updated_at.clone());
    }
    let complete = |state: &mut TuiState, change: InboxChange| {
        apply_async_result(
            state,
            &mut None,
            AsyncResult::InboxWritten {
                task_id: "inbox:test".into(),
                result: Ok(change),
            },
        );
    };
    complete(&mut state, InboxChange::ReadAll(read.clone()));
    assert_eq!(state.unread_notification_count(), 0);

    type_keys(&mut state, "e");
    assert_eq!(
        inbox_writes(&mut state),
        [InboxWrite::Archive { id: "ntf-1".into() }]
    );
    complete(&mut state, InboxChange::Archived("ntf-1".into()));
    type_keys(&mut state, "u");
    assert_eq!(
        inbox_writes(&mut state),
        [InboxWrite::Unarchive { id: "ntf-1".into() }]
    );
    complete(
        &mut state,
        InboxChange::Restored(read.clone(), "ntf-1".into()),
    );
    assert_eq!(state.notifications, read);

    type_keys(&mut state, "E");
    assert_eq!(inbox_writes(&mut state), [InboxWrite::ArchiveAll]);
    complete(
        &mut state,
        InboxChange::ArchivedAll(vec![], Some("ntf-8".into())),
    );
    assert!(state.notifications.is_empty());
    type_keys(&mut state, "u");
    assert_eq!(
        inbox_writes(&mut state),
        [InboxWrite::Unarchive { id: "ntf-8".into() }]
    );
    complete(
        &mut state,
        InboxChange::Restored(vec![read.pop().unwrap()], "ntf-8".into()),
    );
    assert_eq!(state.notifications[0].id, "ntf-8");
    type_keys(&mut state, "u");
    assert!(inbox_writes(&mut state).is_empty());
}
