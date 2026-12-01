use bitefoundry_tui_chrome::{
    printable_text_char, ConfirmOutcome, ConfirmSpec, ListModalItem, ListModalOutcome,
    ListModalState,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::{
    models::{
        EstimationType, IssueTemplate, LinearIssue, LinearLabel, LinearUser, ProjectMilestone,
    },
    service::{issue_ops::team_estimation_choices, UpdateIssueRequest},
    ui::state::{
        CommentModal, CommentTarget, CreateIssueModal, OverlayState, PickerKind, PromptKind,
        PromptModal, TuiState, UiEffect,
    },
};

impl CreateIssueModal {
    pub(super) fn step_team(&mut self, delta: isize, state: &TuiState) {
        if self.teams.is_empty() {
            return;
        }
        self.team_idx =
            (self.team_idx as isize + delta).rem_euclid(self.teams.len() as isize) as usize;
        if !self
            .available_templates(state)
            .any(|t| Some(&t.id) == self.template_id.as_ref())
        {
            self.template_id = None;
            self.labels = None;
        }
    }

    pub(super) fn step_template(&mut self, delta: isize, state: &TuiState) {
        let choices: Vec<_> = self.available_templates(state).collect();
        let selected = choices
            .iter()
            .position(|t| Some(&t.id) == self.template_id.as_ref())
            .map_or(0, |i| i + 1);
        let next = (selected as isize + delta).rem_euclid((choices.len() + 1) as isize) as usize;
        let choice = next.checked_sub(1).map(|index| choices[index]);
        self.template_id = choice.map(|t| t.id.clone());
        let defaults = choice.map(IssueTemplate::defaults).unwrap_or_default();
        if let Some(title) = defaults.title {
            self.title = title;
        }
        if let Some(description) = defaults.description {
            self.description = description;
        }
        if let Some(priority) = defaults.priority {
            self.priority = priority;
        }
        self.labels = defaults.label_ids;
    }

    fn available_templates<'a>(
        &self,
        state: &'a TuiState,
    ) -> impl Iterator<Item = &'a IssueTemplate> {
        let team_id = self
            .teams
            .get(self.team_idx)
            .and_then(|(key, _)| state.teams.iter().find(|t| t.key == *key))
            .map(|t| t.id.as_str());
        state
            .templates
            .iter()
            .filter(move |t| t.team_id.as_deref().is_none_or(|id| Some(id) == team_id))
    }
}

impl CommentModal {
    fn mention_token(&self) -> Option<(usize, &str)> {
        let token = self
            .body
            .rsplit(char::is_whitespace)
            .next()?
            .strip_prefix('@')?;
        (!token.contains('@')
            && !matches!(
                self.target,
                CommentTarget::ProjectUpdate(_) | CommentTarget::EditProjectUpdate { .. }
            ))
        .then_some((self.body.len() - token.len() - 1, token))
    }

    pub(in crate::ui) fn mention_candidates<'a>(
        &self,
        users: &'a [LinearUser],
    ) -> Vec<&'a LinearUser> {
        let Some((_, prefix)) = self.mention_token() else {
            return Vec::new();
        };
        let prefix = prefix.to_lowercase();
        users
            .iter()
            .filter(|user| {
                user.active
                    && user.url.is_some()
                    && [&user.display_name, &user.name]
                        .iter()
                        .any(|name| name.to_lowercase().starts_with(&prefix))
            })
            .collect()
    }

    pub(super) fn update_mention(&mut self, open: bool) {
        if open || self.mention_selection.is_some() {
            self.mention_selection = self.mention_token().map(|_| 0);
        }
    }

    pub(super) fn handle_mention_key(&mut self, key: KeyEvent, users: &[LinearUser]) -> bool {
        let Some(selected) = self.mention_selection else {
            return false;
        };
        if key.code == KeyCode::Esc {
            self.mention_selection = None;
            return true;
        }
        if !matches!(
            key.code,
            KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::Enter
        ) {
            return false;
        }
        let candidates = self.mention_candidates(users);
        match key.code {
            KeyCode::Up => self.mention_selection = Some(selected.saturating_sub(1)),
            KeyCode::Down => {
                self.mention_selection =
                    Some((selected + 1).min(candidates.len().saturating_sub(1)))
            }
            KeyCode::Tab | KeyCode::Enter => {
                let Some((start, _)) = self.mention_token() else {
                    return false;
                };
                let Some(url) = candidates
                    .get(selected)
                    .and_then(|user| user.url.as_deref())
                else {
                    return false;
                };
                self.body.truncate(start);
                self.body.push_str(url);
                self.body.push(' ');
                self.mention_selection = None;
            }
            _ => return false,
        }
        true
    }
}

