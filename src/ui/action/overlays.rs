//! Keyboard and paste routing for all active modal overlays (`PaletteState`, `ListModalState`,
//! `ThemePickerState`, `ConfirmSpec`, `ContextMenuState`, `HtmlPreviewState`, `ImagePreviewState`,
//! `CreateIssue`, `CommentComposer`, `Help`).

use bitefoundry_theme::ThemePickerOutcome;
use bitefoundry_tui_chrome::{
    normalize_ime_key, printable_text_char, ConfirmOutcome, ContextMenuOutcome, ListModalOutcome,
    PaletteOutcome,
};
use bitefoundry_tui_preview::{HtmlPreviewOutcome, ImagePreviewOutcome};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::{
    models::{priority_label, LinearIssue},
    service::{CreateIssueRequest, UpdateIssueRequest},
    ui::{
        action::{copy_text_with_toast, execute_action_id, overlays_v03},
        state::{
            CommentModal, CommentTarget, ContextAction, CreateField, CreateIssueModal,
            DetailRequest, OverlayState, PickerKind, PromptModal, TuiState, UiEffect,
        },
        state_catalog::ProjectRequest,
        theme::LinearPalette,
    },
};

/// Handles bracketed paste events cleanly across overlays and the inline search bar.
pub fn handle_paste_event(state: &mut TuiState, text: &str) -> bool {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let single = text.replace('\n', " ");
    match &mut state.overlay {
        OverlayState::CommandPalette { state: pal, .. } => {
            pal.handle_paste(&single);
            true
        }
        OverlayState::LabelPicker(picker) => {
            picker.paste(&single);
            true
        }
        OverlayState::ThemePicker { state: picker, .. } => {
            let outcome = picker.handle_paste(&single);
            apply_theme_picker_outcome(state, outcome);
            true
        }
        OverlayState::CatalogForm(form) => {
            form.paste(&single);
            true
        }
        OverlayState::CreateIssue(modal) => {
            match modal.field {
                CreateField::Title => modal.title.push_str(&single),
                CreateField::Description => modal.description.push_str(&text),
                _ => {}
            }
            true
        }
        OverlayState::CommentComposer(modal) => {
            modal.body.push_str(&text);
            modal.update_mention(text.contains('@'));
            true
        }
        OverlayState::Prompt(modal) => {
            modal.value.push_str(single.trim());
            true
        }
        OverlayState::None if !state.authenticated && !state.demo_mode => {
            if state.onboarding_submitting {
                return false;
            }
            let cleaned = text.replace('\n', "");
            let trimmed = cleaned.trim();
            if trimmed.is_empty() {
                return false;
            }
            state.onboarding_api_key.push_str(trimmed);
            state.onboarding_error = None;
            true
        }
        OverlayState::None if state.search_active => {
            state.search_text_mut().push_str(single.trim());
            state.selected_issue_idx = 0;
            state.clamp_selections();
            true
        }
        _ => false,
    }
}

