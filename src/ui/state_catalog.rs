//! Workspace catalogs on [`TuiState`]: lists that take the main pane in place of the issue
//! list, each with its own cursor. Projects are the first one.

use std::collections::HashMap;

use bitefoundry_tui_chrome::{ListModalItem, ListModalState};

use crate::{
    models::{LinearProject, ProjectDetail, ProjectHealth, ProjectMilestone, ProjectUpdate},
    storage::Storage,
    ui::state::{
        CommentModal, CommentTarget, FocusPane, NavItem, OverlayState, PickerKind, TuiState,
        UiEffect,
    },
};

/// A workspace list shown in the main pane while its Left Rail entry is selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Catalog {
    Projects,
}

impl Catalog {
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Projects => "Projects",
        }
    }
}

/// Milestones (in order) and status updates (newest first) of a project, as last fetched.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectExtras {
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
            Self::Refresh => None,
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
    /// Linear: a project's milestones and status updates are only fetched once it is opened.
    pub fn open_selected_catalog_row(&mut self) {
        self.focus = FocusPane::Detail;
        if self.demo_mode {
            return;
        }
        if let Some(project_id) = self.selected_project().map(|p| p.id.clone()) {
            self.push_effect(UiEffect::Project {
                project_id,
                request: ProjectRequest::Refresh,
            });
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
            target: CommentTarget::ProjectUpdate(health),
        };
        self.open_overlay(OverlayState::CommentComposer(modal));
    }

    /// Replaces a project and its milestones and status updates with what Linear answered.
    pub fn apply_project_detail(&mut self, detail: ProjectDetail) {
        let extras = ProjectExtras {
            milestones: detail.milestones,
            updates: detail.updates,
        };
        self.project_extras
            .insert(detail.project.id.clone(), extras);
        match self.projects.iter_mut().find(|p| p.id == detail.project.id) {
            Some(slot) => *slot = detail.project,
            None => self.projects.push(detail.project),
        }
        self.rebuild_nav_items();
        self.detail_cache.clear();
    }
}
