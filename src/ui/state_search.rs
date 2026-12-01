use std::sync::Arc;

use crate::service::search::RemoteSearchResults;

use super::{
    state::{NavItem, TuiState, UiEffect, ViewMode},
    state_catalog::Catalog,
};

#[derive(Default)]
pub(crate) enum SearchStatus {
    #[default]
    Editing,
    Loading(Arc<str>),
    Ready(RemoteSearchResults),
}

#[derive(Default)]
pub(crate) struct ServerSearch {
    pub query: String,
    pub status: SearchStatus,
    pub selected: usize,
}

impl TuiState {
    pub(crate) fn toggle_search_mode(&mut self) {
        self.server_search = match self.server_search.take() {
            Some(server) => {
                self.search_query = server.query;
                None
            }
            None => Some(ServerSearch {
                query: std::mem::take(&mut self.search_query),
                ..Default::default()
            }),
        };
        self.clamp_selections();
    }

    pub(crate) fn search_text_mut(&mut self) -> &mut String {
        match &mut self.server_search {
            Some(server) => {
                server.status = SearchStatus::Editing;
                &mut server.query
            }
            None => &mut self.search_query,
        }
    }

    pub(crate) fn close_search(&mut self) {
        self.search_active = false;
        self.server_search = None;
    }

    pub(crate) fn submit_server_search(&mut self) {
        let Some(server) = &mut self.server_search else {
            return;
        };
        match &server.status {
            SearchStatus::Editing => {
                let term = Arc::from(server.query.trim());
                let effect = UiEffect::SearchRemote(Arc::clone(&term));
                server.status = SearchStatus::Loading(term);
                self.push_effect(effect);
            }
            SearchStatus::Ready(_) => self.open_server_result(),
            SearchStatus::Loading(_) => {}
        }
    }

    pub(crate) fn complete_server_search(
        &mut self,
        term: Arc<str>,
        result: Result<RemoteSearchResults, String>,
    ) {
        let Some(server) = &mut self.server_search else {
            return;
        };
        if matches!(&server.status, SearchStatus::Loading(wanted) if Arc::ptr_eq(wanted, &term)) {
            server.selected = 0;
            match result {
                Ok(results) => server.status = SearchStatus::Ready(results),
                Err(err) => {
                    server.status = SearchStatus::Editing;
                    self.toast_error(format!("Server search failed: {err}"));
                }
            }
        }
    }

    pub(crate) fn move_server_search_selection(&mut self, delta: isize) {
        if let Some(ServerSearch {
            status: SearchStatus::Ready(results),
            selected,
            ..
        }) = &mut self.server_search
        {
            let count = results.issues.len() + results.projects.len() + results.documents.len();
            *selected = selected
                .saturating_add_signed(delta)
                .min(count.saturating_sub(1));
        }
    }

    fn open_server_result(&mut self) {
        let Some(ServerSearch {
            status: SearchStatus::Ready(results),
            selected,
            ..
        }) = &mut self.server_search
        else {
            return;
        };
        let row = *selected;
        if row < results.issues.len() {
            let issue = results.issues.remove(row);
            let id = issue.id.clone();
            self.close_search();
            self.zoomed_pane = None;
            self.view_mode = ViewMode::List;
            self.upsert_issue_in_memory(issue);
            self.jump_to_nav(|n| matches!(n, NavItem::AllIssues));
            if !self.visible_issues().iter().any(|issue| issue.id == id) {
                self.revealed_issue = Some(id.clone());
            }
            self.select_issue(&id);
            self.open_selected_issue();
        } else if row < results.issues.len() + results.projects.len() {
            let project = results.projects.remove(row - results.issues.len());
            let id = project.id.clone();
            self.close_search();
            self.zoomed_pane = None;
            self.upsert_project_in_memory(project);
            self.jump_to_nav(|n| *n == NavItem::Catalog(Catalog::Projects));
            if let Some(row) = self.visible_projects().iter().position(|p| p.id == id) {
                self.select_catalog_row(row);
            }
            self.open_selected_catalog_row();
        } else {
            let row = row - results.issues.len() - results.projects.len();
            if row < results.documents.len() {
                let document = results.documents.remove(row);
                let id = document.id.clone();
                self.close_search();
                self.zoomed_pane = None;
                self.apply_document(document);
                self.jump_to_nav(|n| *n == NavItem::Catalog(Catalog::Documents));
                if let Some(row) = self.visible_documents().iter().position(|d| d.id == id) {
                    self.select_catalog_row(row);
                }
                self.open_selected_catalog_row();
            }
        }
    }
}