/// Dispatches a terminal [`KeyEvent`] to the currently open modal overlay.
pub fn handle_overlay_key(state: &mut TuiState, key: KeyEvent) -> bool {
    let mut overlay = std::mem::take(&mut state.overlay);
    let mut reopen = true;

    match &mut overlay {
        OverlayState::None => {
            reopen = false;
        }
        OverlayState::CommandPalette {
            state: pal,
            actions,
        } => match pal.handle_key(key) {
            PaletteOutcome::Selected(idx) => {
                reopen = false;
                if let Some(&act) = actions.get(idx) {
                    execute_action_id(state, act);
                }
            }
            PaletteOutcome::Closed => reopen = false,
            PaletteOutcome::Handled => {}
        },
        OverlayState::ListPicker {
            kind,
            issue_id,
            state: list_state,
            option_ids,
        } => match list_state.handle_key(key) {
            ListModalOutcome::Activated(idx) => {
                let (kind_val, id_val) = (*kind, issue_id.clone());
                let chosen = option_ids.get(idx).cloned();
                reopen = chosen.is_some_and(|option| {
                    activate_picker_row(state, kind_val, &id_val, list_state, &option, idx)
                });
            }
            ListModalOutcome::Closed => reopen = false,
            ListModalOutcome::Secondary(_) | ListModalOutcome::Handled => {}
        },
        OverlayState::LabelPicker(picker) => reopen = picker.handle_key(state, key),
        OverlayState::CatalogForm(form) => reopen = form.handle_key(state, key),
        OverlayState::ConfirmCatalogDelete { target, spec, .. } => {
            reopen = super::overlays_projects::handle_catalog_delete_key(state, target, spec, key);
        }
        OverlayState::CreateIssue(modal) => {
            reopen = handle_create_issue_key(state, modal, key);
        }
        OverlayState::CommentComposer(modal) => {
            reopen = handle_comment_key(state, modal, key);
        }
        OverlayState::Prompt(modal) => {
            reopen = handle_prompt_key(state, modal, key);
        }
        OverlayState::ConfirmDeleteView { view_id, spec, .. } => match spec.handle_key(key) {
            ConfirmOutcome::Confirmed => {
                reopen = false;
                state.delete_view(view_id.clone());
            }
            ConfirmOutcome::Cancelled => reopen = false,
            ConfirmOutcome::Ignored => {}
        },
        OverlayState::ConfirmDeleteIssue { issue_id, spec, .. } => {
            reopen = overlays_v03::handle_delete_confirm(state, issue_id, spec, key);
        }
        OverlayState::ConfirmDeleteComment {
            issue_id,
            comment_id,
            spec,
            ..
        } => match spec.handle_key(key) {
            ConfirmOutcome::Confirmed => {
                reopen = false;
                state.delete_comment_confirmed(issue_id, comment_id);
            }
            ConfirmOutcome::Cancelled => reopen = false,
            ConfirmOutcome::Ignored => {}
        },
        OverlayState::ConfirmArchive {
            issue_id,
            identifier,
            spec,
            ..
        } => match spec.handle_key(key) {
            ConfirmOutcome::Confirmed => {
                let iid = issue_id.clone();
                let ident = identifier.clone();
                reopen = false;
                execute_archive_confirmed(state, &iid, &ident);
            }
            ConfirmOutcome::Cancelled => reopen = false,
            ConfirmOutcome::Ignored => {}
        },
        OverlayState::ConfirmQuit { spec, .. } => match spec.handle_key(key) {
            ConfirmOutcome::Confirmed => {
                reopen = false;
                state.begin_quit();
            }
            ConfirmOutcome::Cancelled => reopen = false,
            ConfirmOutcome::Ignored => {}
        },
        OverlayState::Help { scroll } => {
            let k = normalize_ime_key(key);
            match k.code {
                KeyCode::Esc | KeyCode::Char('q' | '?') => reopen = false,
                KeyCode::Down | KeyCode::Char('j') => *scroll = scroll.saturating_add(1),
                KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                KeyCode::PageDown => *scroll = scroll.saturating_add(8),
                KeyCode::PageUp => *scroll = scroll.saturating_sub(8),
                _ => {}
            }
        }
        OverlayState::ThemePicker { state: picker, .. } => {
            let outcome = picker.handle_key(key);
            reopen = apply_theme_picker_outcome(state, outcome);
        }
        OverlayState::ContextMenu {
            state: menu,
            actions,
        } => match menu.handle_key(key) {
            ContextMenuOutcome::Selected(idx) => {
                reopen = false;
                if let Some(act) = actions.get(idx).cloned() {
                    run_context_action(state, act);
                }
            }
            ContextMenuOutcome::Closed => reopen = false,
            ContextMenuOutcome::Handled => {}
        },
        OverlayState::HtmlPreview { state: html, .. } => match html.handle_key(key) {
            HtmlPreviewOutcome::Close => reopen = false,
            HtmlPreviewOutcome::OpenUrl(url) => {
                state.push_effect(UiEffect::OpenUrl(url));
            }
            HtmlPreviewOutcome::Toast(msg) => state.toast_info(msg),
            _ => {}
        },
        OverlayState::ImagePreview { state: img, .. } => {
            if img.handle_key(key) == ImagePreviewOutcome::Close {
                reopen = false;
            }
        }
    }

    if reopen && !state.overlay.is_open() {
        state.overlay = overlay;
    }
    true
}

/// Activates an item clicked inside the active list-based overlay.
pub fn activate_overlay_item(state: &mut TuiState, idx: usize) {
    let mut overlay = std::mem::take(&mut state.overlay);
    let mut reopen = false;
    match &mut overlay {
        OverlayState::CommandPalette {
            state: pal,
            actions,
        } => {
            pal.select(idx);
            if let Some(orig) = pal.selected_entry_index() {
                if let Some(&act) = actions.get(orig) {
                    execute_action_id(state, act);
                }
            }
        }
        OverlayState::ListPicker {
            kind,
            issue_id,
            state: list_state,
            option_ids,
        } => {
            let (kind_val, iid) = (*kind, issue_id.clone());
            if let Some(opt_id) = option_ids.get(idx).cloned() {
                reopen = activate_picker_row(state, kind_val, &iid, list_state, &opt_id, idx);
            }
        }
        OverlayState::LabelPicker(picker) => reopen = picker.activate(state, idx),
        OverlayState::ContextMenu { actions, .. } => {
            if let Some(act) = actions.get(idx).cloned() {
                run_context_action(state, act);
            }
        }
        _ => reopen = true,
    }
    if reopen && !state.overlay.is_open() {
        state.overlay = overlay;
    }
}

