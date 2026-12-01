//! Saved (custom) views on [`TuiState`]: their Left Rail entries and the issues each lists.
//!
//! Linear applies a view's filter, so the TUI shows what it last answered: the cache at
//! startup, then a fresh answer the first time a view is selected after each sync.

use std::collections::{HashMap, HashSet};

use crate::{
    models::{CustomView, LinearIssue},
    storage::Storage,
    ui::state::{NavItem, TuiState, UiEffect},
};

/// The saved views that list issues, and the issues each listed when last fetched.
#[derive(Debug, Default)]
pub struct SavedViews {
    pub views: Vec<CustomView>,
    issue_ids: HashMap<String, HashSet<String>>,
    /// Views already asked of Linear since the last sync.
    requested: HashSet<String>,
}

impl SavedViews {
    /// Reads the views and their last fetched issue lists from the cache.
    #[must_use]
    pub fn load(storage: &Storage) -> Self {
        let views: Vec<CustomView> = storage
            .list_custom_views()
            .unwrap_or_default()
            .into_iter()
            .filter(|view| view.model_name == "Issue")
            .collect();
        let issue_ids = views
            .iter()
            .map(|view| {
                let issues = storage.list_view_issues(&view.id).unwrap_or_default();
                (view.id.clone(), issues.into_iter().map(|i| i.id).collect())
            })
            .collect();
        Self {
            views,
            issue_ids,
            requested: HashSet::new(),
        }
    }

    #[must_use]
    pub fn lists(&self, view_id: &str, issue_id: &str) -> bool {
        self.issue_ids
            .get(view_id)
            .is_some_and(|ids| ids.contains(issue_id))
    }
}

impl TuiState {
    pub(super) fn current_view(&self) -> Option<&CustomView> {
        let NavItem::SavedView { id, .. } = self.active_nav() else {
            return None;
        };
        self.saved_views.views.iter().find(|view| view.id == *id)
    }

    /// Queues a fetch of the selected saved view's issues, once per view between syncs.
    /// The demo workspace has no Linear to ask: its views keep what the seed recorded.
    pub(super) fn request_active_view(&mut self) {
        let NavItem::SavedView { id, .. } = self.active_nav() else {
            return;
        };
        if self.demo_mode || self.saved_views.requested.contains(id) {
            return;
        }
        self.request_view(id.clone());
    }

    pub(super) fn request_view(&mut self, view_id: String) {
        self.saved_views.requested.insert(view_id.clone());
        self.pending_effects.push(UiEffect::LoadView { view_id });
    }

    /// Records the issues Linear listed for a view, adding the ones not loaded yet.
    pub fn apply_view_issues(&mut self, view_id: &str, issues: Vec<LinearIssue>) {
        let ids = issues.iter().map(|issue| issue.id.clone()).collect();
        self.saved_views.issue_ids.insert(view_id.to_string(), ids);
        for issue in issues {
            self.upsert_issue_in_memory(issue);
        }
    }
}
