use bitefoundry_tui_chrome::{
    centered_modal_rect, clear_box_area, printable_text_char, truncate_width, ConfirmSpec,
    ListModalItem, ListModalState,
};
use ratatui::{
    buffer::Buffer,
    crossterm::event::{KeyCode, KeyEvent},
    layout::Rect,
    widgets::{Block, BorderType, Borders, Widget},
};

use crate::{
    models::{MilestoneInput, ProjectHealth},
    service::{documents::DocumentTarget, CreateProjectRequest, UpdateProjectRequest},
    ui::{
        hitmap::HitTarget,
        state::{
            CommentModal, CommentTarget, OverlayState, PickerKind, PromptKind, PromptModal,
            TuiState, UiEffect,
        },
        state_catalog::{Catalog, ProjectRequest},
        state_knowledge::DocumentRequest,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogPicker {
    Milestones,
    MilestoneActions,
    Updates,
    UpdateActions,
    UpdateHealth,
    Labels,
    Links,
}

#[derive(Debug)]
pub enum CatalogDelete {
    Entry(Catalog, String),
    Link(String, String),
}

#[derive(Debug)]
pub(super) enum FormKind {
    Project { id: Option<String> },
    Milestone { project: String, id: Option<String> },
    Document(Option<DocumentTarget>),
    V04(super::overlays_v04::FormAction),
}

#[derive(Debug)]
pub struct CatalogForm {
    kind: FormKind,
    title: &'static str,
    fields: Vec<(&'static str, String)>,
    initial: Vec<String>,
    projects: Vec<(String, String)>,
    project: usize,
    row: usize,
}

impl CatalogForm {
    pub(super) fn new(
        kind: FormKind,
        title: &'static str,
        fields: Vec<(&'static str, String)>,
    ) -> Self {
        let initial = fields.iter().map(|(_, value)| value.clone()).collect();
        Self {
            kind,
            title,
            fields,
            initial,
            projects: Vec::new(),
            project: 0,
            row: 0,
        }
    }

    pub(super) fn paste(&mut self, text: &str) {
        if let Some((_, value)) = self.fields.get_mut(self.row) {
            value.push_str(text);
        }
    }

    pub(super) fn handle_key(&mut self, state: &mut TuiState, key: KeyEvent) -> bool {
        let rows = self.fields.len() + usize::from(!self.projects.is_empty());
        match key.code {
            KeyCode::Esc => return false,
            KeyCode::Enter => return !self.submit(state),
            KeyCode::Tab | KeyCode::Down => self.row = (self.row + 1) % rows,
            KeyCode::BackTab | KeyCode::Up => self.row = (self.row + rows - 1) % rows,
            KeyCode::Left if self.row == self.fields.len() => {
                self.project = (self.project + self.projects.len() - 1) % self.projects.len();
            }
            KeyCode::Right if self.row == self.fields.len() => {
                self.project = (self.project + 1) % self.projects.len();
            }
            KeyCode::Backspace => {
                if let Some((_, value)) = self.fields.get_mut(self.row) {
                    value.pop();
                }
            }
            _ => {
                if let (Some((_, value)), Some(ch)) =
                    (self.fields.get_mut(self.row), printable_text_char(key))
                {
                    value.push(ch);
                }
            }
        }
        true
    }

    fn submit(&self, state: &mut TuiState) -> bool {
        let value = |i: usize| self.fields[i].1.trim().to_string();
        let present = |i| {
            self.fields
                .get(i)
                .map(|_| value(i))
                .filter(|s| !s.is_empty())
        };
        let changed = |i: usize| Some(value(i)).filter(|v| v != self.initial[i].trim());
        let Some(name) = present(0) else {
            state.toast_warn(if matches!(self.kind, FormKind::Document(_)) {
                "Enter a title"
            } else {
                "Enter a name"
            });
            return false;
        };
        match &self.kind {
            FormKind::Project { id: None } => {
                let request = CreateProjectRequest {
                    name,
                    teams: value(1)
                        .split(',')
                        .map(str::trim)
                        .filter(|team| !team.is_empty())
                        .map(str::to_owned)
                        .collect(),
                    lead: present(2),
                    status: present(3),
                    start_date: present(4),
                    target_date: present(5),
                    ..Default::default()
                };
                state.project_request(String::new(), ProjectRequest::Create(request));
            }
            FormKind::Project { id: Some(id) } => {
                let request = UpdateProjectRequest {
                    name: Some(name),
                    lead: changed(1),
                    status: changed(2),
                    start_date: changed(3),
                    target_date: changed(4),
                    ..Default::default()
                };
                state.project_request(id.clone(), ProjectRequest::Update(request));
            }
            FormKind::Milestone { project, id } => {
                let target_date = if id.is_some() { changed(1) } else { present(1) };
                let input = MilestoneInput {
                    name: Some(name),
                    description: None,
                    target_date,
                };
                state.project_request(
                    project.clone(),
                    ProjectRequest::Milestone {
                        id: id.clone(),
                        input,
                    },
                );
            }
            FormKind::Document(target) => {
                let project = || DocumentTarget::Project(self.projects[self.project].0.clone());
                let target = target.clone().unwrap_or_else(project);
                state.push_effect(UiEffect::CreateDocumentInEditor(target, name));
            }
            FormKind::V04(action) => return action.submit(state, name, present(1)),
        }
        true
    }

    pub(crate) fn render(&self, buf: &mut Buffer, area: Rect, state: &mut TuiState) {
        let rect = centered_modal_rect(area, 64, 6 + self.fields.len() as u16);
        clear_box_area(buf, rect);
        state.hitmap.push(rect, HitTarget::OverlayBody(rect));
        let palette = &state.palette;
        let block = Block::default()
            .title(format!(" {} ", self.title))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(palette.rule_focused())
            .style(palette.modal_surface());
        let inner = block.inner(rect);
        block.render(rect, buf);
        let width = usize::from(inner.width.saturating_sub(2));
        let x = inner.x.saturating_add(1);
        let project = self
            .projects
            .get(self.project)
            .map(|(_, name)| ("Project", name.clone()));
        for (index, (label, value)) in self.fields.iter().cloned().chain(project).enumerate() {
            let y = inner.y.saturating_add(index as u16);
            if y >= inner.bottom().saturating_sub(1) {
                break;
            }
            let style = if index == self.row {
                palette.selected()
            } else {
                palette.primary()
            };
            let text = format!("{label:<14} {value}");
            buf.set_stringn(x, y, truncate_width(&text, width), width, style);
        }
        if inner.height > 0 {
            let hint = if self.projects.is_empty() {
                "Tab Field | Enter Save | Esc Cancel"
            } else {
                "Tab Field | Left/Right Project | Enter Open editor | Esc Cancel"
            };
            buf.set_stringn(
                x,
                inner.bottom() - 1,
                truncate_width(hint, width),
                width,
                palette.muted(),
            );
        }
    }
}

impl TuiState {
    pub(super) fn catalog_shortcut(&mut self, key: KeyCode) -> bool {
        match (self.active_catalog(), key) {
            (Some(Catalog::Projects), KeyCode::Char('c')) => self.project_form(false),
            (Some(Catalog::Projects), KeyCode::Char('e')) => self.project_form(true),
            (Some(Catalog::Documents), KeyCode::Char('c')) => self.document_form(),
            (Some(catalog @ (Catalog::Projects | Catalog::Documents)), KeyCode::Char('X')) => {
                self.confirm_catalog_delete(catalog);
            }
            (Some(Catalog::Projects), KeyCode::Char(key @ ('M' | 'U' | 'l' | 'L'))) => {
                let kind = match key {
                    'M' => CatalogPicker::Milestones,
                    'U' => CatalogPicker::Updates,
                    'L' => CatalogPicker::Links,
                    _ => CatalogPicker::Labels,
                };
                if let Some(id) = self.selected_project().map(|p| p.id.clone()) {
                    if self.demo_mode && self.project_extras.contains_key(&id) {
                        self.show_catalog_picker(kind, &id);
                    } else {
                        self.project_request(id, ProjectRequest::Pick(kind));
                    }
                }
            }
            _ => return false,
        }
        true
    }

    fn project_form(&mut self, edit: bool) {
        let project = self.selected_project().filter(|_| edit);
        if edit && project.is_none() {
            return;
        }
        let mut fields = vec![("Name", project.map(|p| p.name.clone()).unwrap_or_default())];
        if !edit {
            let team = self
                .teams
                .first()
                .map(|t| t.key.clone())
                .unwrap_or_default();
            fields.push(("Teams", team));
        }
        fields.extend([
            (
                "Lead",
                project
                    .and_then(|p| p.lead_name.clone())
                    .unwrap_or_default(),
            ),
            (
                "Status",
                project
                    .and_then(|p| p.status_name.clone())
                    .unwrap_or_default(),
            ),
            (
                "Start date",
                project
                    .and_then(|p| p.start_date.clone())
                    .unwrap_or_default(),
            ),
            (
                "Target date",
                project
                    .and_then(|p| p.target_date.clone())
                    .unwrap_or_default(),
            ),
        ]);
        let kind = FormKind::Project {
            id: project.map(|p| p.id.clone()),
        };
        let title = if edit {
            "Edit project"
        } else {
            "Create project"
        };
        self.open_overlay(OverlayState::CatalogForm(CatalogForm::new(
            kind, title, fields,
        )));
    }

    fn document_form(&mut self) {
        let mut form = CatalogForm::new(
            FormKind::Document(None),
            "Create document",
            vec![("Title", String::new())],
        );
        form.projects = self
            .projects
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        if form.projects.is_empty() {
            self.toast_warn("Create a project to attach the document to");
            return;
        }
        self.open_overlay(OverlayState::CatalogForm(form));
    }

    fn confirm_catalog_delete(&mut self, catalog: Catalog) {
        let (selected, noun) = match catalog {
            Catalog::Projects => (self.selected_project().map(|p| (&p.id, &p.name)), "project"),
            Catalog::Documents => (
                self.selected_document().map(|d| (&d.id, &d.title)),
                "document",
            ),
            Catalog::Initiatives => return,
        };
        if let Some((id, name)) = selected {
            self.open_overlay(OverlayState::ConfirmCatalogDelete {
                target: CatalogDelete::Entry(catalog, id.clone()),
                spec: ConfirmSpec::standard(
                    format!("Delete {noun} {name}?"),
                    format!("Move this {noun} to trash."),
                ),
                layout: Default::default(),
            });
        }
    }

    pub(super) fn open_catalog_restore(&mut self, catalog: Catalog) {
        self.open_overlay(OverlayState::Prompt(PromptModal {
            kind: PromptKind::RestoreCatalog(catalog),
            issue_id: String::new(),
            identifier: String::new(),
            value: String::new(),
        }));
    }

    pub(crate) fn catalog_archive_action(&mut self, catalog: Catalog, id: String, restore: bool) {
        match catalog {
            Catalog::Projects => self.project_request(
                id,
                if restore {
                    ProjectRequest::Restore
                } else {
                    ProjectRequest::Delete
                },
            ),
            Catalog::Documents => self.push_effect(UiEffect::Document {
                document_id: id,
                request: if restore {
                    DocumentRequest::Restore
                } else {
                    DocumentRequest::Delete
                },
            }),
            Catalog::Initiatives => {}
        }
    }

    pub(super) fn project_request(&mut self, project_id: String, request: ProjectRequest) {
        self.push_effect(UiEffect::Project {
            draft: None,
            project_id,
            request,
        });
    }

    pub(crate) fn show_catalog_picker(&mut self, kind: CatalogPicker, id: &str) {
        use CatalogPicker::*;
        let Some(extras) = self.project_extras.get(id) else {
            return;
        };
        let mut rows = Vec::new();
        let title = match kind {
            Milestones => {
                rows.push((String::new(), ListModalItem::new("+ Add milestone", "")));
                rows.extend(extras.milestones.iter().map(|m| {
                    (
                        m.id.clone(),
                        ListModalItem::new(&m.name, m.target_date.as_deref().unwrap_or_default()),
                    )
                }));
                "Milestones"
            }
            Updates => {
                rows.extend(extras.updates.iter().map(|u| {
                    (
                        u.id.clone(),
                        ListModalItem::new(
                            u.body.lines().next().unwrap_or(""),
                            u.created_at.get(..10).unwrap_or(&u.created_at),
                        ),
                    )
                }));
                "Project updates"
            }
            Labels => {
                let storage = self.view_pref_storage.as_ref();
                let labels = storage.and_then(|storage| storage.list_project_labels().ok());
                let labels = labels.as_deref().unwrap_or(&self.project_labels);
                rows.extend(labels.iter().filter(|l| !l.is_group).map(|l| {
                    let mut item = ListModalItem::new(&l.name, "");
                    item.checked = Some(extras.overview.label_ids.contains(&l.id));
                    (l.id.clone(), item)
                }));
                rows.push((
                    String::new(),
                    ListModalItem::new("+ Create workspace project label", ""),
                ));
                "Project labels"
            }
            Links => {
                rows = super::overlays_v04::project_link_rows(&extras.overview.external_links);
                "Project external links"
            }
            _ => return,
        };
        if rows.is_empty() {
            self.toast_info(format!("No {}", title.to_lowercase()));
        } else {
            self.catalog_picker(kind, id, title, rows);
        }
    }

    fn catalog_picker(
        &mut self,
        kind: CatalogPicker,
        id: &str,
        title: &str,
        rows: Vec<(String, ListModalItem)>,
    ) {
        let (option_ids, items) = rows.into_iter().unzip();
        self.open_overlay(OverlayState::ListPicker {
            kind: PickerKind::Catalog(kind),
            issue_id: id.into(),
            state: ListModalState::new(title, items),
            option_ids,
        });
    }

    pub(super) fn pick_catalog_row(&mut self, kind: CatalogPicker, id: &str, option: &str) {
        use CatalogPicker::*;
        match kind {
            Milestones if option.is_empty() => self.milestone_form(id, None),
            Milestones => self.catalog_picker(
                MilestoneActions,
                id,
                "Milestone",
                vec![
                    (
                        format!("edit:{option}"),
                        ListModalItem::new("Edit name and target date", ""),
                    ),
                    (
                        format!("delete:{option}"),
                        ListModalItem::new("Delete milestone", ""),
                    ),
                ],
            ),
            MilestoneActions => {
                if let Some(milestone) = option.strip_prefix("edit:") {
                    self.milestone_form(id, Some(milestone));
                } else if let Some(milestone) = option.strip_prefix("delete:") {
                    self.project_request(
                        id.into(),
                        ProjectRequest::DeleteMilestone(milestone.into()),
                    );
                }
            }
            Updates => self.catalog_picker(
                UpdateActions,
                id,
                "Project update",
                vec![
                    (
                        format!("edit:{option}"),
                        ListModalItem::new("Edit body and health", ""),
                    ),
                    (
                        format!("archive:{option}"),
                        ListModalItem::new("Archive update", ""),
                    ),
                ],
            ),
            UpdateActions => {
                if let Some(update) = option.strip_prefix("edit:") {
                    let rows = [
                        ProjectHealth::OnTrack,
                        ProjectHealth::AtRisk,
                        ProjectHealth::OffTrack,
                    ]
                    .map(|h| {
                        (
                            format!("{}:{update}", h.as_str()),
                            ListModalItem::new(h.label(), ""),
                        )
                    });
                    let mut choices = vec![(
                        format!("keep:{update}"),
                        ListModalItem::new("Keep current health", ""),
                    )];
                    choices.extend(rows);
                    self.catalog_picker(UpdateHealth, id, "Health", choices);
                } else if let Some(update) = option.strip_prefix("archive:") {
                    self.project_request(id.into(), ProjectRequest::ArchiveUpdate(update.into()));
                }
            }
            UpdateHealth => {
                if let Some((health, update)) = option.split_once(':') {
                    self.compose_update_edit(id, update, ProjectHealth::parse(health));
                }
            }
            Labels if option.is_empty() => self.open_project_label_form(id),
            Labels => {
                let Some(extras) = self.project_extras.get(id) else {
                    return;
                };
                let add = !extras.overview.label_ids.iter().any(|l| l == option);
                self.project_request(
                    id.into(),
                    ProjectRequest::Label {
                        id: option.into(),
                        add,
                    },
                );
            }
            Links => self.pick_project_link_action(id, option),
        }
    }

    fn milestone_form(&mut self, project: &str, id: Option<&str>) {
        let milestone = id.and_then(|id| {
            self.project_extras
                .get(project)?
                .milestones
                .iter()
                .find(|m| m.id == id)
        });
        let fields = vec![
            (
                "Name",
                milestone.map(|m| m.name.clone()).unwrap_or_default(),
            ),
            (
                "Target date",
                milestone
                    .and_then(|m| m.target_date.clone())
                    .unwrap_or_default(),
            ),
        ];
        let kind = FormKind::Milestone {
            project: project.into(),
            id: id.map(str::to_owned),
        };
        let title = if id.is_some() {
            "Edit milestone"
        } else {
            "Add milestone"
        };
        self.open_overlay(OverlayState::CatalogForm(CatalogForm::new(
            kind, title, fields,
        )));
    }

    fn compose_update_edit(&mut self, id: &str, update_id: &str, health: Option<ProjectHealth>) {
        let Some(project) = self.projects.iter().find(|p| p.id == id) else {
            return;
        };
        let Some(update) = self
            .project_extras
            .get(id)
            .and_then(|p| p.updates.iter().find(|u| u.id == update_id))
        else {
            return;
        };
        self.open_comment_composer(CommentModal {
            issue_id: id.into(),
            identifier: project.name.clone(),
            title: "Edit project update".into(),
            body: update.body.clone(),
            initial_body: update.body.clone(),
            target: CommentTarget::EditProjectUpdate {
                id: update_id.into(),
                health,
            },
            mention_selection: None,
        });
    }

    pub(super) fn open_project_links(&mut self) -> bool {
        if self.active_catalog() != Some(Catalog::Projects) {
            return false;
        }
        let Some(project) = self.selected_project() else {
            return false;
        };
        let Some(extras) = self.project_extras.get(&project.id) else {
            return false;
        };
        match extras.overview.external_links.as_slice() {
            [] => false,
            [link] => {
                self.push_effect(UiEffect::OpenUrl(link.url.clone()));
                true
            }
            _ => {
                let id = project.id.clone();
                self.show_catalog_picker(CatalogPicker::Links, &id);
                true
            }
        }
    }

    pub(super) fn click_project_link(&mut self, index: usize) {
        if let Some(link) = self
            .selected_project()
            .and_then(|project| self.project_extras.get(&project.id))
            .and_then(|extras| extras.overview.external_links.get(index))
        {
            self.push_effect(UiEffect::OpenUrl(link.url.clone()));
        }
    }
}

pub(super) fn handle_catalog_delete_key(
    state: &mut TuiState,
    target: &CatalogDelete,
    spec: &ConfirmSpec,
    key: KeyEvent,
) -> bool {
    use bitefoundry_tui_chrome::ConfirmOutcome;
    match spec.handle_key(key) {
        ConfirmOutcome::Confirmed => state.apply_catalog_delete(target),
        ConfirmOutcome::Cancelled => {}
        ConfirmOutcome::Ignored => return true,
    }
    false
}