/// Applies the confirmed archive optimistically and queues the remote archive with rollback.
/// A marked issue takes the other marked issues with it.
pub fn execute_archive_confirmed(state: &mut TuiState, issue_id: &str, identifier: &str) {
    let targets = state.batch_targets(issue_id);
    for target in &targets {
        if let Some(slot) = state.issues.iter_mut().find(|i| i.id == target.id) {
            slot.archived = true;
        }
        state.push_effect(UiEffect::ArchiveIssue {
            issue_id: target.id.clone(),
            identifier: target.identifier.clone(),
            prev_snapshot: Box::new(target.clone()),
        });
    }
    state.detail_cache.clear();
    state.clamp_selections();
    match targets.len() {
        0 => {}
        1 => state.toast_info(format!("Archived {identifier}")),
        n => state.toast_info(format!("Archived {n} issues")),
    }
}

/// Activates row `idx` of a list picker. Returns whether the picker stays open, which the
/// checklists (labels, filter values) do.
fn activate_picker_row(
    state: &mut TuiState,
    kind: PickerKind,
    issue_id: &str,
    list_state: &mut bitefoundry_tui_chrome::ListModalState,
    option_id: &str,
    idx: usize,
) -> bool {
    match kind {
        PickerKind::Filter | PickerKind::FilterValue(_) | PickerKind::Sort | PickerKind::Group => {
            let stays_open = state.apply_view_picker(kind, option_id);
            if let (true, Some(item)) = (stays_open, list_state.items.get_mut(idx)) {
                item.checked = Some(item.checked != Some(true));
            }
            stays_open
        }
        _ => {
            apply_picker_selection(state, kind, issue_id, option_id);
            false
        }
    }
}

/// A patch every target takes as it is.
fn same_patch(
    patch: UpdateIssueRequest,
) -> impl Fn(&TuiState, &LinearIssue) -> Option<UpdateIssueRequest> {
    move |_, _| Some(patch.clone())
}

fn apply_picker_selection(state: &mut TuiState, kind: PickerKind, issue_id: &str, option_id: &str) {
    let option = Some(option_id.to_string());
    match kind {
        PickerKind::Status => {
            let picked = state.workflow_states.iter().find(|s| s.id == option_id);
            let Some(picked) = picked.cloned() else {
                return;
            };
            // Workflow states belong to a team: an issue of another team takes its own
            // team's state of the same name or type.
            let summary = format!("Status -> {}", picked.name);
            state.update_issues(issue_id, summary, |st, issue| {
                let target = if issue.team_id == picked.team_id {
                    Some(picked.clone())
                } else {
                    st.resolve_team_state(&issue.team_id, &picked.name, picked.state_type)
                };
                target.map(|s| UpdateIssueRequest {
                    state: Some(s.id),
                    ..Default::default()
                })
            });
        }
        PickerKind::Priority => {
            if let Ok(p) = option_id.parse::<i32>() {
                let patch = UpdateIssueRequest {
                    priority: Some(p),
                    ..Default::default()
                };
                let summary = format!("Priority -> {}", priority_label(p));
                state.update_issues(issue_id, summary, same_patch(patch));
            }
        }
        PickerKind::Members => state.show_member_issues(option_id),
        PickerKind::Assignee => {
            let user = state.users.iter().find(|u| u.id == option_id);
            let summary = format!("Assigned to {}", user.map_or("User", |u| &u.display_name));
            let patch = UpdateIssueRequest {
                assignee: option,
                ..Default::default()
            };
            state.update_issues(issue_id, summary, same_patch(patch));
        }
        PickerKind::Cycle => {
            let cycle = state.cycles.iter().find(|c| c.id == option_id);
            let label = cycle.map_or_else(|| option_id.to_string(), |c| c.display_label());
            let patch = UpdateIssueRequest {
                cycle: option,
                ..Default::default()
            };
            // Cycles belong to a team too; issues of other teams are left alone.
            state.update_issues(issue_id, format!("Moved to {label}"), |st, issue| {
                let cycle = st.cycles.iter().find(|c| c.id == option_id);
                cycle
                    .is_none_or(|c| c.team_id == issue.team_id)
                    .then(|| patch.clone())
            });
        }
        PickerKind::Project => {
            let project = state.projects.iter().find(|p| p.id == option_id);
            let summary = format!("Project -> {}", project.map_or("Project", |p| &p.name));
            let patch = UpdateIssueRequest {
                project: option,
                ..Default::default()
            };
            state.update_issues(issue_id, summary, same_patch(patch));
        }
        PickerKind::Estimate
        | PickerKind::Reminder
        | PickerKind::Milestone
        | PickerKind::MoveTeam => {
            state.apply_issue_ops_picker(kind, issue_id, option_id);
        }
        // The view options are handled by `activate_picker_row`.
        PickerKind::Filter | PickerKind::FilterValue(_) | PickerKind::Sort | PickerKind::Group => {}
        PickerKind::ProjectHealth => state.compose_project_update(issue_id, option_id),
        PickerKind::Catalog(kind) => state.pick_catalog_row(kind, issue_id, option_id),
        PickerKind::CycleView => state.view_cycle(option_id),
        PickerKind::TriageDuplicate | PickerKind::TriageSnooze => {
            super::context_keys::apply_triage_picker(state, kind, issue_id, option_id);
        }
        PickerKind::SaveView if option_id == "overwrite" => state.overwrite_view(issue_id),
        PickerKind::SaveView => state.open_view_name(),
        PickerKind::Snooze => {
            if let Ok(hours) = option_id.parse::<i64>() {
                state.snooze_notification(issue_id, hours);
            }
        }
        PickerKind::Relation
        | PickerKind::Attachment
        | PickerKind::Comment
        | PickerKind::CommentAction
        | PickerKind::Reaction => state.apply_detail_picker(kind, issue_id, option_id),
    }
}

