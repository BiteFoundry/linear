//! Modal & picker builders on [`TuiState`] (`Ctrl+K` Command Palette, property pickers,
//! Create Issue, Comment composer, destructive `Shift+Y` archive confirm, Theme Picker,
//! Markdown reader, and clean quit confirmation).

use bitefoundry_theme::ThemePickerState;
use bitefoundry_tui_chrome::{ConfirmSpec, ListModalItem, ListModalState, PaletteState};
use bitefoundry_tui_preview::HtmlPreviewState;

use crate::{
    models::{priority_label, LinearIssue, WorkflowState},
    ui::{
        registry::build_palette_entries,
        state::{
            CommentModal, CommentTarget, CreateField, CreateIssueModal, NavItem, OverlayState,
            PickerKind, TuiState, UiEffect,
        },
        state_inbox::snooze_picker_options,
    },
};

impl TuiState {
    /// Opens the `Ctrl+K` Command Palette powered by `PaletteState`.
    pub fn open_command_palette(&mut self) {
        let (entries, actions) = build_palette_entries(self.focus);
        let state = PaletteState::new("Command Palette (Ctrl+K)", entries)
            .with_placeholder("Type a Linear command or shortcut…");
        self.open_overlay(OverlayState::CommandPalette { state, actions });
    }

    /// Opens a `ListModalState` property picker for the currently selected issue.
    pub fn open_property_picker(&mut self, kind: PickerKind) {
        let issue = self.action_issue();
        let cycles_enabled = || match &issue {
            Some(issue) => self
                .teams
                .iter()
                .any(|team| team.id == issue.team_id && team.cycles_enabled),
            None => self.team_feature_enabled(|team| team.cycles_enabled),
        };
        if kind == PickerKind::Cycle && !cycles_enabled() {
            self.toast_info("Cycles are disabled for this team selection");
            return;
        }
        let Some(issue) = issue else {
            self.toast_warn("No issue selected");
            return;
        };
        let label = self.batch_label(&issue);
        let (title, items, option_ids, preselect) = self.build_picker_options(kind, &issue, &label);
        let mut list_state = ListModalState::new(title, items).with_numbered(true);
        list_state.select(preselect);
        self.open_overlay(OverlayState::ListPicker {
            kind,
            issue_id: issue.id,
            state: list_state,
            option_ids,
        });
    }

    fn build_picker_options(
        &self,
        kind: PickerKind,
        issue: &LinearIssue,
        label: &str,
    ) -> (String, Vec<ListModalItem>, Vec<String>, usize) {
        match kind {
            PickerKind::Status => self.status_picker_options(issue, label),
            PickerKind::Priority => {
                let prios = [1, 2, 3, 4, 0];
                let pre = prios.iter().position(|&p| p == issue.priority).unwrap_or(0);
                let items = prios
                    .iter()
                    .map(|&p| ListModalItem::new(priority_label(p), format!("P{p}")))
                    .collect();
                let ids = prios.iter().map(|p| p.to_string()).collect();
                (format!("Priority · {label}"), items, ids, pre)
            }
            PickerKind::Assignee => {
                let pre = self
                    .users
                    .iter()
                    .position(|u| issue.assignee_id.as_deref() == Some(u.id.as_str()))
                    .unwrap_or(0);
                let items = self
                    .users
                    .iter()
                    .map(|u| ListModalItem::new(&u.display_name, u.email.as_deref().unwrap_or("")))
                    .collect();
                let ids = self.users.iter().map(|u| u.id.clone()).collect();
                (format!("Assignee · {label}"), items, ids, pre)
            }
            PickerKind::Cycle => {
                let team_cycles: Vec<_> = self
                    .cycles
                    .iter()
                    .filter(|c| c.team_id == issue.team_id)
                    .collect();
                let pre = team_cycles
                    .iter()
                    .position(|c| issue.cycle_id.as_deref() == Some(c.id.as_str()))
                    .unwrap_or(0);
                let items = team_cycles
                    .iter()
                    .map(|c| {
                        let tag = if c.is_active { "active" } else { "past" };
                        ListModalItem::new(c.display_label(), tag)
                    })
                    .collect();
                let ids = team_cycles.iter().map(|c| c.id.clone()).collect();
                (format!("Cycle · {label}"), items, ids, pre)
            }
            PickerKind::Project => {
                let pre = self
                    .projects
                    .iter()
                    .position(|p| issue.project_id.as_deref() == Some(p.id.as_str()))
                    .unwrap_or(0);
                let items = self
                    .projects
                    .iter()
                    .map(|p| ListModalItem::new(&p.name, &p.state))
                    .collect();
                let ids = self.projects.iter().map(|p| p.id.clone()).collect();
                (format!("Project · {label}"), items, ids, pre)
            }
            PickerKind::Snooze => snooze_picker_options(),
            // The inspector pickers are built by `state_detail.rs`, the view-option pickers
            // by `filter_bar.rs`, the cycle switcher by `state_knowledge.rs`.
            PickerKind::Estimate
            | PickerKind::Reminder
            | PickerKind::Milestone
            | PickerKind::MoveTeam
            | PickerKind::ProjectHealth
            | PickerKind::SaveView
            | PickerKind::Catalog(_)
            | PickerKind::CycleView
            | PickerKind::Filter
            | PickerKind::FilterValue(_)
            | PickerKind::Sort
            | PickerKind::Group
            | PickerKind::Relation
            | PickerKind::Attachment
            | PickerKind::Comment
            | PickerKind::CommentAction
            | PickerKind::TriageDuplicate
            | PickerKind::TriageSnooze
            | PickerKind::Members
            | PickerKind::Reaction => (String::new(), Vec::new(), Vec::new(), 0),
        }
    }