#[derive(Debug, Clone)]
pub enum IssueOperation {
    ToggleSubscription(Option<String>),
    Delete,
    Restore,
    Remind(String),
    Label { label: String, add: bool },
    CreateLabel { name: String, team_id: String },
    LoadMilestones(String),
    SetMilestone(String),
    MoveTeam(String),
    Triage(crate::service::triage::TriageAction),
}

#[derive(Debug)]
pub struct LabelPicker {
    pub list: ListModalState,
    issue_id: String,
    identifier: String,
    team_id: String,
    query: Option<String>,
    labels: Vec<(LinearLabel, bool)>,
    rows: Vec<Option<String>>,
}

impl LabelPicker {
    fn new(issue: LinearIssue, labels: &[LinearLabel], identifier: String) -> Self {
        let labels = labels
            .iter()
            .filter(|l| l.team_id.as_ref().is_none_or(|team| *team == issue.team_id))
            .map(|l| (l.clone(), issue.label_ids.contains(&l.id)))
            .collect();
        let mut picker = Self {
            list: ListModalState::new("", Vec::new())
                .with_numbered(true)
                .with_footer_hint("[Enter] Toggle   [Esc] Close"),
            issue_id: issue.id,
            identifier,
            team_id: issue.team_id,
            query: None,
            labels,
            rows: Vec::new(),
        };
        picker.filter();
        picker
    }

    fn filter(&mut self) {
        let filter = self.query.as_deref().unwrap_or("").trim();
        let query = filter.to_lowercase();
        let mut exact_match = false;
        self.rows.clear();
        self.list.items.clear();
        self.list.selected = 0;
        let title = format!("Labels · {}", self.identifier);
        self.list.title = match &self.query {
            Some(query) => format!("{title} · Filter: {query}"),
            None => format!("{title} · / Filter"),
        };
        for (label, checked) in &self.labels {
            let name = label.name.to_lowercase();
            exact_match |= name == query;
            if name.contains(&query) {
                self.list
                    .items
                    .push(ListModalItem::new(&label.name, &label.color).with_checked(*checked));
                self.rows.push(Some(label.id.clone()));
            }
        }
        if !query.is_empty() && !exact_match {
            self.list
                .items
                .push(ListModalItem::new(format!("+ Create label '{filter}'"), ""));
            self.rows.push(None);
        }
    }

    pub(super) fn paste(&mut self, text: &str) {
        self.query.get_or_insert_with(String::new).push_str(text);
        self.filter();
    }

    pub(super) fn handle_key(&mut self, state: &mut TuiState, key: KeyEvent) -> bool {
        match (key.code, &mut self.query) {
            (KeyCode::Backspace, Some(query)) => {
                query.pop();
                self.filter();
                return true;
            }
            (KeyCode::Char('/'), None) => {
                self.query = Some(String::new());
                self.filter();
                return true;
            }
            (KeyCode::Char('j' | 'k' | ' ' | '1'..='9'), None) => {}
            _ => {
                if let Some(ch) = printable_text_char(key) {
                    self.query.get_or_insert_with(String::new).push(ch);
                    self.filter();
                    return true;
                }
            }
        }
        match self.list.handle_key(key) {
            ListModalOutcome::Activated(idx) => self.activate(state, idx),
            ListModalOutcome::Closed => false,
            _ => true,
        }
    }

    pub(super) fn activate(&mut self, state: &mut TuiState, idx: usize) -> bool {
        let Some(row) = self.rows.get(idx) else {
            return true;
        };
        if let Some(label_id) = row {
            let Some((label, checked)) = self
                .labels
                .iter_mut()
                .find(|(label, _)| label.id == *label_id)
            else {
                return true;
            };
            let add = !*checked;
            *checked = add;
            self.list.items[idx].checked = Some(add);
            self.list.select(idx);
            state.toggle_picker_label(&self.issue_id, label, add);
            true
        } else {
            state.issue_operation(
                &self.issue_id,
                IssueOperation::CreateLabel {
                    name: self.query.as_deref().unwrap_or("").trim().into(),
                    team_id: self.team_id.clone(),
                },
            );
            false
        }
    }
    pub(crate) fn sync_checks(&mut self, issue: &LinearIssue) {
        if self.issue_id != issue.id {
            return;
        }
        for (label, checked) in &mut self.labels {
            *checked = issue.label_ids.contains(&label.id);
        }
        for (row, item) in self.rows.iter().zip(&mut self.list.items) {
            if let Some(id) = row {
                item.checked = Some(issue.label_ids.contains(id));
            }
        }
    }
}

