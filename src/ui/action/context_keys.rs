use bitefoundry_tui_chrome::{ListModalItem, ListModalState};
use chrono::Local;
use ratatui::crossterm::event::KeyCode;

use super::{execute_action_id, overlays_v03::IssueOperation};
use crate::{
    service::{issue_ops::reminder_time, triage::TriageAction},
    ui::{
        registry::LinearActionId,
        state::{InboxWrite, NavItem, OverlayState, PickerKind, TuiState, UiEffect},
    },
};

pub(crate) const TRIAGE_HINT: &str = "  [a:Accept d:Decline u:Duplicate h:Snooze]";

pub(super) fn handle_context_key(state: &mut TuiState, code: KeyCode) -> bool {
    match state.active_nav() {
        NavItem::Inbox => match code {
            KeyCode::Char('j') | KeyCode::Down => state.move_notification_selection(1),
            KeyCode::Char('k') | KeyCode::Up => state.move_notification_selection(-1),
            KeyCode::Char('G') => state.move_notification_selection(isize::MAX),
            KeyCode::Enter => state.open_selected_notification(),
            KeyCode::Char('r') => execute_action_id(state, LinearActionId::InboxToggleRead),
            KeyCode::Char('h') => execute_action_id(state, LinearActionId::InboxSnooze),
            KeyCode::Char('e') => execute_action_id(state, LinearActionId::InboxArchive),
            KeyCode::Char('R') => state.push_effect(UiEffect::InboxWrite(InboxWrite::ReadAll)),
            KeyCode::Char('E') => state.push_effect(UiEffect::InboxWrite(InboxWrite::ArchiveAll)),
            KeyCode::Char('u') => state.undo_notification_archive(),
            _ => return false,
        },
        NavItem::Triage if matches!(code, KeyCode::Char('a' | 'd' | 'u' | 'h')) => {
            if let Some(issue) = state.selected_issue() {
                match code {
                    KeyCode::Char('a') => state
                        .issue_operation(&issue.id, IssueOperation::Triage(TriageAction::Accept)),
                    KeyCode::Char('d') => state
                        .issue_operation(&issue.id, IssueOperation::Triage(TriageAction::Decline)),
                    KeyCode::Char('u') => {
                        let options = state
                            .issues
                            .iter()
                            .filter(|other| !other.archived && other.id != issue.id)
                            .map(|other| {
                                (
                                    other.id.clone(),
                                    ListModalItem::new(
                                        format!("{} · {}", other.identifier, other.title),
                                        "",
                                    ),
                                )
                            })
                            .unzip();
                        open_triage_picker(
                            state,
                            issue.id,
                            PickerKind::TriageDuplicate,
                            "Canonical issue",
                            options,
                        );
                    }
                    KeyCode::Char('h') => {
                        let options = [
                            ("1h", "1 hour"),
                            ("4h", "4 hours"),
                            ("tomorrow-9am", "Tomorrow 09:00"),
                            ("next-monday-9am", "Next Monday 09:00"),
                        ]
                        .into_iter()
                        .map(|(id, label)| (id.to_owned(), ListModalItem::new(label, "")))
                        .unzip();
                        open_triage_picker(
                            state,
                            issue.id,
                            PickerKind::TriageSnooze,
                            "Snooze triage issue",
                            options,
                        );
                    }
                    _ => unreachable!("matched triage key"),
                }
            }
        }
        _ => return false,
    }
    true
}

fn open_triage_picker(
    state: &mut TuiState,
    issue_id: String,
    kind: PickerKind,
    title: &str,
    (option_ids, items): (Vec<String>, Vec<ListModalItem>),
) {
    state.open_overlay(OverlayState::ListPicker {
        kind,
        issue_id,
        option_ids,
        state: ListModalState::new(title, items).with_numbered(true),
    });
}

pub(super) fn apply_triage_picker(state: &mut TuiState, kind: PickerKind, id: &str, option: &str) {
    let action = if kind == PickerKind::TriageDuplicate {
        TriageAction::Duplicate(option.into())
    } else {
        match reminder_time(option, Local::now()) {
            Ok(until) => TriageAction::Snooze(until),
            Err(err) => {
                state.toast_error(err.to_string());
                return;
            }
        }
    };
    state.issue_operation(id, IssueOperation::Triage(action));
}