    fn status_picker_options(
        &self,
        issue: &LinearIssue,
        label: &str,
    ) -> (String, Vec<ListModalItem>, Vec<String>, usize) {
        let mut states: Vec<&WorkflowState> = self
            .workflow_states
            .iter()
            .filter(|s| s.team_id == issue.team_id)
            .collect();
        states.sort_by(|a, b| {
            a.state_type
                .sort_rank()
                .cmp(&b.state_type.sort_rank())
                .then_with(|| a.position.total_cmp(&b.position))
        });
        let pre = states
            .iter()
            .position(|s| s.id == issue.state_id)
            .unwrap_or(0);
        let items = states
            .iter()
            .map(|s| ListModalItem::new(&s.name, s.state_type.as_str()))
            .collect();
        let ids = states.iter().map(|s| s.id.clone()).collect();
        (format!("Status · {label}"), items, ids, pre)
    }

    /// Opens the `c` Create Issue modal pre-seeded with the active team.
    pub fn open_create_issue_modal(&mut self) {
        if let Some(draft) = self.create_draft.take() {
            self.create_draft = self.recovered_create_drafts.pop_front();
            self.open_overlay(OverlayState::CreateIssue(draft));
            let sep = if self.icons.is_ascii() { "|" } else { "·" };
            self.toast_info(format!("Draft restored {sep} Ctrl+U clears"));
            return;
        }
        let teams: Vec<(String, String)> = self
            .teams
            .iter()
            .map(|t| (t.key.clone(), t.name.clone()))
            .collect();
        let default_team_idx = match self.active_nav() {
            NavItem::Team { key, .. } => teams.iter().position(|(k, _)| k == key).unwrap_or(0),
            _ => 0,
        };
        self.open_overlay(OverlayState::CreateIssue(CreateIssueModal {
            teams,
            team_idx: default_team_idx,
            template_id: None,
            labels: None,
            title: String::new(),
            priority: 0,
            description: String::new(),
            field: CreateField::Title,
        }));
    }

    /// Opens the `m` Comment composer modal for the currently selected issue.
    pub fn open_comment_modal(&mut self) {
        let Some(issue) = self.selected_issue() else {
            self.toast_warn("No issue selected");
            return;
        };
        self.open_comment_composer(CommentModal {
            issue_id: issue.id,
            identifier: issue.identifier,
            title: issue.title,
            body: String::new(),
            initial_body: String::new(),
            target: CommentTarget::New,
            mention_selection: None,
        });
    }

    pub(crate) fn open_comment_composer(&mut self, modal: CommentModal) {
        let matches = |d: &CommentModal| d.target == modal.target && d.issue_id == modal.issue_id;
        let q = &mut self.recovered_comment_drafts;
        let draft = self.comment_draft.take_if(|d| matches(d));
        let draft = draft.or_else(|| q.remove(q.iter().position(matches)?));
        if self.comment_draft.is_none() {
            self.comment_draft = q.pop_front();
        }
        if draft.is_some() {
            self.toast_info("Draft restored · Ctrl+U clears");
        }
        self.open_overlay(OverlayState::CommentComposer(draft.unwrap_or(modal)));
    }