impl TuiState {
    pub(super) fn open_label_picker(&mut self) {
        if let Some(issue) = self.action_issue() {
            let identifier = self.batch_label(&issue);
            self.open_overlay(OverlayState::LabelPicker(LabelPicker::new(
                issue,
                &self.labels,
                identifier,
            )));
        }
    }

    fn toggle_picker_label(&mut self, id: &str, label: &LinearLabel, add: bool) {
        let mut changed = 0;
        for target in self.batch_targets(id) {
            if label
                .team_id
                .as_ref()
                .is_some_and(|team| *team != target.team_id)
            {
                continue;
            }
            if let Some(issue) = self.issues.iter_mut().find(|i| i.id == target.id) {
                if issue.set_label(label, add) {
                    self.issue_operation(
                        &target.id,
                        IssueOperation::Label {
                            label: label.id.clone(),
                            add,
                        },
                    );
                    changed += 1;
                }
            }
        }
        self.detail_cache.clear();
        self.clamp_selections();
        let message = if add { "Added label" } else { "Removed label" };
        if changed > 1 {
            self.toast_info(format!("{message} · {changed} issues"));
        } else if changed == 1 {
            self.toast_info(message);
        }
    }

    pub(super) fn toggle_issue_subscription(&mut self) {
        if let Some(issue) = self.selected_issue() {
            let viewer = self.viewer.as_ref().map(|ctx| ctx.viewer.id.clone());
            self.issue_operation(&issue.id, IssueOperation::ToggleSubscription(viewer));
        }
    }

    pub(super) fn open_delete_issue_confirm(&mut self) {
        if let Some(issue) = self.selected_issue() {
            let spec = ConfirmSpec::standard(
                format!("Delete {}?", issue.identifier),
                "Move this issue to trash.",
            );
            self.open_overlay(OverlayState::ConfirmDeleteIssue {
                issue_id: issue.id,
                spec,
                layout: Default::default(),
            });
        }
    }

    pub fn delete_issue_confirmed(&mut self, id: &str) {
        self.issue_operation(id, IssueOperation::Delete);
    }

    pub(super) fn open_restore_issue_prompt(&mut self) {
        self.open_overlay(OverlayState::Prompt(PromptModal {
            kind: PromptKind::RestoreIssue,
            issue_id: String::new(),
            identifier: String::new(),
            value: String::new(),
        }));
    }

    pub(crate) fn submit_issue_op_prompt(&mut self, modal: &PromptModal) -> bool {
        let value = modal.value.trim();
        if value.is_empty() {
            return false;
        }
        if modal.kind == PromptKind::Reminder {
            self.issue_operation(&modal.issue_id, IssueOperation::Remind(value.into()));
        } else {
            self.issue_operation(value, IssueOperation::Restore);
        }
        true
    }

    pub(super) fn open_issue_reminder(&mut self) {
        if let Some(issue) = self.selected_issue() {
            self.issue_picker(
                PickerKind::Reminder,
                &issue,
                "Remind me",
                [
                    ("1h".into(), "In 1 hour".into()),
                    ("tomorrow-9am".into(), "Tomorrow 09:00".into()),
                    ("next-monday-9am".into(), "Next Monday 09:00".into()),
                    (String::new(), "Custom YYYY-MM-DD HH:MM".into()),
                ],
                0,
            );
        }
    }

    pub(super) fn open_estimate_picker(&mut self) {
        let Some(issue) = self.action_issue() else {
            return;
        };
        let entries = self
            .teams
            .iter()
            .find(|t| t.id == issue.team_id)
            .map(team_estimation_choices)
            .unwrap_or_default();
        if entries.is_empty() {
            self.toast_warn(format!("Estimates disabled for {}", issue.team_key));
            return;
        }
        let selected = entries
            .iter()
            .position(|(points, _)| Some(*points) == issue.estimate)
            .unwrap_or(entries.len());
        let options = entries
            .into_iter()
            .map(|(points, label)| (points.to_string(), label))
            .chain([(String::new(), "Clear estimate".into())]);
        self.issue_picker(PickerKind::Estimate, &issue, "Estimate", options, selected);
    }

