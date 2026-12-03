use bitefoundry_tui_chrome::{ConfirmSpec, ListModalItem, ListModalState};
use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
use serde_json::Value;

use crate::models::{CustomView, Favorite, FavoriteKind, LinearIssue, LinearTeam};

use super::{
    chart::scope_progress_lines,
    hitmap::HitTarget,
    state::{
        FocusPane, NavItem, OverlayState, PickerKind, PromptKind, PromptModal, TuiState, UiEffect,
        ViewMode,
    },
    state_catalog::Catalog,
};

const TABS: [&str; 3] = ["Assigned", "Created", "Subscribed"];

#[derive(Debug, Clone)]
pub enum ViewAction {
    Favorite(FavoriteKind, String),
    Unfavorite(String),
    OpenIssue(String),
    Save(String, Option<String>, Value),
    Overwrite(String, Value),
    Delete(String),
}

pub enum ViewChange {
    AddedFavorite(Favorite),
    RemovedFavorite(String),
    OpenIssue(Box<LinearIssue>),
    Saved(CustomView),
    Deleted(String),
}

impl TuiState {
    pub(crate) fn matches_my_issues(&self, issue: &LinearIssue, tab: usize) -> bool {
        self.viewer.as_ref().is_some_and(|viewer| {
            let id = &viewer.viewer.id;
            match tab {
                0 => issue.assignee_id.as_ref() == Some(id),
                1 => issue.creator_id.as_ref() == Some(id),
                _ => issue.subscriber_ids.contains(id),
            }
        })
    }

    pub(crate) fn select_my_issues_tab(&mut self, tab: usize) {
        if self.my_issues_tab != tab {
            self.my_issues_tab = tab;
            self.restore_view_pref();
        }
        self.focus = FocusPane::Main;
        self.select_nav_row(self.selected_nav);
    }

    pub(crate) fn step_issue_view(&mut self, delta: isize) {
        if matches!(self.active_nav(), NavItem::MyIssues) {
            self.select_my_issues_tab((self.my_issues_tab as isize + delta).rem_euclid(3) as usize);
        } else {
            self.step_cycle(delta);
        }
    }

    pub(crate) fn reveal_created_issue(&mut self, id: &str) -> bool {
        if matches!(self.active_nav(), NavItem::MyIssues)
            && !self.visible_issue_refs().any(|issue| issue.id == id)
        {
            self.select_my_issues_tab(1);
            self.select_visible_issue(id);
            return true;
        }
        false
    }

    pub(crate) fn team_feature_enabled(&self, enabled: impl Fn(&LinearTeam) -> bool) -> bool {
        let scope = match self.active_nav() {
            NavItem::Team { id, .. } => Some(id),
            _ => None,
        };
        self.teams
            .iter()
            .any(|team| scope.is_none_or(|id| *id == team.id) && enabled(team))
    }

    pub(crate) fn activate_favorite(&mut self) -> bool {
        let NavItem::Favorite { id, .. } = self.active_nav() else {
            return false;
        };
        let f = self
            .favorites
            .iter()
            .find(|f| f.id == *id)
            .expect("Favorite rail entry")
            .clone();
        self.close_search();
        self.zoomed_pane = None;
        self.focus = FocusPane::Main;
        if let Some(id) = f.issue_id {
            self.push_effect(UiEffect::ManageView(ViewAction::OpenIssue(id)));
        } else if let Some(id) = f.project_id {
            let row = self
                .visible_projects()
                .iter()
                .position(|item| item.id == id);
            self.open_favorite_catalog(Catalog::Projects, row);
        } else if let Some(id) = f
            .custom_view_id
            .filter(|id| self.saved_views.views.iter().any(|v| v.id == *id))
        {
            self.jump_to_nav(
                |item| matches!(item, NavItem::SavedView { id: target, .. } if *target == id),
            );
        } else if let Some(id) = f.document_id {
            let row = self
                .visible_documents()
                .iter()
                .position(|item| item.id == id);
            self.open_favorite_catalog(Catalog::Documents, row);
        } else if let Some(id) = f.cycle_id {
            self.view_cycle(&id);
        } else if let Some(id) = f.team_id {
            self.jump_to_nav(
                |item| matches!(item, NavItem::Team { id: target, .. } if *target == id),
            );
        } else if let Some(url) = f.url {
            self.push_effect(UiEffect::OpenUrl(url));
        }
        true
    }

