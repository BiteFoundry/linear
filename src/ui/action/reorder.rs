use crate::{
    models::{issue_order::rank_near, LinearIssue},
    service::UpdateIssueRequest,
    ui::{filter_bar::SortKey, FocusPane, TuiState, ViewMode},
};

pub(super) fn reorder_selected(state: &mut TuiState, direction: isize) -> bool {
    if state.focus != FocusPane::Main
        || !state.issue_list_active()
        || state.view.sort != SortKey::Manual
    {
        return false;
    }
    let column = (state.view_mode == ViewMode::Board).then_some(state.board_col);
    let lane = reorder_lane(state, column);
    let index = column.map_or(state.selected_issue_idx, |_| state.board_row);
    let adjacent = index
        .checked_add_signed(direction)
        .filter(|&i| i < lane.len());
    if let Some((issue, anchor)) = lane.get(index).zip(adjacent) {
        reorder(state, &lane, issue, anchor, direction > 0, false);
    }
    true
}

pub(super) fn reorder_lane(state: &TuiState, column: Option<usize>) -> Vec<LinearIssue> {
    match column {
        Some(column) => state
            .board_columns()
            .into_iter()
            .nth(column)
            .map(|column| column.issues)
            .unwrap_or_default(),
        None => state.visible_issues(),
    }
}

pub(super) fn reorder(
    state: &mut TuiState,
    lane: &[LinearIssue],
    issue: &LinearIssue,
    anchor_index: usize,
    after: bool,
    cross_column: bool,
) {
    let anchor = &lane[anchor_index];
    let group = state.view.group.of(anchor);
    if state.view_mode == ViewMode::List && state.view.group.of(issue) != group {
        return;
    }
    let position = anchor_index + usize::from(after);
    if lane
        .iter()
        .position(|i| i.id == issue.id)
        .is_some_and(|source| source == position || source + 1 == position)
    {
        return;
    }

    let state_id = if cross_column {
        let Some(target) =
            state.resolve_team_state(&issue.team_id, &anchor.state_name, anchor.state_type)
        else {
            return;
        };
        Some(target.id)
    } else {
        None
    };
    // List groups are contiguous, so a neighbor outside the group is a lane edge.
    let step = if after { 1 } else { -1 };
    let neighbor = anchor_index
        .checked_add_signed(step)
        .and_then(|i| lane.get(i))
        .filter(|i| state.view_mode == ViewMode::Board || state.view.group.of(i) == group);
    let rank = rank_near(anchor.sort_order, neighbor.map(|i| i.sort_order), after);
    let patch = UpdateIssueRequest {
        state: state_id,
        sort_order: Some(rank),
        ..Default::default()
    };
    state.optimistic_update_issue(&issue.id, patch, format!("Reordered {}", issue.identifier));
}
