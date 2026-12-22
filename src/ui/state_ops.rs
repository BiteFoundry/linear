//! Workspace bootstrap, filtering, Kanban projection, optimistic mutation + rollback,
//! and modal builder helpers for [`TuiState`].

use std::collections::{hash_map::Entry, HashMap, HashSet};

use crate::{
    models::{IssueDetail, LinearIssue, WorkflowStateType},
    ui::{
        state::{BoardColumnData, NavItem, TuiState, UiEffect, ViewMode},
        state_catalog::Catalog,
    },
};

/// Fallback Kanban columns before workflow metadata is available.
pub const BOARD_COLUMNS: &[(&str, WorkflowStateType)] = &[
    ("Backlog", WorkflowStateType::Backlog),
    ("Todo", WorkflowStateType::Unstarted),
    ("In Progress", WorkflowStateType::Started),
    ("Done", WorkflowStateType::Completed),
];

impl TuiState {
    /// Rebuilds the Left Rail, keeping the selection on the entry it was on.
    pub fn rebuild_nav_items(&mut self) {
        let active = self.active_nav().clone();
        let mut items = vec![NavItem::Inbox, NavItem::MyIssues];
        if self.team_feature_enabled(|team| team.triage_enabled) {
            items.push(NavItem::Triage);
        }
        if self.team_feature_enabled(|team| team.cycles_enabled) {
            items.push(NavItem::ActiveCycle);
        }
        items.push(NavItem::AllIssues);
        for favorite in &self.favorites {
            items.push(NavItem::Favorite {
                id: favorite.id.clone(),
                name: favorite.label.clone(),
            });
        }
        for view in &self.saved_views.views {
            items.push(NavItem::SavedView {
                id: view.id.clone(),
                name: view.name.clone(),
            });
        }
        for catalog in [Catalog::Projects, Catalog::Documents, Catalog::Initiatives] {
            items.push(NavItem::Catalog(catalog));
        }
        for team in &self.teams {
            items.push(NavItem::Team {
                id: team.id.clone(),
                key: team.key.clone(),
                name: team.name.clone(),
            });
        }
        for proj in &self.projects {
            items.push(NavItem::Project {
                id: proj.id.clone(),
                name: proj.name.clone(),
            });
        }
        self.nav_items = items;
        if let Some(idx) = self.nav_items.iter().position(|item| *item == active) {
            self.selected_nav = idx;
        } else {
            self.selected_nav = self
                .nav_items
                .iter()
                .position(|item| *item == NavItem::AllIssues)
                .expect("All Issues rail entry");
            self.restore_view_pref();
        }
    }

    /// Counts non-archived issues belonging to a specific Left Rail item; for the Inbox,
    /// unread notifications.
    #[must_use]
    pub fn count_for_nav(&self, nav: &NavItem) -> usize {
        self.nav_counts(&[nav])[0]
    }

    /// [`Self::count_for_nav`] of each of `navs`, from one pass over the issues.
    pub(crate) fn nav_counts(&self, navs: &[&NavItem]) -> Vec<usize> {
        let mut counts: Vec<usize> = navs
            .iter()
            .map(|nav| match nav {
                NavItem::Inbox => self.unread_notification_count(),
                NavItem::Catalog(Catalog::Projects) => self.projects.len(),
                NavItem::Catalog(Catalog::Documents) => self.documents.len(),
                NavItem::Catalog(Catalog::Initiatives) => self.initiatives.len(),
                _ => 0,
            })
            .collect();
        for issue in self.issues.iter().filter(|i| !i.archived) {
            for (count, nav) in counts.iter_mut().zip(navs) {
                *count += usize::from(self.matches_nav(issue, nav));
            }
        }
        counts
    }

    #[must_use]
    pub fn active_nav(&self) -> &NavItem {
        self.nav_items
            .get(self.selected_nav)
            .unwrap_or(&NavItem::AllIssues)
    }

    pub(crate) fn next_triage_wake(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        if !matches!(self.active_nav(), NavItem::Triage) {
            return None;
        }
        let utc = chrono::Utc::now();
        self.issues
            .iter()
            .filter(|i| !i.archived && i.state_type == WorkflowStateType::Triage)
            .filter_map(|i| {
                chrono::DateTime::parse_from_rfc3339(i.snoozed_until_at.as_deref()?).ok()
            })
            .filter_map(|at| (at.with_timezone(&chrono::Utc) - utc).to_std().ok())
            .filter(|delay| !delay.is_zero())
            .min()
            .and_then(|delay| now.checked_add(delay))
    }

