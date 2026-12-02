//! Action reducers for keyboard, paste, mouse, overlays, and Day-1 drag-and-drop.

pub(crate) mod context_keys;
pub mod drag_drop;
pub mod keyboard;
pub mod mouse;
pub mod overlays;
pub(crate) mod overlays_projects;
pub mod overlays_v03;
pub(crate) mod overlays_v04;
mod reorder;

use bitefoundry_tui_mouse::encode_osc52_auto;

use crate::ui::{
    registry::LinearActionId,
    state::{
        FocusPane, NavItem, OverlayState, PickerKind, PromptKind, TuiState, UiEffect, ViewMode,
    },
    state_catalog::Catalog,
};

pub use keyboard::handle_key_event;
pub use mouse::handle_mouse_event;
pub use overlays::handle_paste_event;

/// Executes a canonical [`LinearActionId`] triggered from keyboard, Command Palette, or Context Menu.
pub fn execute_action_id(state: &mut TuiState, action: LinearActionId) {
    match action {
        LinearActionId::ViewList | LinearActionId::GoList => {
            state.set_view_layout(ViewMode::List);
        }
        LinearActionId::ViewBoard | LinearActionId::GoBoard => {
            state.set_view_layout(ViewMode::Board);
        }
        LinearActionId::CreateIssue => state.open_create_issue_modal(),
        LinearActionId::Search => {
            state.zoomed_pane = None;
            state.list_follow_selection = true;
            state.search_active = true;
            state.focus = FocusPane::Main;
            state.item_drag.cancel();
        }
        LinearActionId::CommandPalette => state.open_command_palette(),
        LinearActionId::OpenStatusPicker => state.open_property_picker(PickerKind::Status),
        LinearActionId::OpenPriorityPicker => state.open_property_picker(PickerKind::Priority),
        LinearActionId::OpenAssigneePicker => state.open_property_picker(PickerKind::Assignee),
        LinearActionId::OpenCyclePicker => state.open_property_picker(PickerKind::Cycle),
        LinearActionId::OpenProjectPicker => state.open_property_picker(PickerKind::Project),
        LinearActionId::OpenLabelPicker => state.open_label_picker(),
        LinearActionId::SubscribeIssue => state.toggle_issue_subscription(),
        LinearActionId::DeleteIssue => {
            if !state.confirm_delete_view() {
                state.open_delete_issue_confirm();
            }
        }
        LinearActionId::ToggleFavorite => state.toggle_favorite(),
        LinearActionId::SaveView => state.open_save_view(),
        LinearActionId::RestoreIssue => state.open_restore_issue_prompt(),
        LinearActionId::RemindIssue => state.open_issue_reminder(),
        LinearActionId::SetMilestone => state.open_milestone_picker(),
        LinearActionId::MoveTeam => state.open_move_team_picker(),
        LinearActionId::OpenCommentComposer => state.open_comment_modal(),
        LinearActionId::ArchiveIssue => state.open_archive_confirm(),
        LinearActionId::CreateSubIssue => state.open_prompt(PromptKind::SubIssue),
        LinearActionId::OpenRelationPicker => state.open_relation_picker(),
        LinearActionId::SetDueDate => state.open_prompt(PromptKind::DueDate),
        LinearActionId::SetEstimate => state.open_estimate_picker(),
        LinearActionId::OpenCommentActions => state.open_comment_picker(),
        LinearActionId::OpenAttachments => state.open_attachment_picker(),
        LinearActionId::ToggleIssueHistory => state.toggle_issue_history(),
        LinearActionId::GoCurrentBranch => {
            state.push_effect(UiEffect::CurrentBranchIssue { quiet: false })
        }
        LinearActionId::ReactToIssue => state.open_issue_reaction_picker(),
        LinearActionId::ToggleMark => state.toggle_mark(true),
        LinearActionId::MarkAll => state.mark_all_visible(),
        LinearActionId::OpenFilter => state.open_filter_picker(),
        LinearActionId::ResetView => state.reset_view_options(),
        LinearActionId::OpenSort => state.open_sort_picker(),
        LinearActionId::OpenGroup => state.open_group_picker(),
        LinearActionId::EditExternal => edit_external(state),
        LinearActionId::PrintIssue => {
            if let Some(issue) = state.selected_issue() {
                state.push_effect(UiEffect::PrintIssue { issue_id: issue.id });
            }
        }
        LinearActionId::OpenHtmlPreview => state.open_html_preview(),
        LinearActionId::OpenImagePreview => state.open_image_preview(),
        LinearActionId::SyncWorkspace => {
            state.syncing = true;
            state.toast_info("Syncing Linear workspace…");
            state.push_effect(UiEffect::SyncWorkspace { open_branch: false });
        }
        LinearActionId::ToggleZoom => {
            if state.zoomed_pane.is_some() {
                state.zoomed_pane = None;
            } else {
                state.zoomed_pane = Some(state.focus);
            }
        }
        LinearActionId::OpenThemePicker => state.open_theme_picker(),
        LinearActionId::OpenHelp => state.open_overlay(OverlayState::Help { scroll: 0 }),
        LinearActionId::CycleFocus => {
            state.zoomed_pane = None;
            state.focus = state.focus.next();
        }
        LinearActionId::FocusBack => state.focus = FocusPane::Main,
        LinearActionId::PreviewScrollDown => {
            state.detail_scroll = state
                .detail_scroll
                .saturating_add(3)
                .min(state.detail_max_scroll);
        }
        LinearActionId::PreviewScrollUp => {
            state.detail_scroll = state.detail_scroll.saturating_sub(3);
        }
        LinearActionId::HalfPageDown => {
            let step = usize::from(state.term_height / 2).max(6);
            state.detail_scroll = state
                .detail_scroll
                .saturating_add(step)
                .min(state.detail_max_scroll);
        }
        LinearActionId::HalfPageUp => {
            let step = usize::from(state.term_height / 2).max(6);
            state.detail_scroll = state.detail_scroll.saturating_sub(step);
        }
        LinearActionId::ResetPaneWidths => {
            state.nav_width_override = None;
            state.detail_width_override = None;
            state.toast_info("Reset pane widths");
        }
        LinearActionId::ToggleMouseCapture => {
            state.mouse_capture_enabled = !state.mouse_capture_enabled;
            let enabled = state.mouse_capture_enabled;
            state.push_effect(UiEffect::ToggleMouseCapture(enabled));
            state.toast_info(if enabled {
                "Mouse capture enabled"
            } else {
                "Mouse capture paused (native terminal selection)"
            });
        }
        LinearActionId::Quit => state.request_quit(),
        LinearActionId::InboxToggleRead => state.toggle_notification_read(),
        LinearActionId::InboxSnooze => state.open_snooze_picker(),
        LinearActionId::InboxArchive => state.archive_selected_notification(),
        LinearActionId::PostProjectUpdate => state.open_project_update(),
        LinearActionId::RestoreProject => {
            state.open_catalog_restore(crate::ui::state_catalog::Catalog::Projects)
        }
        LinearActionId::RestoreDocument => {
            state.open_catalog_restore(crate::ui::state_catalog::Catalog::Documents)
        }
        LinearActionId::GoMembers => state.open_members_workload(),
        LinearActionId::CreateIssueDocument => state.open_issue_document(),
        LinearActionId::SwitchCycle => state.open_cycle_switcher(),
        LinearActionId::PrevCycle => state.step_issue_view(-1),
        LinearActionId::NextCycle => state.step_issue_view(1),
        LinearActionId::GoInbox
        | LinearActionId::GoMyIssues
        | LinearActionId::GoTriage
        | LinearActionId::GoActiveCycle
        | LinearActionId::GoAllIssues
        | LinearActionId::GoProjects
        | LinearActionId::GoDocuments
        | LinearActionId::GoInitiatives
        | LinearActionId::GoTop => go_to(state, action),
        LinearActionId::YankIdentifier
        | LinearActionId::YankUrl
        | LinearActionId::YankMarkdown
        | LinearActionId::YankTitle
        | LinearActionId::YankBranch => yank_issue_field(state, action),
    }
}