    fn open_favorite_catalog(&mut self, catalog: Catalog, row: Option<usize>) {
        self.jump_to_nav(|item| *item == NavItem::Catalog(catalog));
        if let Some(row) = row {
            self.select_catalog_row(row);
            self.open_selected_catalog_row();
        }
    }

    fn open_favorite_issue(&mut self, issue: LinearIssue) {
        let id = issue.id.clone();
        self.upsert_issue_in_memory(issue);
        self.jump_to_nav(|item| matches!(item, NavItem::AllIssues));
        self.view_mode = ViewMode::List;
        self.revealed_issue = Some(id.clone());
        self.select_issue(&id);
        self.open_selected_issue();
    }

    pub(crate) fn toggle_favorite(&mut self) {
        let target = match self.active_nav() {
            NavItem::SavedView { id, .. } if self.focus == FocusPane::Nav => {
                Some((FavoriteKind::View, id.clone()))
            }
            NavItem::Project { id, .. } if self.focus == FocusPane::Nav => {
                Some((FavoriteKind::Project, id.clone()))
            }
            NavItem::Catalog(Catalog::Projects) => self
                .selected_project()
                .map(|p| (FavoriteKind::Project, p.id.clone())),
            _ => self.selected_issue().map(|i| (FavoriteKind::Issue, i.id)),
        };
        if let Some((kind, id)) = target {
            let action = self
                .favorites
                .iter()
                .find(|f| f.target(kind) == Some(&id))
                .map_or_else(
                    || ViewAction::Favorite(kind, id.clone()),
                    |f| ViewAction::Unfavorite(f.id.clone()),
                );
            self.push_effect(UiEffect::ManageView(action));
        }
    }

    pub(crate) fn open_save_view(&mut self) {
        match self.active_nav() {
            NavItem::SavedView { id, name } => {
                self.open_overlay(OverlayState::ListPicker {
                    kind: PickerKind::SaveView,
                    issue_id: id.clone(),
                    state: ListModalState::new(
                        "Save view",
                        vec![
                            ListModalItem::new(format!("Overwrite '{name}'"), ""),
                            ListModalItem::new("Save as new view", ""),
                        ],
                    )
                    .with_numbered(true),
                    option_ids: vec!["overwrite".into(), "new".into()],
                });
            }
            _ if self.issue_list_active() && self.view.is_filtering() => self.open_view_name(),
            _ => {}
        }
    }

    pub(crate) fn open_view_name(&mut self) {
        self.open_overlay(OverlayState::Prompt(PromptModal {
            kind: PromptKind::ViewName,
            issue_id: String::new(),
            identifier: String::new(),
            value: String::new(),
        }));
    }

    fn active_filter_data(&self) -> Value {
        if self.view.is_filtering() {
            return self.view.filter_data();
        }
        self.current_view()
            .and_then(|view| view.filter_data.clone())
            .unwrap_or_else(|| self.view.filter_data())
    }

    pub(crate) fn save_new_view(&mut self, name: &str) {
        let team = match self.active_nav() {
            NavItem::Team { id, .. } => Some(id.clone()),
            _ => self.current_view().and_then(|view| view.team_id.clone()),
        };
        self.push_effect(UiEffect::ManageView(ViewAction::Save(
            name.into(),
            team,
            self.active_filter_data(),
        )));
    }

    pub(crate) fn overwrite_view(&mut self, id: &str) {
        self.push_effect(UiEffect::ManageView(ViewAction::Overwrite(
            id.into(),
            self.active_filter_data(),
        )));
    }

    pub(crate) fn confirm_delete_view(&mut self) -> bool {
        if self.focus != FocusPane::Nav {
            return false;
        }
        let NavItem::SavedView { id, name } = self.active_nav() else {
            return false;
        };
        self.open_overlay(OverlayState::ConfirmDeleteView {
            view_id: id.clone(),
            spec: ConfirmSpec::standard(format!("Delete '{name}'?"), ""),
            layout: Default::default(),
        });
        true
    }

