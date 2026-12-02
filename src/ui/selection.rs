//! Multi-select: `Space` marks issues, and issue actions then apply to every marked issue.
//!
//! Marks belong to the view they were made in. Under another navigation item they are
//! ignored, so an action never reaches an issue that is not on screen.

use crate::{
    models::LinearIssue,
    service::UpdateIssueRequest,
    ui::state::{TuiState, ViewMode},
};

impl TuiState {
    #[must_use]
    pub fn is_marked(&self, issue_id: &str) -> bool {
        self.marked_nav == self.selected_nav && self.marked.contains(issue_id)
    }

    /// The marked issues visible in the current view, in view order.
    #[must_use]
    pub fn marked_issues(&self) -> Vec<LinearIssue> {
        if self.marked.is_empty() || self.marked_nav != self.selected_nav {
            return Vec::new();
        }
        let mut visible = self.visible_issues();
        visible.retain(|issue| self.marked.contains(&issue.id));
        visible
    }

    /// Marks or unmarks the issue under the cursor. `advance` then moves the cursor down,
    /// so repeated `Space` walks the list.
    pub fn toggle_mark(&mut self, advance: bool) {
        if !self.issue_list_active() {
            return;
        }
        let Some(issue) = self.selected_issue() else {
            return;
        };
        if self.marked_nav != self.selected_nav {
            self.marked.clear();
            self.marked_nav = self.selected_nav;
        }
        if !self.marked.remove(&issue.id) {
            self.marked.insert(issue.id);
        }
        if advance {
            self.list_follow_selection = true;
            match self.view_mode {
                ViewMode::List => self.selected_issue_idx += 1,
                ViewMode::Board => self.board_row += 1,
            }
            self.clamp_selections();
        }
    }

    /// Marks every issue in the view, or clears the marks when all of them are marked.
    pub fn mark_all_visible(&mut self) {
        if !self.issue_list_active() {
            return;
        }
        let visible = self.visible_issues();
        let all_marked = !visible.is_empty() && visible.iter().all(|i| self.is_marked(&i.id));
        self.marked.clear();
        self.marked_nav = self.selected_nav;
        if !all_marked {
            self.marked.extend(visible.into_iter().map(|i| i.id));
        }
    }

    /// Clears the marks. Returns whether any were showing.
    pub fn clear_marks(&mut self) -> bool {
        let showing = !self.marked_issues().is_empty();
        self.marked.clear();
        showing
    }

    /// The issue an action opens for: the first marked issue, or the one under the cursor.
    #[must_use]
    pub fn action_issue(&self) -> Option<LinearIssue> {
        let first_marked = self.marked_issues().into_iter().next();
        first_marked.or_else(|| self.selected_issue())
    }

    /// The issues an action on `issue_id` reaches: every marked issue when it is one of
    /// them, otherwise that issue alone.
    #[must_use]
    pub fn batch_targets(&self, issue_id: &str) -> Vec<LinearIssue> {
        let marked = self.marked_issues();
        if marked.iter().any(|i| i.id == issue_id) {
            return marked;
        }
        let single = self.issues.iter().filter(|i| i.id == issue_id);
        single.cloned().collect()
    }

    /// `ENG-1`, or `3 issues` when an action on `issue` reaches several.
    #[must_use]
    pub fn batch_label(&self, issue: &LinearIssue) -> String {
        match self.batch_targets(&issue.id).len() {
            0 | 1 => issue.identifier.clone(),
            n => format!("{n} issues"),
        }
    }

    /// Updates every target of `issue_id` optimistically and reports once. `patch_for`
    /// builds the patch for one issue, or returns `None` to leave that issue alone.
    pub fn update_issues(
        &mut self,
        issue_id: &str,
        summary: impl Into<String>,
        patch_for: impl Fn(&Self, &LinearIssue) -> Option<UpdateIssueRequest>,
    ) {
        let summary = summary.into();
        let targets = self.batch_targets(issue_id);
        let total = targets.len();
        let mut applied = 0;
        for issue in &targets {
            if let Some(patch) = patch_for(self, issue) {
                if self.apply_issue_patch(&issue.id, patch, &summary) {
                    applied += 1;
                }
            }
        }
        match (applied, total) {
            (_, 0) => {}
            (1, 1) => self.toast_info(summary),
            (n, t) if n == t => self.toast_info(format!("{summary} · {n} issues")),
            (n, t) => self.toast_warn(format!("{summary} · {n} of {t} issues")),
        }
    }
}
