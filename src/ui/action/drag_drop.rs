//! Day-1 Native Drag-and-Drop powered by `bitefoundry-tui-mouse v0.4.0`:
//! - Kanban card -> Workflow State column (0ms optimistic `stateId` update + GraphQL sync + rollback)
//! - Issue row (List or Board) -> Left Rail `Active Cycle`, `Project`, `Triage`, or `My Issues`
//!   (0ms optimistic `cycleId` / `projectId` / `stateId` / `assigneeId` update + rollback)
//! - Invalid same-target drop feedback, `Esc` / right-click / overlay-open cancellation.

use bitefoundry_tui_mouse::{DragDropOutcome, DragStep, DropFeedback, DropPosition};
use ratatui::layout::Position;

use crate::{
    models::{LinearIssue, WorkflowStateType},
    service::UpdateIssueRequest,
    ui::{
        filter_bar::SortKey,
        hitmap::HitTarget,
        state::{LinearDragPayload, LinearDropTarget, NavItem, TuiState},
    },
};

/// Arms a pending drag-and-drop when `Down(Left)` hits a draggable Kanban card or List row.
pub fn arm_item_drag(target: &HitTarget, col: u16, row: u16, state: &mut TuiState) -> bool {
    let anchor = Position::new(col, row);
    match target {
        HitTarget::BoardCard {
            col: card_col,
            row: card_row,
        } => {
            let cols = state.board_columns();
            let Some(issue) = cols.get(*card_col).and_then(|c| c.issues.get(*card_row)) else {
                return false;
            };
            begin_issue_drag(issue, Some(*card_col), anchor, state);
            true
        }
        HitTarget::ListRow(idx) => {
            let list = state.visible_issues();
            let Some(issue) = list.get(*idx) else {
                return false;
            };
            begin_issue_drag(issue, None, anchor, state);
            true
        }
        _ => false,
    }
}

fn begin_issue_drag(
    issue: &LinearIssue,
    source_board_col: Option<usize>,
    anchor: Position,
    state: &mut TuiState,
) {
    let label = format!("{} {}", issue.identifier, issue.title);
    state.item_drag.begin_pending(
        LinearDragPayload::Issue {
            issue_id: issue.id.clone(),
            identifier: issue.identifier.clone(),
            title: issue.title.clone(),
            team_id: issue.team_id.clone(),
            current_state_id: issue.state_id.clone(),
            current_state_type: issue.state_type,
            current_cycle_id: issue.cycle_id.clone(),
            current_project_id: issue.project_id.clone(),
            current_assignee_id: issue.assignee_id.clone(),
            source_board_col,
        },
        label,
        anchor,
    );
}

/// Processes `Drag(Left)` when an item drag is pending or active.
/// Returns `true` when consumed by `item_drag`.
pub fn handle_item_drag_move(col: u16, row: u16, state: &mut TuiState) -> bool {
    if !state.item_drag.is_engaged() {
        return false;
    }
    let step = state.item_drag.on_drag(Position::new(col, row));
    if matches!(step, DragStep::Activated | DragStep::Moved) {
        let feedback = resolve_drop_feedback(col, row, state);
        state.item_drag.set_feedback(feedback);
    }
    true
}

/// Processes `Up(Left)` when an item drag is pending or active.
/// Returns `true` when consumed by `item_drag`.
pub fn handle_item_drag_up(col: u16, row: u16, state: &mut TuiState) -> bool {
    if !state.item_drag.is_engaged() {
        return false;
    }
    let was_active = state.item_drag.is_active();
    if was_active {
        let feedback = resolve_drop_feedback(col, row, state);
        state.item_drag.set_feedback(feedback);
    }
    match state.item_drag.on_up(Position::new(col, row)) {
        DragDropOutcome::Dropped { payload, target } => {
            state.clicks = bitefoundry_tui_mouse::ClickTracker::new();
            execute_item_drop(payload, target, state);
        }
        DragDropOutcome::Cancelled => {
            state.clicks = bitefoundry_tui_mouse::ClickTracker::new();
        }
        DragDropOutcome::ClickedWithoutDrag(_) | DragDropOutcome::Ignored => {}
    }
    true
}