    pub(crate) fn delete_view(&mut self, id: String) {
        self.push_effect(UiEffect::ManageView(ViewAction::Delete(id)));
    }

    pub(crate) fn apply_view_change(&mut self, result: ViewChange) {
        let message = match result {
            ViewChange::AddedFavorite(favorite) => {
                self.favorites.retain(|f| f.id != favorite.id);
                self.favorites.push(favorite);
                self.favorites
                    .sort_by(|a, b| a.sort_order.total_cmp(&b.sort_order));
                "Added to Favorites"
            }
            ViewChange::RemovedFavorite(id) => {
                self.favorites.retain(|f| f.id != id);
                "Removed from Favorites"
            }
            ViewChange::OpenIssue(issue) => {
                self.open_favorite_issue(*issue);
                return;
            }
            ViewChange::Saved(view) => {
                let id = view.id.clone();
                self.saved_views.views.retain(|v| v.id != id);
                self.saved_views.views.push(view);
                self.saved_views.views.sort_by(|a, b| a.name.cmp(&b.name));
                self.view = Default::default();
                self.rebuild_nav_items();
                self.jump_to_nav(
                    |n| matches!(n, NavItem::SavedView { id: target, .. } if *target == id),
                );
                self.apply_view_issues(&id, Vec::new());
                self.request_view(id);
                "Saved view"
            }
            ViewChange::Deleted(id) => {
                self.saved_views.views.retain(|v| v.id != id);
                self.favorites
                    .retain(|f| f.custom_view_id.as_deref() != Some(&id));
                if matches!(self.active_nav(), NavItem::SavedView { id: target, .. } if *target == id)
                {
                    self.jump_to_nav(|n| matches!(n, NavItem::AllIssues));
                }
                "Deleted saved view"
            }
        };
        self.rebuild_nav_items();
        self.toast_info(message);
    }
}

pub(super) fn render_view_header(
    buf: &mut Buffer,
    body: &mut Rect,
    state: &mut TuiState,
    ascii: bool,
) {
    if matches!(state.active_nav(), NavItem::MyIssues) && body.height > 1 {
        let mut x = body.x + 1;
        for (tab, label) in TABS.iter().enumerate() {
            let count = state
                .issues
                .iter()
                .filter(|issue| !issue.archived && state.matches_my_issues(issue, tab))
                .count();
            let style = if tab == state.my_issues_tab {
                state.palette.accent()
            } else {
                state.palette.muted()
            };
            let width = body.right().saturating_sub(x);
            let (end, _) = buf.set_stringn(
                x,
                body.y,
                format!("{label} ({count})"),
                usize::from(width),
                style,
            );
            state.hitmap.push(
                Rect::new(x, body.y, end - x, 1),
                HitTarget::MyIssuesTab(tab),
            );
            let separator = if tab + 1 < TABS.len() { " | " } else { "" };
            (x, _) = buf.set_stringn(
                end,
                body.y,
                separator,
                usize::from(body.right() - end),
                state.palette.muted(),
            );
            if body.right() == x {
                break;
            }
        }
        let hint = "  [ ] switch";
        if usize::from(body.right() - x) >= hint.len() {
            buf.set_string(x, body.y, hint, state.palette.muted());
        }
        body.y += 1;
        body.height -= 1;
    } else if matches!(state.active_nav(), NavItem::ActiveCycle) {
        let cycle = state.viewed_cycle().or_else(|| {
            state.cycles.iter().find(|c| {
                c.is_active
                    && !c.scope_history.is_empty()
                    && state
                        .teams
                        .iter()
                        .any(|t| t.id == c.team_id && t.cycles_enabled)
            })
        });
        if let Some(cycle) = cycle.filter(|c| !c.scope_history.is_empty()) {
            for line in scope_progress_lines(
                &cycle.scope_history,
                &cycle.completed_scope_history,
                cycle.progress,
                body.width.into(),
                &state.palette,
                ascii,
            )
            .into_iter()
            .take(body.height.saturating_sub(1).into())
            {
                line.render(Rect { height: 1, ..*body }, buf);
                body.y += 1;
                body.height -= 1;
            }
        }
    }
}