fn handle_create_issue_key(
    state: &mut TuiState,
    modal: &mut CreateIssueModal,
    key: KeyEvent,
) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if key.code == KeyCode::Esc || (ctrl && matches!(key.code, KeyCode::Char('c' | 'C'))) {
        state.create_draft = modal.has_draft().then(|| modal.clone());
        if state.create_draft.is_some() {
            state.toast_draft_saved("press c to resume");
        }
        return false;
    }
    if ctrl {
        match key.code {
            KeyCode::Char('s' | 'S') => return submit_create_issue(state, modal),
            KeyCode::Char('u' | 'U') => {
                modal.title.clear();
                modal.description.clear();
                modal.template_id = None;
                modal.labels = None;
                modal.priority = 0;
                return true;
            }
            _ => {}
        }
    }
    match key.code {
        KeyCode::Tab => modal.field = modal.field.next(),
        KeyCode::BackTab => modal.field = modal.field.prev(),
        KeyCode::Enter if modal.field == CreateField::Description => modal.description.push('\n'),
        KeyCode::Enter => return submit_create_issue(state, modal),
        KeyCode::Left => match modal.field {
            CreateField::Team => modal.step_team(-1, state),
            CreateField::Template => modal.step_template(-1, state),
            CreateField::Priority => modal.priority = (modal.priority + 4) % 5,
            _ => {}
        },
        KeyCode::Right => match modal.field {
            CreateField::Team => modal.step_team(1, state),
            CreateField::Template => modal.step_template(1, state),
            CreateField::Priority => modal.priority = (modal.priority + 1) % 5,
            _ => {}
        },
        KeyCode::Backspace => match modal.field {
            CreateField::Title => {
                modal.title.pop();
            }
            CreateField::Description => {
                modal.description.pop();
            }
            _ => {}
        },
        _ => {
            if let Some(ch) = printable_text_char(key) {
                match modal.field {
                    CreateField::Title => modal.title.push(ch),
                    CreateField::Description => modal.description.push(ch),
                    CreateField::Priority if ('0'..='4').contains(&ch) => {
                        modal.priority = i32::from((ch as u8) - b'0');
                    }
                    _ => {}
                }
            }
        }
    }
    true
}

fn submit_create_issue(state: &mut TuiState, modal: &CreateIssueModal) -> bool {
    let title = modal.title.trim().to_string();
    if title.is_empty() {
        state.toast_warn("Issue title is required");
        return true;
    }
    let team = modal
        .teams
        .get(modal.team_idx)
        .map_or_else(|| "ENG".to_string(), |(k, _)| k.clone());
    let description = (!modal.description.trim().is_empty()).then(|| modal.description.clone());
    state.push_effect(UiEffect::CreateIssue(CreateIssueRequest {
        team,
        title: title.clone(),
        description,
        priority: Some(modal.priority),
        template_id: modal.template_id.clone(),
        labels: modal.labels.clone(),
        ..Default::default()
    }));
    state.create_draft = None;
    state.toast_info(format!("Creating issue: {title}"));
    false
}

