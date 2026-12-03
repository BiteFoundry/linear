use crate::storage::Storage;

use super::{
    filter_bar::{GroupKey, SortKey},
    state::{FocusPane, NavItem, TuiState, ViewMode},
};

impl TuiState {
    fn view_pref_context(&self) -> Option<(&Storage, &str, &str, String)> {
        let viewer = self.viewer.as_ref()?;
        let storage = self.view_pref_storage.as_ref()?;
        let key = match self.active_nav() {
            NavItem::AllIssues => "all".into(),
            NavItem::Triage => "triage".into(),
            NavItem::MyIssues => match self.my_issues_tab {
                0 => "my_issues:assigned",
                1 => "my_issues:created",
                _ => "my_issues:subscribed",
            }
            .into(),
            NavItem::ActiveCycle => {
                format!("cycle:{}", self.cycle_view.as_deref().unwrap_or("active"))
            }
            NavItem::Team { id, .. } => format!("team:{id}"),
            NavItem::Project { id, .. } => format!("project:{id}"),
            NavItem::SavedView { id, .. } => format!("saved:{id}"),
            _ => return None,
        };
        Some((storage, &viewer.organization.id, &viewer.viewer.id, key))
    }

    pub(super) fn restore_view_pref(&mut self) {
        let Some((storage, workspace, viewer, key)) = self.view_pref_context() else {
            return;
        };
        let pref = storage.load_view_pref([workspace, viewer, &key]);
        self.view.sort = SortKey::default();
        self.view.group = GroupKey::default();
        self.view_mode = ViewMode::default();
        match pref {
            Ok(Some([sort, group, layout])) => {
                self.view.sort = SortKey::ALL
                    .into_iter()
                    .find(|s| s.title() == sort)
                    .unwrap_or_default();
                self.view.group = GroupKey::ALL
                    .into_iter()
                    .find(|g| g.title() == group)
                    .unwrap_or_default();
                if layout == "board" {
                    self.view_mode = ViewMode::Board;
                }
            }
            Ok(None) => {}
            Err(error) => self.toast_error(format!("Could not load view preferences: {error}")),
        }
    }

    pub(super) fn save_view_pref(&mut self) {
        if let Some((storage, workspace, viewer, key)) = self.view_pref_context() {
            let layout = if self.view_mode == ViewMode::Board {
                "board"
            } else {
                "list"
            };
            let display = [self.view.sort.title(), self.view.group.title(), layout];
            if let Err(error) = storage.save_view_pref([workspace, viewer, &key], display) {
                self.toast_error(format!("Could not save view preferences: {error}"));
            }
        }
    }

    pub(super) fn delete_view_pref(&mut self) {
        if let Some((storage, workspace, viewer, key)) = self.view_pref_context() {
            if let Err(error) = storage.delete_view_pref([workspace, viewer, &key]) {
                self.toast_error(format!("Could not reset view preferences: {error}"));
            }
        }
    }

    pub(super) fn set_view_layout(&mut self, layout: ViewMode) {
        self.view_mode = layout;
        self.focus = FocusPane::Main;
        self.clamp_selections();
        self.save_view_pref();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::state::PickerKind;

    #[test]
    fn triage_search_and_favorites_open_the_target_with_a_saved_board_layout() {
        let mut state = TuiState::new_demo("linear-dark", true, true);
        state.view_pref_storage = Some(Storage::open_in_memory().unwrap());
        state.set_view_layout(ViewMode::Board);
        for favorite in [false, true] {
            state.jump_to_nav(|nav| matches!(nav, NavItem::Triage));
            let target = state.selected_issue().unwrap();
            let id = target.id.clone();
            if favorite {
                state.apply_view_change(crate::ui::state_favorites::ViewChange::OpenIssue(
                    Box::new(target),
                ));
            } else {
                state.open_found_issue(target);
            }
            assert_eq!(state.view_mode, ViewMode::List);
            assert_eq!(state.selected_issue().unwrap().id, id);
            assert_eq!(state.focus, FocusPane::Detail);
        }
    }

    #[test]
    fn restores_each_view_on_switch_and_restart_and_deletes_on_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linear.db");
        let mut state = TuiState::new_demo("linear-dark", true, true);
        state.view_pref_storage = Some(Storage::open(&path).unwrap());

        assert_eq!(state.view.sort, SortKey::Updated);
        state.apply_view_picker(PickerKind::Sort, "2");
        state.apply_view_picker(PickerKind::Group, "1");
        state.set_view_layout(ViewMode::Board);
        let all_options = (SortKey::Manual, GroupKey::Status, ViewMode::Board);
        let defaults = (SortKey::Updated, GroupKey::None, ViewMode::List);
        let options = |s: &TuiState| (s.view.sort, s.view.group, s.view_mode);
        assert_eq!(options(&state), all_options);

        state.jump_to_nav(|n| matches!(n, NavItem::MyIssues));
        assert_eq!(options(&state), defaults);
        state.set_view_layout(ViewMode::Board);
        state.select_my_issues_tab(1);
        assert_eq!(options(&state), defaults);
        state.select_my_issues_tab(0);
        assert_eq!(state.view_mode, ViewMode::Board);
        state.jump_to_nav(|n| matches!(n, NavItem::AllIssues));
        assert_eq!(options(&state), all_options);
        drop(state);

        let mut state = TuiState::new_demo("linear-dark", true, true);
        state.view_pref_storage = Some(Storage::open(&path).unwrap());
        state.restore_view_pref();
        assert_eq!(options(&state), all_options);
        let saved_viewer = state.viewer.clone();
        state.viewer.as_mut().unwrap().viewer.id = "someone-else".into();
        state.restore_view_pref();
        assert_eq!(options(&state), defaults);
        state.viewer = saved_viewer;
        state.restore_view_pref();
        assert_eq!(options(&state), all_options);

        state.apply_view_picker(PickerKind::Sort, "0");
        state.apply_view_picker(PickerKind::Group, "0");
        state.reset_view_options();
        assert_eq!(options(&state), defaults);
        let (storage, workspace, viewer, key) = state.view_pref_context().unwrap();
        assert!(storage
            .load_view_pref([workspace, viewer, &key])
            .unwrap()
            .is_none());
    }
}