/// Computes visual drop feedback for `(col, row)` against Kanban columns & Left Rail targets.
pub fn resolve_drop_feedback(
    col: u16,
    row: u16,
    state: &TuiState,
) -> Option<DropFeedback<LinearDropTarget>> {
    let LinearDragPayload::Issue {
        team_id,
        current_state_type,
        current_cycle_id,
        current_project_id,
        current_assignee_id,
        issue_id,
        source_board_col,
        ..
    } = state.item_drag.active_payload()?;

    let hit = state.hitmap.hit(col, row)?;
    match hit {
        HitTarget::BoardCard { col, row: card } if state.view.sort == SortKey::Manual => {
            let rect = state.hitmap.find_rect(|target| *target == hit)?;
            let columns = state.board_columns();
            let anchor = columns.get(col)?.issues.get(card)?;
            let after = row.saturating_sub(rect.y) >= rect.height.div_ceil(2);
            ranked_feedback(anchor, issue_id, Some(col), rect, after)
        }
        HitTarget::ListRow(idx) if state.view.sort == SortKey::Manual => {
            let rect = state.hitmap.find_rect(|target| *target == hit)?;
            let list = state.visible_issues();
            let source = list.iter().position(|issue| issue.id == *issue_id)?;
            let anchor = list.get(idx)?;
            if state.view.group.of(anchor) != state.view.group.of(&list[source]) {
                return None;
            }
            ranked_feedback(anchor, issue_id, None, rect, idx > source)
        }
        HitTarget::BoardColumn(dst_col) | HitTarget::BoardCard { col: dst_col, .. } => {
            let col_rect = state
                .hitmap
                .find_rect(|t| *t == HitTarget::BoardColumn(dst_col))?;
            let cols = state.board_columns();
            let dst = cols.get(dst_col)?;
            let target = LinearDropTarget::BoardColumn {
                col_idx: dst_col,
                state_name: dst.title.clone(),
                state_type: dst.state_type,
            };
            if *source_board_col == Some(dst_col) {
                Some(DropFeedback::invalid(
                    DropPosition::Into(target),
                    col_rect,
                    "Same column",
                ))
            } else {
                Some(DropFeedback::valid(
                    DropPosition::Into(target),
                    col_rect,
                    dst.title.clone(),
                ))
            }
        }
        HitTarget::NavRow(nav_idx) => {
            let row_rect = state
                .hitmap
                .find_rect(|t| *t == HitTarget::NavRow(nav_idx))?;
            let nav = state.nav_items.get(nav_idx)?;
            match nav {
                NavItem::ActiveCycle => {
                    let cyc = state.drop_cycle_for_team(team_id)?;
                    let target = LinearDropTarget::NavActiveCycle;
                    if current_cycle_id.as_deref() == Some(cyc.id.as_str()) {
                        Some(DropFeedback::invalid(
                            DropPosition::Into(target),
                            row_rect,
                            "Already in this cycle",
                        ))
                    } else {
                        Some(DropFeedback::valid(
                            DropPosition::Into(target),
                            row_rect,
                            cyc.display_label(),
                        ))
                    }
                }
                NavItem::Project { id, name } => {
                    let target = LinearDropTarget::NavProject {
                        project_id: id.clone(),
                        project_name: name.clone(),
                    };
                    if current_project_id.as_deref() == Some(id.as_str()) {
                        Some(DropFeedback::invalid(
                            DropPosition::Into(target),
                            row_rect,
                            "Already in project",
                        ))
                    } else {
                        Some(DropFeedback::valid(
                            DropPosition::Into(target),
                            row_rect,
                            name.clone(),
                        ))
                    }
                }
                NavItem::Triage => {
                    let target = LinearDropTarget::NavTriage;
                    if *current_state_type == WorkflowStateType::Triage {
                        Some(DropFeedback::invalid(
                            DropPosition::Into(target),
                            row_rect,
                            "Already in Triage",
                        ))
                    } else {
                        Some(DropFeedback::valid(
                            DropPosition::Into(target),
                            row_rect,
                            "Move to Triage",
                        ))
                    }
                }
                NavItem::MyIssues => {
                    let viewer_id = state.viewer.as_ref().map(|v| v.viewer.id.as_str())?;
                    let target = LinearDropTarget::NavMyIssues;
                    if current_assignee_id.as_deref() == Some(viewer_id) {
                        Some(DropFeedback::invalid(
                            DropPosition::Into(target),
                            row_rect,
                            "Already assigned to you",
                        ))
                    } else {
                        Some(DropFeedback::valid(
                            DropPosition::Into(target),
                            row_rect,
                            "Assign to me",
                        ))
                    }
                }
                NavItem::Inbox
                | NavItem::AllIssues
                | NavItem::SavedView { .. }
                | NavItem::Favorite { .. }
                | NavItem::Catalog(_)
                | NavItem::Team { .. } => None,
            }
        }
        _ => None,
    }
}

