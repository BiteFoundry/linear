//! Workspace catalogs on [`TuiState`]: lists that take the main pane in place of the issue
//! list, each with its own cursor: projects (here), documents and initiatives
//! (`state_knowledge.rs`).

use std::collections::HashMap;

use bitefoundry_tui_chrome::{ListModalItem, ListModalState};

use crate::{
    models::{
        LinearDocument, LinearInitiative, LinearProject, ProjectDetail, ProjectHealth,
        ProjectMilestone, ProjectOverview, ProjectUpdate,
    },
    storage::Storage,
    ui::{
        state::{
            CommentModal, CommentTarget, FocusPane, NavItem, OverlayState, PickerKind, TuiState,
            UiEffect,
        },
        state_knowledge::DocumentRequest,
    },
};

/// A workspace list shown in the main pane while its Left Rail entry is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Catalog {
    Projects,
    Documents,
    Initiatives,
}

impl Catalog {
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Projects => "Projects",
            Self::Documents => "Documents",
            Self::Initiatives => "Initiatives",
        }
    }

    /// Keys worth naming in the list header.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Projects => "  [c:new e:edit X:delete M:milestones U:updates l:labels L:links]",
            Self::Documents => "  [c:new e:edit X:delete]",
            Self::Initiatives => "",
        }
    }
}

/// Milestones (in order) and status updates (newest first) of a project, as last fetched.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectExtras {
    pub overview: ProjectOverview,
    pub milestones: Vec<ProjectMilestone>,
    pub updates: Vec<ProjectUpdate>,
}

impl ProjectExtras {
    /// Reads what the cache holds for every project; projects never opened are left out.
    #[must_use]
    pub fn load_all(storage: &Storage) -> HashMap<String, Self> {
        let projects = storage.list_projects().unwrap_or_default();
        let details = projects
            .iter()
            .filter_map(|project| storage.get_project_detail(&project.id).ok().flatten());
        details
            .map(|detail| {
                let extras = Self {
                    overview: detail.overview,
                    milestones: detail.milestones,
                    updates: detail.updates,
                };
                (detail.project.id, extras)
            })
            .filter(|(_, extras)| *extras != Self::default())
            .collect()
    }
}

/// A request about one project. Each answers with the project as the cache then holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectRequest {
    /// Re-read the project, its milestones, and its status updates from Linear.
    Refresh,
    Pick(super::action::overlays_projects::CatalogPicker),
    Create(crate::service::CreateProjectRequest),
    Update(crate::service::UpdateProjectRequest),
    Delete,
    Restore,
    Milestone {
        id: Option<String>,
        input: crate::models::MilestoneInput,
    },
    DeleteMilestone(String),
    SaveLink(crate::models::ProjectLink),
    DeleteLink(String),
    CreateLabel(String, Option<String>),
    EditUpdate {
        id: String,
        body: String,
        health: Option<ProjectHealth>,
    },
    ArchiveUpdate(String),
    Label {
        id: String,
        add: bool,
    },
    PostUpdate {
        body: String,
        health: Option<ProjectHealth>,
    },
}

impl ProjectRequest {
    /// Toast shown once the request landed; a plain refresh stays quiet.
    #[must_use]
    pub const fn done_message(&self) -> Option<&'static str> {
        match self {
            Self::Refresh | Self::Pick(_) => None,
            Self::Create(_) => Some("Project created"),
            Self::Update(_) => Some("Project saved"),
            Self::Delete => Some("Project deleted"),
            Self::Restore => Some("Project restored"),
            Self::Milestone { .. } => Some("Milestone saved"),
            Self::DeleteMilestone(_) => Some("Milestone deleted"),
            Self::EditUpdate { .. } => Some("Project update saved"),
            Self::ArchiveUpdate(_) => Some("Project update archived"),
            Self::SaveLink(_) => Some("Project link saved"),
            Self::DeleteLink(_) => Some("Project link deleted"),
            Self::CreateLabel(..) => Some("Project label created"),
            Self::Label { .. } => Some("Project labels saved"),
            Self::PostUpdate { .. } => Some("Project update posted"),
        }
    }
}