    pub(super) fn open_milestone_picker(&mut self) {
        let Some(issue) = self.selected_issue() else {
            return;
        };
        let Some(project) = &issue.project_id else {
            self.toast_info("Assign the issue to a project to choose a milestone");
            return;
        };
        let milestones = self
            .project_extras
            .get(project)
            .map_or(&[][..], |e| e.milestones.as_slice());
        self.set_milestone_picker(&issue, milestones.to_vec());
        if !self.demo_mode {
            self.issue_operation(&issue.id, IssueOperation::LoadMilestones(project.clone()));
        }
    }

    pub(crate) fn set_milestone_picker(
        &mut self,
        issue: &LinearIssue,
        milestones: Vec<ProjectMilestone>,
    ) {
        let selected = milestones
            .iter()
            .position(|m| Some(&m.id) == issue.project_milestone_id.as_ref())
            .map_or(0, |i| i + 1);
        self.issue_picker(
            PickerKind::Milestone,
            issue,
            "Milestone",
            std::iter::once((String::new(), "Clear milestone".into()))
                .chain(milestones.into_iter().map(|m| (m.id, m.name))),
            selected,
        );
    }

    pub(super) fn open_move_team_picker(&mut self) {
        if let Some(issue) = self.selected_issue() {
            let teams: Vec<_> = self
                .teams
                .iter()
                .filter(|t| t.id != issue.team_id)
                .map(|t| (t.id.clone(), format!("{} · {}", t.key, t.name)))
                .collect();
            self.issue_picker(PickerKind::MoveTeam, &issue, "Move to team", teams, 0);
        }
    }

    fn issue_picker(
        &mut self,
        kind: PickerKind,
        issue: &LinearIssue,
        title: &str,
        options: impl IntoIterator<Item = (String, String)>,
        selected: usize,
    ) {
        let (option_ids, items) = options
            .into_iter()
            .map(|(id, name)| (id, ListModalItem::new(name, "")))
            .unzip();
        let mut state = ListModalState::new(format!("{title} · {}", issue.identifier), items)
            .with_numbered(true);
        state.select(selected);
        self.open_overlay(OverlayState::ListPicker {
            kind,
            issue_id: issue.id.clone(),
            state,
            option_ids,
        });
    }

    pub(super) fn apply_issue_ops_picker(&mut self, kind: PickerKind, id: &str, option: &str) {
        match kind {
            PickerKind::Estimate => {
                let estimate = option.parse::<f64>().ok();
                self.update_issues(id, "Set estimate", |state, issue| {
                    let team = state.teams.iter().find(|t| t.id == issue.team_id)?;
                    let valid =
                        estimate.map_or(team.estimation_type != EstimationType::NotUsed, |value| {
                            team_estimation_choices(team)
                                .iter()
                                .any(|(points, _)| *points == value)
                        });
                    valid.then(|| UpdateIssueRequest {
                        estimate,
                        clear_estimate: estimate.is_none(),
                        ..Default::default()
                    })
                });
            }
            PickerKind::Reminder if option.is_empty() => self.open_prompt(PromptKind::Reminder),
            PickerKind::Reminder => self.issue_operation(id, IssueOperation::Remind(option.into())),
            PickerKind::Milestone => {
                self.issue_operation(id, IssueOperation::SetMilestone(option.into()))
            }
            PickerKind::MoveTeam => {
                self.issue_operation(id, IssueOperation::MoveTeam(option.into()))
            }
            _ => unreachable!("issue operation picker"),
        }
    }

    pub(super) fn issue_operation(&mut self, id: &str, operation: IssueOperation) {
        self.push_effect(UiEffect::IssueOperation(id.into(), operation));
    }

    pub(crate) fn issue_estimate_label(&self, issue: &LinearIssue) -> Option<String> {
        let estimate = issue.estimate?;
        let team = self.teams.iter().find(|t| t.id == issue.team_id)?;
        if team.estimation_type == EstimationType::NotUsed {
            return None;
        }
        if team.estimation_type == EstimationType::TShirt {
            return team_estimation_choices(team)
                .into_iter()
                .find_map(|(points, label)| (points == estimate).then_some(label));
        }
        Some(format!("{estimate} pts"))
    }
}

pub(super) fn handle_delete_confirm(
    state: &mut TuiState,
    id: &str,
    spec: &ConfirmSpec,
    key: KeyEvent,
) -> bool {
    match spec.handle_key(key) {
        ConfirmOutcome::Confirmed => {
            state.delete_issue_confirmed(id);
            false
        }
        ConfirmOutcome::Cancelled => false,
        ConfirmOutcome::Ignored => true,
    }
}