fn ranked_feedback(
    anchor: &LinearIssue,
    source: &str,
    board_col: Option<usize>,
    rect: ratatui::layout::Rect,
    after: bool,
) -> Option<DropFeedback<LinearDropTarget>> {
    if anchor.id == source {
        return None;
    }
    let target = LinearDropTarget::IssuePosition {
        anchor_id: anchor.id.clone(),
        board_col,
    };
    let (position, side) = if after {
        (DropPosition::After(target), "After")
    } else {
        (DropPosition::Before(target), "Before")
    };
    Some(DropFeedback::valid(
        position,
        rect,
        format!("{side} {}", anchor.identifier),
    ))
}

fn execute_item_drop(
    payload: LinearDragPayload,
    target: DropPosition<LinearDropTarget>,
    state: &mut TuiState,
) {
    let LinearDragPayload::Issue {
        issue_id,
        identifier,
        team_id,
        source_board_col,
        ..
    } = payload;

    let after = target.is_after();
    match target {
        DropPosition::Before(target) | DropPosition::After(target) => {
            let LinearDropTarget::IssuePosition {
                anchor_id,
                board_col,
            } = target
            else {
                return;
            };
            let lane = super::reorder::reorder_lane(state, board_col);
            let issue = state.issues.iter().find(|i| i.id == issue_id).cloned();
            if let Some((issue, anchor)) = issue.zip(lane.iter().position(|i| i.id == anchor_id)) {
                super::reorder::reorder(
                    state,
                    &lane,
                    &issue,
                    anchor,
                    after,
                    source_board_col != board_col,
                );
            }
        }
        DropPosition::Into(LinearDropTarget::BoardColumn {
            col_idx,
            state_name,
            state_type,
        }) => {
            if let Some(st) = state.resolve_team_state(&team_id, &state_name, state_type) {
                state.board_col = col_idx;
                state.optimistic_update_issue(
                    &issue_id,
                    UpdateIssueRequest {
                        state: Some(st.id),
                        ..Default::default()
                    },
                    format!("Moved {identifier} -> {}", st.name),
                );
            }
        }
        DropPosition::Into(LinearDropTarget::NavActiveCycle) => {
            if let Some(cyc) = state.drop_cycle_for_team(&team_id) {
                let label = cyc.display_label();
                state.optimistic_update_issue(
                    &issue_id,
                    UpdateIssueRequest {
                        cycle: Some(cyc.id),
                        ..Default::default()
                    },
                    format!("Moved {identifier} -> {label}"),
                );
            }
        }
        DropPosition::Into(LinearDropTarget::NavProject {
            project_id,
            project_name,
        }) => {
            state.optimistic_update_issue(
                &issue_id,
                UpdateIssueRequest {
                    project: Some(project_id),
                    ..Default::default()
                },
                format!("Moved {identifier} -> {project_name}"),
            );
        }
        DropPosition::Into(LinearDropTarget::NavTriage) => {
            if let Some(st) =
                state.resolve_team_state(&team_id, "Triage", WorkflowStateType::Triage)
            {
                state.optimistic_update_issue(
                    &issue_id,
                    UpdateIssueRequest {
                        state: Some(st.id),
                        ..Default::default()
                    },
                    format!("Moved {identifier} -> Triage"),
                );
            }
        }
        DropPosition::Into(LinearDropTarget::NavMyIssues) => {
            if let Some(viewer_id) = state.viewer.as_ref().map(|v| v.viewer.id.clone()) {
                state.optimistic_update_issue(
                    &issue_id,
                    UpdateIssueRequest {
                        assignee: Some(viewer_id),
                        ..Default::default()
                    },
                    format!("Assigned {identifier} to you"),
                );
            }
        }
        _ => {}
    }
}
