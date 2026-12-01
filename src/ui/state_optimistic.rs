//! Optimistic issue updates on [`TuiState`]: apply at once, queue the write, roll back on
//! failure.

use crate::{
    models::{LinearIssue, WorkflowState, WorkflowStateType},
    service::UpdateIssueRequest,
    ui::state::{TuiState, UiEffect},
};

impl TuiState {
    /// Resolves a team-scoped [`WorkflowState`] matching `state_name` or `state_type`.
    #[must_use]
    pub fn resolve_team_state(
        &self,
        team_id: &str,
        state_name: &str,
        state_type: WorkflowStateType,
    ) -> Option<WorkflowState> {
        self.workflow_states
            .iter()
            .find(|s| s.team_id == team_id && s.name.eq_ignore_ascii_case(state_name))
            .or_else(|| {
                self.workflow_states
                    .iter()
                    .find(|s| s.team_id == team_id && s.state_type == state_type)
            })
            .cloned()
    }

    /// Resolves the active [`crate::models::LinearCycle`] for a team (or workspace fallback).
    #[must_use]
    pub fn active_cycle_for_team(&self, team_id: &str) -> Option<crate::models::LinearCycle> {
        self.cycles
            .iter()
            .find(|c| c.is_active && c.team_id == team_id)
            .or_else(|| self.cycles.iter().find(|c| c.is_active))
            .cloned()
    }

    /// Applies a 0ms optimistic update to an issue in memory and queues the persistence effect.
    pub fn optimistic_update_issue(
        &mut self,
        issue_id: &str,
        patch: UpdateIssueRequest,
        summary: impl Into<String>,
    ) -> bool {
        let summary = summary.into();
        let applied = self.apply_issue_patch(issue_id, patch, &summary);
        if applied {
            self.toast_info(summary);
        }
        applied
    }

    /// The optimistic update itself, without a toast, so a batch can report once.
    pub(super) fn apply_issue_patch(
        &mut self,
        issue_id: &str,
        patch: UpdateIssueRequest,
        summary: &str,
    ) -> bool {
        let Some(pos) = self.issues.iter().position(|i| i.id == issue_id) else {
            return false;
        };
        let prev = self.issues[pos].clone();
        let mut next = prev.clone();
        if let Some(ref st_spec) = patch.state {
            if let Some(st) = self
                .workflow_states
                .iter()
                .find(|s| {
                    s.id == *st_spec
                        || (s.team_id == next.team_id && s.name.eq_ignore_ascii_case(st_spec))
                })
                .or_else(|| {
                    self.workflow_states.iter().find(|s| {
                        s.team_id == next.team_id
                            && s.state_type.as_str().eq_ignore_ascii_case(st_spec)
                    })
                })
            {
                next.state_id = st.id.clone();
                next.state_name = st.name.clone();
                next.state_type = st.state_type;
            }
        }
        if let Some(p) = patch.priority {
            next.priority = p;
        }
        if let Some(ref title) = patch.title {
            next.title = title.clone();
        }
        if let Some(ref desc) = patch.description {
            next.description = Some(desc.clone());
        }
        if let Some(ref assignee_spec) = patch.assignee {
            if let Some(u) = self.users.iter().find(|u| u.id == *assignee_spec) {
                next.assignee_id = Some(u.id.clone());
                next.assignee_name = Some(u.display_name.clone());
            }
        }
        if let Some(ref cycle_spec) = patch.cycle {
            if let Some(c) = self.cycles.iter().find(|c| c.id == *cycle_spec) {
                next.cycle_id = Some(c.id.clone());
                next.cycle_name = Some(c.display_label());
            }
        }
        if let Some(ref proj_spec) = patch.project {
            if let Some(p) = self.projects.iter().find(|p| p.id == *proj_spec) {
                next.project_id = Some(p.id.clone());
                next.project_name = Some(p.name.clone());
            }
        }
        if let Some(ref lbl_ids) = patch.labels {
            next.label_ids = lbl_ids.clone();
            next.label_names = lbl_ids
                .iter()
                .filter_map(|id| {
                    self.labels
                        .iter()
                        .find(|l| l.id == *id)
                        .map(|l| l.name.clone())
                })
                .collect();
        }
        if patch.clear_estimate || patch.estimate.is_some() {
            next.estimate = patch.estimate.filter(|_| !patch.clear_estimate);
        }
        if let Some(ref due) = patch.due_date {
            // An empty date clears it, as in the service.
            next.due_date = Some(due.clone()).filter(|d| !d.is_empty());
        }
        next.sort_order = patch.sort_order.unwrap_or(next.sort_order);
        next.sub_issue_sort_order = patch.sub_issue_sort_order.or(next.sub_issue_sort_order);
        let selected_id = patch.sort_order.and_then(|_| self.manual_selection());
        let identifier = next.identifier.clone();
        self.issues[pos] = next;
        self.detail_cache.clear();
        self.clamp_selections();
        if let Some(id) = selected_id {
            self.select_visible_issue(&id);
        }
        self.push_effect(UiEffect::UpdateIssue {
            issue_id: issue_id.to_string(),
            identifier,
            prev_snapshot: Box::new(prev),
            patch,
            summary: summary.to_string(),
        });
        true
    }

    /// Reverts an optimistic update or archive when the remote GraphQL call fails.
    pub fn rollback_issue(&mut self, prev: LinearIssue, reason: &str) {
        let selected = self.manual_selection();
        let identifier = prev.identifier.clone();
        if let Some(slot) = self.issues.iter_mut().find(|i| i.id == prev.id) {
            *slot = prev;
        } else {
            self.issues.push(prev);
        }
        self.detail_cache.clear();
        self.clamp_selections();
        if let Some(id) = selected {
            self.select_visible_issue(&id);
        }
        self.toast_error(format!("Rolled back {identifier}: {reason}"));
    }

    /// Applies an authoritative issue record returned by GraphQL / SQLite.
    pub fn upsert_issue_in_memory(&mut self, updated: LinearIssue) {
        let selected = self.manual_selection();
        if let Some(slot) = self.issues.iter_mut().find(|i| i.id == updated.id) {
            *slot = updated;
        } else {
            self.issues.insert(0, updated);
        }
        self.detail_cache.clear();
        self.clamp_selections();
        if let Some(id) = selected {
            self.select_visible_issue(&id);
        }
    }

    fn manual_selection(&self) -> Option<String> {
        (self.view.sort == super::filter_bar::SortKey::Manual)
            .then(|| self.selected_issue().map(|i| i.id))
            .flatten()
    }
}