/// The `g` chords that move the Left Rail selection or jump to the top of a pane.
fn go_to(state: &mut TuiState, action: LinearActionId) {
    match action {
        LinearActionId::GoInbox => {
            state.jump_to_nav(|n| matches!(n, NavItem::Inbox));
            state.focus = FocusPane::Main;
        }
        LinearActionId::GoProjects => go_to_catalog(state, Catalog::Projects),
        LinearActionId::GoDocuments => go_to_catalog(state, Catalog::Documents),
        LinearActionId::GoInitiatives => go_to_catalog(state, Catalog::Initiatives),
        LinearActionId::GoMyIssues => state.jump_to_nav(|n| matches!(n, NavItem::MyIssues)),
        LinearActionId::GoTriage => state.jump_to_nav(|n| matches!(n, NavItem::Triage)),
        LinearActionId::GoActiveCycle => state.jump_to_nav(|n| matches!(n, NavItem::ActiveCycle)),
        LinearActionId::GoAllIssues => state.jump_to_nav(|n| matches!(n, NavItem::AllIssues)),
        _ => {
            match state.focus {
                FocusPane::Nav => {
                    state.select_nav_row(0);
                    state.nav_scroll = 0;
                }
                FocusPane::Main => {
                    state.list_follow_selection = true;
                    state.selected_issue_idx = 0;
                    state.selected_notification = 0;
                    state.select_catalog_row(0);
                    state.list_scroll = 0;
                    state.board_row = 0;
                }
                FocusPane::Detail => state.detail_scroll = 0,
            }
            state.clamp_selections();
        }
    }
}