    fn matches_nav(&self, issue: &LinearIssue, nav: &NavItem) -> bool {
        match nav {
            NavItem::Inbox | NavItem::Catalog(_) | NavItem::Favorite { .. } => false,
            NavItem::MyIssues => self.matches_my_issues(issue, self.my_issues_tab),
            NavItem::Triage => {
                issue.state_type == WorkflowStateType::Triage
                    && issue
                        .snoozed_until_at
                        .as_deref()
                        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                        .is_none_or(|at| at <= self.frame_utc)
                    && self
                        .teams
                        .iter()
                        .any(|t| t.id == issue.team_id && t.triage_enabled)
            }
            NavItem::ActiveCycle => {
                let Some(cid) = issue.cycle_id.as_deref() else {
                    return false;
                };
                if !self
                    .teams
                    .iter()
                    .any(|t| t.id == issue.team_id && t.cycles_enabled)
                {
                    return false;
                }
                match self.viewed_cycle() {
                    Some(viewed) => viewed.id == cid,
                    None => self.cycles.iter().any(|c| c.is_active && c.id == cid),
                }
            }
            NavItem::AllIssues => true,
            NavItem::SavedView { id, .. } => self.saved_views.lists(id, &issue.id),
            NavItem::Team { id, .. } => issue.team_id == *id,
            NavItem::Project { id, .. } => issue.project_id.as_deref() == Some(id.as_str()),
        }
    }

    /// Returns filtered visible issues for the active Left Rail filter + live `/` search bar.
    #[must_use]
    pub fn visible_issues(&self) -> Vec<LinearIssue> {
        let mut visible: Vec<_> = self.visible_issue_refs().cloned().collect();
        // The board has its own columns, so grouping is for the list alone.
        self.view
            .arrange(&mut visible, self.view_mode == ViewMode::List);
        visible
    }

    pub(crate) fn visible_issue_refs(&self) -> impl Iterator<Item = &LinearIssue> {
        let nav = self.active_nav();
        let q = self.search_query.trim().to_lowercase();
        self.issues
            .iter()
            .filter(move |i| {
                (matches!(nav, NavItem::AllIssues) && self.revealed_issue.as_ref() == Some(&i.id))
                    || (!i.archived && self.matches_nav(i, nav) && self.view.matches(i))
            })
            .filter(move |i| {
                if q.is_empty() {
                    return true;
                }
                i.identifier.to_lowercase().contains(&q)
                    || i.title.to_lowercase().contains(&q)
                    || i.description
                        .as_deref()
                        .is_some_and(|d| d.to_lowercase().contains(&q))
                    || i.label_names.iter().any(|l| l.to_lowercase().contains(&q))
                    || i.assignee_name
                        .as_deref()
                        .is_some_and(|a| a.to_lowercase().contains(&q))
                    || i.state_name.to_lowercase().contains(&q)
            })
    }

    /// Groups [`Self::visible_issues`] into workflow state Kanban columns.
    #[must_use]
    pub fn board_columns(&self) -> Vec<BoardColumnData> {
        let visible = self.visible_issues();
        let show_triage = matches!(self.active_nav(), NavItem::Triage);
        let defs = if self.workflow_states.is_empty() {
            BOARD_COLUMNS.to_vec()
        } else {
            let teams: HashSet<_> = visible.iter().map(|issue| issue.team_id.as_str()).collect();
            let mut states: Vec<_> = self
                .workflow_states
                .iter()
                .filter(|state| teams.is_empty() || teams.contains(state.team_id.as_str()))
                .collect();
            states.sort_by(|a, b| {
                a.state_type
                    .sort_rank()
                    .cmp(&b.state_type.sort_rank())
                    .then_with(|| a.position.total_cmp(&b.position))
            });
            states
                .into_iter()
                .map(|state| (state.name.as_str(), state.state_type))
                .collect()
        };

        let mut cols = Vec::new();
        let mut indices = HashMap::new();
        for (title, state_type) in defs {
            if state_type == WorkflowStateType::Triage && !show_triage {
                continue;
            }
            if let Entry::Vacant(entry) = indices.entry(title.to_lowercase()) {
                entry.insert(cols.len());
                cols.push(BoardColumnData {
                    title: title.to_string(),
                    state_type,
                    issues: Vec::new(),
                });
            }
        }
        for issue in visible {
            if let Some(&idx) = indices.get(&issue.state_name.to_lowercase()) {
                cols[idx].issues.push(issue);
            }
        }
        cols.retain(|col| {
            !matches!(
                col.state_type,
                WorkflowStateType::Canceled | WorkflowStateType::Duplicate
            ) || !col.issues.is_empty()
        });
        cols
    }

    /// Returns the currently selected issue in either List or Kanban Board view, or the
    /// issue behind the selected notification while the Inbox is open.
    #[must_use]
    pub fn selected_issue(&self) -> Option<LinearIssue> {
        if self.inbox_active() {
            let notification = self.selected_notification()?;
            let issue_id = notification.issue_id.as_deref().or_else(|| {
                (notification.subject_kind() == "Issue")
                    .then_some(notification.subject_id.as_deref())
                    .flatten()
            })?;
            return self.issues.iter().find(|i| i.id == issue_id).cloned();
        }
        if self.active_catalog().is_some() {
            return None;
        }
        match self.view_mode {
            ViewMode::List => {
                let list = self.visible_issues();
                list.get(self.selected_issue_idx.min(list.len().saturating_sub(1)))
                    .cloned()
            }
            ViewMode::Board => {
                let cols = self.board_columns();
                board_pick(&cols, self.board_col, self.board_row).cloned()
            }
        }
    }