    /// Opens the `Shift+Y` destructive archive confirmation modal (`ConfirmSpec::destructive`).
    pub fn open_archive_confirm(&mut self) {
        let Some(issue) = self.action_issue() else {
            self.toast_warn("No issue selected");
            return;
        };
        let targets = self.batch_targets(&issue.id);
        let is_target = |id: &str| targets.iter().any(|t| t.id == id);
        let sub_count = self
            .issues
            .iter()
            .filter(|i| !i.archived && i.parent_id.as_deref().is_some_and(is_target))
            .count();
        let comment_count: usize = targets
            .iter()
            .map(|t| self.comments_by_issue.get(&t.id).map_or(0, Vec::len))
            .sum();
        let spec = if targets.len() > 1 {
            let identifiers: Vec<&str> = targets.iter().map(|t| t.identifier.as_str()).collect();
            ConfirmSpec::destructive(
                format!("Archive {} Linear Issues", targets.len()),
                "Archive these issues remotely and remove them from active views.",
            )
            .with_blast_radius("Issues", identifiers.join(", "))
        } else {
            ConfirmSpec::destructive(
                "Archive Linear Issue",
                "Archive this issue remotely and remove it from active views.",
            )
            .with_blast_radius("Issue", format!("{} — {}", issue.identifier, issue.title))
            .with_blast_radius(
                "Team / State",
                format!("{} / {}", issue.team_key, issue.state_name),
            )
        }
        .with_blast_radius(
            "Impact",
            format!("{sub_count} sub-issue(s), {comment_count} comment(s)"),
        );
        self.open_overlay(OverlayState::ConfirmArchive {
            issue_id: issue.id,
            identifier: issue.identifier,
            spec,
            layout: Default::default(),
        });
    }

    /// Opens the `t` Theme Picker modal powered by `ThemePickerState`.
    pub fn open_theme_picker(&mut self) {
        let picker = ThemePickerState::new(self.theme_catalog.clone(), &self.palette.resolved_id);
        self.open_overlay(OverlayState::ThemePicker {
            state: Box::new(picker),
            layout: Default::default(),
            hover: None,
        });
    }

    /// Opens the `H` Markdown/HTML preview modal via `bitefoundry-tui-preview`.
    pub fn open_html_preview(&mut self) {
        let Some(detail) = self.selected_issue_detail() else {
            self.toast_warn("No issue selected");
            return;
        };
        let mut md = format!(
            "# {} — {}\n\n- **State**: {}\n- **Priority**: {}\n- **Assignee**: {}\n",
            detail.issue.identifier,
            detail.issue.title,
            detail.issue.state_name,
            detail.issue.priority_label(),
            detail
                .issue
                .assignee_name
                .as_deref()
                .unwrap_or("Unassigned"),
        );
        if let Some(ref desc) = detail.issue.description {
            md.push_str("\n---\n\n");
            md.push_str(desc);
        }
        for c in &detail.comments {
            md.push_str(&format!(
                "\n\n### {} ({})\n{}",
                c.user_name.as_deref().unwrap_or("Unknown"),
                c.created_at,
                c.body
            ));
        }
        let title = format!("{} — {}", detail.issue.identifier, detail.issue.title);
        let state = HtmlPreviewState::new_markdown(Some(title.clone()), md);
        self.open_overlay(OverlayState::HtmlPreview {
            state: Box::new(state),
            title,
        });
    }

    /// Opens the first HTTP(S) image in the issue description, or its first web attachment.
    pub fn open_issue_media(&mut self) {
        let Some(detail) = self.selected_issue_detail() else {
            self.toast_warn("No issue selected");
            return;
        };
        let image = detail
            .issue
            .description
            .as_deref()
            .and_then(super::detail_view::first_image_url);
        let url = image.or_else(|| {
            detail
                .attachments
                .into_iter()
                .map(|att| att.url)
                .find(|url| bitefoundry_runtime::is_http_url(url))
        });
        if let Some(url) = url {
            self.push_effect(UiEffect::OpenUrl(url));
        } else {
            self.toast_info("No web image or attachment on this issue");
        }
    }

    /// Confirms draft discard before draining writes. A second quit skips the drain.
    pub fn request_quit(&mut self) {
        if self.quitting {
            self.should_quit = true;
        } else if self.overlay.has_unsaved_edits()
            || self.create_draft.is_some()
            || self.comment_draft.is_some()
        {
            self.close_overlay();
            let spec = ConfirmSpec::standard(
                "Discard Unsaved Draft?",
                "You have unsaved drafts. Quit anyway?",
            );
            self.open_overlay(OverlayState::ConfirmQuit {
                spec,
                layout: Default::default(),
            });
        } else {
            self.begin_quit();
        }
    }

    pub(crate) fn begin_quit(&mut self) {
        self.quitting = true;
        self.settle_quit();
    }

    pub(crate) fn settle_quit(&mut self) {
        if self.quitting && self.pending_writes == 0 && self.queued_writes() == 0 {
            self.quitting = false;
            self.should_quit = true;
        }
    }

    pub(crate) fn queued_writes(&self) -> usize {
        self.pending_effects
            .iter()
            .filter(|effect| effect.is_write())
            .count()
    }
}