fn go_to_catalog(state: &mut TuiState, catalog: Catalog) {
    state.jump_to_nav(|n| *n == NavItem::Catalog(catalog));
    state.focus = FocusPane::Main;
}

/// `e`: the selected document's Markdown in the Documents view, or else the selected
/// issue's description.
fn edit_external(state: &mut TuiState) {
    if state.active_catalog() == Some(Catalog::Documents) {
        state.edit_selected_document();
    } else if let Some(issue) = state.selected_issue() {
        state.push_effect(UiEffect::EditExternal {
            issue_id: issue.id,
            identifier: issue.identifier,
            current_description: issue.description.unwrap_or_default(),
        });
    }
}

/// Copies one field of the selected issue for the `y` chords; in a catalog, the title or
/// URL of its selected row.
fn yank_issue_field(state: &mut TuiState, action: LinearActionId) {
    if let Some((title, url)) = state.selected_catalog_link() {
        match (action, url) {
            (LinearActionId::YankTitle, _) => copy_text_with_toast(state, "Title", title),
            (LinearActionId::YankUrl, Some(url)) => copy_text_with_toast(state, "URL", url),
            _ => {}
        }
        return;
    }
    let Some(issue) = state.selected_issue() else {
        return;
    };
    match action {
        LinearActionId::YankIdentifier => {
            copy_text_with_toast(state, "Identifier", issue.identifier);
        }
        LinearActionId::YankUrl => {
            if let Some(url) = issue.url {
                copy_text_with_toast(state, "URL", url);
            }
        }
        LinearActionId::YankMarkdown => {
            let md = format!(
                "# {} — {}\n\n{}",
                issue.identifier,
                issue.title,
                issue.description.unwrap_or_default()
            );
            copy_text_with_toast(state, "Markdown", md);
        }
        LinearActionId::YankTitle => copy_text_with_toast(state, "Title", issue.title),
        LinearActionId::YankBranch => match issue.branch_name {
            Some(branch) => copy_text_with_toast(state, "Branch name", branch),
            None => state.toast_warn("No branch name cached yet. Press r to sync"),
        },
        _ => {}
    }
}

/// Copies `value` via both system clipboard (`arboard`) and OSC 52, displaying a toast.
pub fn copy_text_with_toast(state: &mut TuiState, label: &str, value: String) {
    let osc52 = encode_osc52_auto(&value);
    state.push_effect(UiEffect::CopyClipboard(value));
    state.push_effect(UiEffect::EmitOsc52(osc52));
    state.toast_info(format!("Copied {label}"));
}