    /// Builds full [`IssueDetail`] for the selected issue from what is held in memory.
    #[must_use]
    pub fn selected_issue_detail(&self) -> Option<IssueDetail> {
        self.selected_issue().map(|issue| self.issue_detail(issue))
    }

    /// Builds full [`IssueDetail`] for `issue` from what is held in memory.
    pub(crate) fn issue_detail(&self, issue: LinearIssue) -> IssueDetail {
        let comments = self
            .comments_by_issue
            .get(&issue.id)
            .cloned()
            .unwrap_or_default();
        let mut sub_issues: Vec<_> = self.child_issues(&issue.id).cloned().collect();
        sub_issues.sort_by(crate::models::issue_order::compare_child_ranks);
        let extras = self
            .extras_by_issue
            .get(&issue.id)
            .cloned()
            .unwrap_or_default();
        IssueDetail {
            issue,
            comments,
            sub_issues,
            truncated_collections: extras.truncated_collections,
            relations: extras.relations,
            attachments: extras.attachments,
            reactions: extras.reactions,
        }
    }

    /// The non-archived sub-issues of issue `id`, unordered.
    pub(crate) fn child_issues<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a LinearIssue> {
        self.issues
            .iter()
            .filter(move |i| !i.archived && i.parent_id.as_deref() == Some(id))
    }

    /// Clamps list and board selection indices within bounds.
    pub fn clamp_selections(&mut self) {
        let list_len = self.visible_issues().len();
        if list_len == 0 {
            self.selected_issue_idx = 0;
            self.list_scroll = 0;
        } else if self.selected_issue_idx >= list_len {
            self.selected_issue_idx = list_len - 1;
        }

        let cols = self.board_columns();
        if self.board_col >= cols.len() {
            self.board_col = cols.len().saturating_sub(1);
        }
        if let Some(col) = cols.get(self.board_col) {
            if col.issues.is_empty() {
                self.board_row = 0;
            } else if self.board_row >= col.issues.len() {
                self.board_row = col.issues.len() - 1;
            }
        }
    }

    /// Selects a navigation item by variant matcher and resets issue selection cleanly.
    pub fn jump_to_nav(&mut self, matcher: impl Fn(&NavItem) -> bool) {
        if let Some(idx) = self.nav_items.iter().position(matcher) {
            self.select_nav_row(idx);
        }
    }

    pub(crate) fn select_nav_row(&mut self, idx: usize) {
        let changed_team = matches!(self.active_nav(), NavItem::Team { .. })
            || matches!(&self.nav_items[idx], NavItem::Team { .. });
        self.revealed_issue = None;
        let switched = self.selected_nav != idx;
        self.selected_nav = idx;
        self.nav_follow_selection = true;
        self.selected_issue_idx = 0;
        self.list_scroll = 0;
        self.list_follow_selection = true;
        self.board_col = 0;
        self.board_row = 0;
        self.detail_scroll = 0;
        if changed_team {
            self.rebuild_nav_items();
        }
        if switched {
            self.restore_view_pref();
        }
        self.clamp_selections();
    }

    /// Validates and submits the unauthenticated onboarding API key input.
    pub fn submit_onboarding_api_key(&mut self) {
        if self.onboarding_submitting {
            return;
        }
        let trimmed = self.onboarding_api_key.trim().to_string();
        if trimmed.is_empty() {
            self.onboarding_error =
                Some("Paste your Linear Personal API Key (lin_api_...) first.".to_string());
            return;
        }
        self.onboarding_submitting = true;
        self.onboarding_error = None;
        self.push_effect(UiEffect::SubmitApiKeyLogin(trimmed));
    }

    /// Starts the one-click browser (OAuth) sign-in from the onboarding screen.
    pub fn start_onboarding_browser_login(&mut self) {
        if self.onboarding_submitting {
            return;
        }
        self.onboarding_submitting = true;
        self.onboarding_browser_pending = true;
        self.onboarding_error = None;
        self.push_effect(UiEffect::StartBrowserLogin);
    }

    /// Stops waiting for browser approval so the user can retry or paste an API key instead.
    pub fn cancel_onboarding_browser_login(&mut self) {
        if let Some(task) = self.onboarding_browser_abort.take() {
            task.abort();
        }
        self.onboarding_submitting = false;
        self.onboarding_browser_pending = false;
    }
}

/// The card the board selects: `row` of column `col`, or else the first card on the board.
pub(crate) fn board_pick(cols: &[BoardColumnData], col: usize, row: usize) -> Option<&LinearIssue> {
    let column = cols.get(col)?;
    column
        .issues
        .get(row.min(column.issues.len().saturating_sub(1)))
        .or_else(|| cols.iter().flat_map(|c| &c.issues).next())
}
