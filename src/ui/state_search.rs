use std::sync::Arc;

use crate::linear::SemanticSearchHit;

use super::{
    state::{NavItem, TuiState, UiEffect},
    state_catalog::Catalog,
};

#[derive(Default)]
pub(crate) enum SearchStatus {
    #[default]
    Editing,
    Loading(Arc<str>),
    Ready(Vec<SemanticSearchHit>),
}

#[derive(Clone, Debug)]
pub enum RankedSearch {
    Semantic,
    Filter {
        team_id: Option<String>,
        project_id: Option<String>,
    },
}

#[derive(Default)]
pub(crate) struct ServerSearch {
    ranked: Option<RankedSearch>,
    pub query: String,
    pub status: SearchStatus,
    pub selected: usize,
}

impl ServerSearch {
    pub fn label(&self) -> &'static str {
        match self.ranked {
            None => "Server",
            Some(RankedSearch::Semantic) => "Semantic",
            Some(RankedSearch::Filter { .. }) => "Filter",
        }
    }

    pub fn grouped(&self) -> bool {
        self.ranked.is_none()
    }
}

impl TuiState {
    pub(crate) fn toggle_search_mode(&mut self) {
        self.server_search = match self.server_search.take() {
            Some(server) if server.ranked.is_none() => Some(ServerSearch {
                ranked: Some(RankedSearch::Semantic),
                query: server.query,
                ..Default::default()
            }),
            Some(server) if matches!(server.ranked, Some(RankedSearch::Semantic)) => {
                self.search_query = server.query;
                None
            }
            Some(_) => None,
            None => Some(ServerSearch {
                query: std::mem::take(&mut self.search_query),
                ..Default::default()
            }),
        };
        self.clamp_selections();
    }

    pub(crate) fn open_filter_prompt(&mut self) {
        let (team_id, project_id) = match self.active_nav() {
            NavItem::Team { id, .. } => (Some(id.clone()), None),
            NavItem::Project { id, .. } => (None, Some(id.clone())),
            NavItem::ActiveCycle => (self.viewed_cycle().map(|cycle| cycle.team_id.clone()), None),
            _ => (None, None),
        };
        self.zoomed_pane = None;
        self.search_active = true;
        self.server_search = Some(ServerSearch {
            ranked: Some(RankedSearch::Filter {
                team_id,
                project_id,
            }),
            ..Default::default()
        });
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
                let term: Arc<str> = Arc::from(server.query.trim());
                let effect = match server.ranked.clone() {
                    None => UiEffect::SearchRemote(Arc::clone(&term)),
                    Some(kind) => UiEffect::SearchRanked {
                        term: Arc::clone(&term),
                        kind,
                    },
                };
                server.status = SearchStatus::Loading(term);
                self.push_effect(effect);
            }
            SearchStatus::Ready(_) => self.open_server_result(),
            SearchStatus::Loading(_) => {}
        }
    }

    pub(crate) fn complete_search(
        &mut self,
        term: Arc<str>,
        result: Result<Vec<SemanticSearchHit>, String>,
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
                    let label = server.label();
                    self.toast_error(format!("{label} search failed: {err}"));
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
            *selected = selected
                .saturating_add_signed(delta)
                .min(results.len().saturating_sub(1));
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
        if results.is_empty() {
            return;
        }
        let hit = results.remove(*selected);
        let (catalog, row) = match hit {
            SemanticSearchHit::Issue(issue) => return self.open_found_issue(*issue),
            SemanticSearchHit::Project(project) => {
                let id = project.id.clone();
                self.upsert_project_in_memory(project);
                (
                    Catalog::Projects,
                    self.projects.iter().position(|p| p.id == id),
                )
            }
            SemanticSearchHit::Document(document) => {
                let id = document.id.clone();
                self.apply_document(document);
                (
                    Catalog::Documents,
                    self.documents.iter().position(|d| d.id == id),
                )
            }
            SemanticSearchHit::Initiative(initiative) => {
                let row = if let Some(row) =
                    self.initiatives.iter().position(|i| i.id == initiative.id)
                {
                    self.initiatives[row] = initiative;
                    row
                } else {
                    self.initiatives.push(initiative);
                    self.initiatives.len() - 1
                };
                self.detail_cache.clear();
                (Catalog::Initiatives, Some(row))
            }
        };
        self.close_search();
        self.search_query.clear();
        self.zoomed_pane = None;
        self.jump_to_nav(|n| *n == NavItem::Catalog(catalog));
        if let Some(row) = row {
            self.select_catalog_row(row);
            self.open_selected_catalog_row();
        }
    }
}