fn handle_comment_key(state: &mut TuiState, modal: &mut CommentModal, key: KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let interrupt = ctrl && matches!(key.code, KeyCode::Char('c' | 'C'));
    if !interrupt && modal.handle_mention_key(key, &state.users) {
        return true;
    }
    if interrupt || key.code == KeyCode::Esc {
        if modal.has_draft() {
            state.toast_comment_draft_saved(&modal.target);
            state.comment_draft = Some(modal.clone());
        }
        return false;
    }
    if ctrl && matches!(key.code, KeyCode::Char('s' | 'S')) {
        let body = modal.body.trim().to_string();
        if body.is_empty() {
            state.toast_warn("Comment body cannot be empty");
            return true;
        }
        let issue_id = modal.issue_id.clone();
        let effect = match modal.target.clone() {
            CommentTarget::New => UiEffect::AddComment {
                issue_id,
                identifier: modal.identifier.clone(),
                body,
            },
            CommentTarget::Reply(comment_id) => UiEffect::Detail {
                issue_id,
                request: DetailRequest::Reply { comment_id, body },
            },
            CommentTarget::Edit(comment_id) => UiEffect::Detail {
                issue_id,
                request: DetailRequest::EditComment { comment_id, body },
            },
            CommentTarget::EditProjectUpdate { id, health } => UiEffect::Project {
                project_id: issue_id,
                request: ProjectRequest::EditUpdate { id, body, health },
            },
            CommentTarget::ProjectUpdate(health) => UiEffect::Project {
                project_id: issue_id,
                request: ProjectRequest::PostUpdate { body, health },
            },
        };
        let verb = match modal.target {
            CommentTarget::EditProjectUpdate { .. } => "Saving update",
            CommentTarget::ProjectUpdate(_) => "Posting update",
            _ => "Posting comment",
        };
        state
            .comment_draft
            .take_if(|draft| draft.issue_id == modal.issue_id && draft.target == modal.target);
        state.push_effect(effect);
        state.toast_info(format!("{verb} on {}…", modal.identifier));
        return false;
    }
    match key.code {
        KeyCode::Char('u' | 'U') if ctrl => {
            modal.body.clear();
            modal.mention_selection = None;
            state
                .comment_draft
                .take_if(|draft| draft.issue_id == modal.issue_id && draft.target == modal.target);
        }
        KeyCode::Enter => {
            modal.body.push('\n');
            modal.update_mention(false);
        }
        KeyCode::Backspace => {
            modal.body.pop();
            modal.update_mention(false);
        }
        _ => {
            if let Some(ch) = printable_text_char(key) {
                modal.body.push(ch);
                modal.update_mention(ch == '@');
            }
        }
    }
    true
}

/// Keys of the one-line property prompt. Returns `false` once it should close.
fn handle_prompt_key(state: &mut TuiState, modal: &mut PromptModal, key: KeyEvent) -> bool {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return !matches!(key.code, KeyCode::Char('c' | 'C'));
    }
    match key.code {
        KeyCode::Esc => return false,
        KeyCode::Enter => return !state.submit_prompt(modal),
        KeyCode::Backspace => {
            modal.value.pop();
        }
        _ => {
            if let Some(ch) = printable_text_char(key) {
                modal.value.push(ch);
            }
        }
    }
    true
}

pub fn apply_theme_picker_outcome(state: &mut TuiState, outcome: ThemePickerOutcome) -> bool {
    match outcome {
        ThemePickerOutcome::PreviewChanged(id) => {
            state.palette = LinearPalette::resolve(&id, &state.theme_catalog, state.no_color, true);
            state.detail_cache.clear();
            true
        }
        ThemePickerOutcome::Confirmed(id) => {
            state.palette = LinearPalette::resolve(&id, &state.theme_catalog, state.no_color, true);
            state.detail_cache.clear();
            state.toast_info(format!("Theme saved: {id}"));
            state.push_effect(UiEffect::SaveTheme(id));
            false
        }
        ThemePickerOutcome::Cancelled { revert_to } => {
            state.palette =
                LinearPalette::resolve(&revert_to, &state.theme_catalog, state.no_color, true);
            state.detail_cache.clear();
            false
        }
        ThemePickerOutcome::FilterChanged | ThemePickerOutcome::None => true,
    }
}

fn run_context_action(state: &mut TuiState, action: ContextAction) {
    match action {
        ContextAction::Action(id) => execute_action_id(state, id),
        ContextAction::CopyText { label, value } => copy_text_with_toast(state, label, value),
    }
}