/// Health choices of the status update picker; the last one reports none.
const HEALTH_OPTIONS: [Option<ProjectHealth>; 4] = [
    Some(ProjectHealth::OnTrack),
    Some(ProjectHealth::AtRisk),
    Some(ProjectHealth::OffTrack),
    None,
];

impl TuiState {
    /// The catalog the Left Rail selection shows in the main pane, if any.
    #[must_use]
    pub fn active_catalog(&self) -> Option<Catalog> {
        match self.active_nav() {
            NavItem::Catalog(catalog) => Some(*catalog),
            _ => None,
        }
    }

    /// `true` while the main pane lists issues: neither the Inbox nor a catalog is open.
    #[must_use]
    pub fn issue_list_active(&self) -> bool {
        !self.inbox_active() && self.active_catalog().is_none()
    }

    /// Projects matching the live `/` search.
    #[must_use]
    pub fn visible_projects(&self) -> Vec<&LinearProject> {
        let q = self.search_query.trim().to_lowercase();
        let matches = |text: &Option<String>| {
            text.as_deref()
                .is_some_and(|t| t.to_lowercase().contains(&q))
        };
        self.projects
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.name.to_lowercase().contains(&q)
                    || matches(&p.lead_name)
                    || matches(&p.status_name)
            })
            .collect()
    }

    #[must_use]
    pub fn catalog_len(&self, catalog: Catalog) -> usize {
        match catalog {
            Catalog::Projects => self.visible_projects().len(),
            Catalog::Documents => self.visible_documents().len(),
            Catalog::Initiatives => self.visible_initiatives().len(),
        }
    }

    /// The cursor of `catalog`, kept inside its rows.
    #[must_use]
    pub fn catalog_row(&self, catalog: Catalog) -> usize {
        let last = self.catalog_len(catalog).saturating_sub(1);
        self.catalog_rows
            .get(&catalog)
            .copied()
            .unwrap_or(0)
            .min(last)
    }

    /// The project under the Projects cursor.
    #[must_use]
    pub fn selected_project(&self) -> Option<&LinearProject> {
        let row = self.catalog_row(Catalog::Projects);
        self.visible_projects().get(row).copied()
    }

    /// The document under the Documents cursor.
    #[must_use]
    pub fn selected_document(&self) -> Option<&LinearDocument> {
        let row = self.catalog_row(Catalog::Documents);
        self.visible_documents().get(row).copied()
    }

    /// The initiative under the Initiatives cursor.
    #[must_use]
    pub fn selected_initiative(&self) -> Option<&LinearInitiative> {
        let row = self.catalog_row(Catalog::Initiatives);
        self.visible_initiatives().get(row).copied()
    }

    /// Title and URL of the selected row of the open catalog, for the `y` chords.
    #[must_use]
    pub fn selected_catalog_link(&self) -> Option<(String, Option<String>)> {
        match self.active_catalog()? {
            Catalog::Projects => {
                let project = self.selected_project()?;
                Some((project.name.clone(), project.url.clone()))
            }
            Catalog::Documents => {
                let document = self.selected_document()?;
                Some((document.title.clone(), Some(document.url.clone())))
            }
            Catalog::Initiatives => {
                let initiative = self.selected_initiative()?;
                Some((initiative.name.clone(), initiative.url.clone()))
            }
        }
    }

    /// Puts the open catalog's cursor on `row`.
    pub fn select_catalog_row(&mut self, row: usize) {
        let Some(catalog) = self.active_catalog() else {
            return;
        };
        let row = row.min(self.catalog_len(catalog).saturating_sub(1));
        if self.catalog_rows.insert(catalog, row) != Some(row) {
            self.detail_scroll = 0;
        }
    }

    /// Moves the open catalog's cursor by `delta` rows, stopping at either end.
    pub fn move_catalog_selection(&mut self, delta: isize) {
        if let Some(catalog) = self.active_catalog() {
            self.select_catalog_row(self.catalog_row(catalog).saturating_add_signed(delta));
        }
    }

    /// Moves focus to the inspector and, when signed in, re-reads the selected row from
    /// Linear: a project's milestones and status updates are only fetched once it is opened,
    /// and a document may have been edited elsewhere. Initiatives come with the sync.
    pub fn open_selected_catalog_row(&mut self) {
        self.focus = FocusPane::Detail;
        if self.demo_mode {
            return;
        }
        let effect = match self.active_catalog() {
            Some(Catalog::Projects) => self.selected_project().map(|p| UiEffect::Project {
                project_id: p.id.clone(),
                request: ProjectRequest::Refresh,
            }),
            Some(Catalog::Documents) => self.selected_document().map(|d| UiEffect::Document {
                document_id: d.id.clone(),
                request: DocumentRequest::Refresh,
            }),
            Some(Catalog::Initiatives) | None => None,
        };
        if let Some(effect) = effect {
            self.push_effect(effect);
        }
    }

    /// `u`: asks which health to report with a status update on the selected project.
    pub fn open_project_update(&mut self) {
        if self.active_catalog() != Some(Catalog::Projects) {
            self.toast_warn("Open Projects first (g p)");
            return;
        }
        let Some(project) = self.selected_project().cloned() else {
            self.toast_warn("No project selected");
            return;
        };
        let label =
            |health: &Option<ProjectHealth>| health.map_or("No health", ProjectHealth::label);
        let items = HEALTH_OPTIONS
            .iter()
            .map(|health| ListModalItem::new(label(health), ""))
            .collect();
        let option_ids = HEALTH_OPTIONS
            .iter()
            .map(|health| health.map_or("none", ProjectHealth::as_str).to_string())
            .collect();
        let mut list_state =
            ListModalState::new(format!("Update on {}", project.name), items).with_numbered(true);
        let current = HEALTH_OPTIONS.iter().position(|h| *h == project.health);
        list_state.select(current.unwrap_or(0));
        self.open_overlay(OverlayState::ListPicker {
            kind: PickerKind::ProjectHealth,
            issue_id: project.id,
            state: list_state,
            option_ids,
        });
    }

    /// Opens the composer for a status update reporting the health chosen in the picker.
    pub fn compose_project_update(&mut self, project_id: &str, option: &str) {
        let Some(project) = self.projects.iter().find(|p| p.id == project_id) else {
            return;
        };
        let health = ProjectHealth::parse(option);
        let modal = CommentModal {
            issue_id: project.id.clone(),
            identifier: project.name.clone(),
            title: format!(
                "Health: {}",
                health.map_or("not reported", ProjectHealth::label)
            ),
            body: String::new(),
            initial_body: String::new(),
            target: CommentTarget::ProjectUpdate(health),
            mention_selection: None,
        };
        self.open_overlay(OverlayState::CommentComposer(modal));
    }

    /// Replaces a project and its milestones and status updates with what Linear answered.
    pub fn apply_project_detail(&mut self, detail: ProjectDetail) {
        let extras = ProjectExtras {
            overview: detail.overview,
            milestones: detail.milestones,
            updates: detail.updates,
        };
        self.project_extras
            .insert(detail.project.id.clone(), extras);
        self.upsert_project_in_memory(detail.project);
    }

    pub(crate) fn upsert_project_in_memory(&mut self, project: LinearProject) {
        if project.archived {
            self.projects.retain(|p| p.id != project.id);
            self.project_extras.remove(&project.id);
            self.clamp_selections();
        } else {
            match self.projects.iter_mut().find(|p| p.id == project.id) {
                Some(slot) => *slot = project,
                None => self.projects.push(project),
            }
        }
        self.rebuild_nav_items();
        self.detail_cache.clear();
    }
}
