//! View options for issue lists: filters (`f`), sort order (`o`) and grouping (`Shift+O`),
//! plus the bar that names the ones that are on.

use bitefoundry_tui_chrome::{truncate_width_ascii, ListModalItem, ListModalState};
use ratatui::{buffer::Buffer, layout::Rect};

use crate::{
    models::{priority_label, LinearIssue, WorkflowStateType},
    ui::{
        hitmap::HitTarget,
        state::{OverlayState, PickerKind, TuiState, ViewMode},
    },
};

/// Stands for "no assignee" among the assignee filter values.
const UNASSIGNED: &str = "unassigned";

/// Status filters work on the state category, which every team shares.
const STATUS_TYPES: [(WorkflowStateType, &str); 6] = [
    (WorkflowStateType::Triage, "Triage"),
    (WorkflowStateType::Backlog, "Backlog"),
    (WorkflowStateType::Unstarted, "Todo"),
    (WorkflowStateType::Started, "In Progress"),
    (WorkflowStateType::Completed, "Done"),
    (WorkflowStateType::Canceled, "Canceled"),
];

/// A property issues can be filtered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterDim {
    Status,
    Priority,
    Assignee,
    Label,
}

impl FilterDim {
    pub const ALL: [Self; 4] = [Self::Status, Self::Priority, Self::Assignee, Self::Label];

    const fn title(self) -> &'static str {
        match self {
            Self::Status => "Status",
            Self::Priority => "Priority",
            Self::Assignee => "Assignee",
            Self::Label => "Label",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    Manual,
    Priority,
    #[default]
    Updated,
    Created,
    DueDate,
}

impl SortKey {
    pub const ALL: [Self; 5] = [
        Self::Updated,
        Self::Priority,
        Self::Manual,
        Self::Created,
        Self::DueDate,
    ];

    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Priority => "Priority",
            Self::Updated => "Last updated",
            Self::Created => "Newest",
            Self::DueDate => "Due date",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupKey {
    #[default]
    None,
    Status,
    Priority,
    Assignee,
    Project,
    Cycle,
}

impl GroupKey {
    pub const ALL: [Self; 6] = [
        Self::None,
        Self::Status,
        Self::Priority,
        Self::Assignee,
        Self::Project,
        Self::Cycle,
    ];

    pub(super) const fn title(self) -> &'static str {
        match self {
            Self::None => "No grouping",
            Self::Status => "Status",
            Self::Priority => "Priority",
            Self::Assignee => "Assignee",
            Self::Project => "Project",
            Self::Cycle => "Cycle",
        }
    }

    /// `(rank, heading)` of the group an issue falls in. Groups are listed in this order.
    #[must_use]
    pub fn of(self, issue: &LinearIssue) -> (i32, String) {
        let named = |name: &Option<String>, none: &str| match name {
            Some(name) => (0, name.clone()),
            None => (1, none.to_string()),
        };
        match self {
            Self::None => (0, String::new()),
            Self::Status => (
                i32::from(issue.state_type.sort_rank()),
                issue.state_name.clone(),
            ),
            Self::Priority => (
                priority_rank(issue.priority),
                priority_label(issue.priority).to_string(),
            ),
            Self::Assignee => named(&issue.assignee_name, "Unassigned"),
            Self::Project => named(&issue.project_name, "No project"),
            Self::Cycle => named(&issue.cycle_name, "No cycle"),
        }
    }
}

/// Urgent first; "No priority" (0) last.
const fn priority_rank(priority: i32) -> i32 {
    if priority == 0 {
        i32::MAX
    } else {
        priority
    }
}

/// How the issue list is narrowed and arranged. It applies to every issue view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewOptions {
    /// Chosen values per [`FilterDim`], in [`FilterDim::ALL`] order. An issue passes a
    /// property with no chosen values, or when it has any one of them.
    filters: [Vec<String>; 4],
    pub sort: SortKey,
    pub group: GroupKey,
}

impl ViewOptions {
    #[must_use]
    pub fn values(&self, dim: FilterDim) -> &[String] {
        &self.filters[dim as usize]
    }

    /// Adds or removes a filter value. Returns whether it is on afterwards.
    pub fn toggle(&mut self, dim: FilterDim, value: &str) -> bool {
        let values = &mut self.filters[dim as usize];
        if let Some(pos) = values.iter().position(|v| v == value) {
            values.remove(pos);
            return false;
        }
        values.push(value.to_string());
        true
    }

    pub(super) fn set_assignee(&mut self, id: &str) {
        self.filters[FilterDim::Assignee as usize] = vec![id.into()];
    }

    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    #[must_use]
    pub fn filter_data(&self) -> serde_json::Value {
        use serde_json::{json, Value};

        let state = match self.values(FilterDim::Status) {
            [] => Value::Null,
            status => json!({"type": {"in": status}}),
        };
        let priorities = self
            .values(FilterDim::Priority)
            .iter()
            .filter_map(|value| value.parse().ok())
            .collect::<Vec<_>>();
        let mut ids = self.values(FilterDim::Assignee).to_vec();
        let total = ids.len();
        ids.retain(|id| id != UNASSIGNED);
        crate::service::views::issue_view_filter(
            state,
            &priorities,
            &ids,
            ids.len() != total,
            self.values(FilterDim::Label),
        )
    }

    #[must_use]
    pub fn is_filtering(&self) -> bool {
        self.filters.iter().any(|values| !values.is_empty())
    }

    #[must_use]
    pub fn matches(&self, issue: &LinearIssue) -> bool {
        FilterDim::ALL.iter().all(|&dim| {
            let wanted = self.values(dim);
            wanted.is_empty() || wanted.iter().any(|value| issue_has(issue, dim, value))
        })
    }

    /// Sorts `issues`, then, when `grouped`, gathers each group into one run without
    /// disturbing the order inside it.
    pub fn arrange(&self, issues: &mut [LinearIssue], grouped: bool) {
        match self.sort {
            SortKey::Manual => issues.sort_by(|a, b| a.sort_order.total_cmp(&b.sort_order)),
            SortKey::Priority => issues.sort_by_key(|i| priority_rank(i.priority)),
            SortKey::Updated => issues.sort_by(|a, b| b.updated_at.cmp(&a.updated_at)),
            SortKey::Created => issues.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
            SortKey::DueDate => {
                issues.sort_by_cached_key(|i| (i.due_date.is_none(), i.due_date.clone()));
            }
        }
        if grouped && self.group != GroupKey::None {
            issues.sort_by_cached_key(|i| self.group.of(i));
        }
    }
}

fn issue_has(issue: &LinearIssue, dim: FilterDim, value: &str) -> bool {
    match dim {
        FilterDim::Status => issue.state_type.as_str() == value,
        FilterDim::Priority => issue.priority.to_string() == value,
        FilterDim::Assignee => issue.assignee_id.as_deref().unwrap_or(UNASSIGNED) == value,
        FilterDim::Label => issue.label_ids.iter().any(|id| id == value),
    }
}

impl TuiState {
    fn reset_list_position(&mut self) {
        self.selected_issue_idx = 0;
        self.list_scroll = 0;
        self.board_row = 0;
        self.clamp_selections();
    }

    /// Adds or removes a filter value. Returns whether it is on afterwards.
    pub fn toggle_filter(&mut self, dim: FilterDim, value: &str) -> bool {
        let on = self.view.toggle(dim, value);
        self.reset_list_position();
        on
    }

    /// `Shift+F`: resets the filters and this view's display preferences.
    pub fn reset_view_options(&mut self) {
        self.view = ViewOptions::default();
        self.view_mode = ViewMode::default();
        self.reset_list_position();
        self.toast_info("View options reset");
        self.delete_view_pref();
    }

    /// The values `dim` can be filtered by, as `(value, name)`.
    fn filter_options(&self, dim: FilterDim) -> Vec<(String, String)> {
        let pair = |value: &str, name: &str| (value.to_string(), name.to_string());
        match dim {
            FilterDim::Status => {
                let types = STATUS_TYPES.iter();
                types.map(|(ty, name)| pair(ty.as_str(), name)).collect()
            }
            FilterDim::Priority => {
                let priorities = [1, 2, 3, 4, 0].into_iter();
                priorities
                    .map(|p| pair(&p.to_string(), priority_label(p)))
                    .collect()
            }
            FilterDim::Assignee => {
                let users = self.users.iter().map(|u| pair(&u.id, &u.display_name));
                std::iter::once(pair(UNASSIGNED, "Unassigned"))
                    .chain(users)
                    .collect()
            }
            FilterDim::Label => {
                let labels = self.labels.iter();
                labels.map(|l| pair(&l.id, &l.name)).collect()
            }
        }
    }

    /// Names of the values chosen for `dim`, or `None` when it does not filter.
    fn filter_summary(&self, dim: FilterDim) -> Option<String> {
        let chosen = self.view.values(dim);
        if chosen.is_empty() {
            return None;
        }
        let options = self.filter_options(dim).into_iter();
        let names: Vec<String> = options
            .filter(|(value, _)| chosen.contains(value))
            .map(|(_, name)| name)
            .collect();
        Some(names.join(", "))
    }

    /// One line naming the active filters, sort order and grouping; `None` when all are off.
    #[must_use]
    pub fn view_summary(&self) -> Option<String> {
        if self.view.is_default() {
            return None;
        }
        let mut parts: Vec<String> = FilterDim::ALL
            .iter()
            .filter_map(|&dim| Some(format!("{}: {}", dim.title(), self.filter_summary(dim)?)))
            .collect();
        if self.view.sort != SortKey::default() {
            parts.push(format!("Sort: {}", self.view.sort.title()));
        }
        if self.view.group != GroupKey::None {
            parts.push(format!("Group: {}", self.view.group.title()));
        }
        Some(parts.join(if self.icons.is_ascii() { " | " } else { " · " }))
    }

    fn open_view_picker(
        &mut self,
        kind: PickerKind,
        title: &str,
        items: Vec<ListModalItem>,
        preselect: usize,
    ) {
        if !self.issue_list_active() {
            return;
        }
        // Each option id is the row's index into the list the picker was built from.
        let option_ids = (0..items.len()).map(|idx| idx.to_string()).collect();
        let mut list_state = ListModalState::new(title, items).with_numbered(true);
        list_state.select(preselect);
        self.open_overlay(OverlayState::ListPicker {
            kind,
            issue_id: String::new(),
            state: list_state,
            option_ids,
        });
    }

    /// `f`: the properties to filter by, each with what it is narrowed to.
    pub fn open_filter_picker(&mut self) {
        let mut items: Vec<ListModalItem> = FilterDim::ALL
            .iter()
            .map(|&dim| {
                let chosen = self.filter_summary(dim);
                ListModalItem::new(dim.title(), chosen.unwrap_or_else(|| "any".to_string()))
            })
            .collect();
        items.push(ListModalItem::new("Reset", "filters, sort, grouping"));
        items.push(ListModalItem::new("Filter with natural language...", ""));
        self.open_view_picker(PickerKind::Filter, "Filter issues", items, 0);
    }

    fn open_filter_values(&mut self, dim: FilterDim) {
        let chosen = self.view.values(dim);
        let items = self
            .filter_options(dim)
            .into_iter()
            .map(|(value, name)| ListModalItem::new(name, "").with_checked(chosen.contains(&value)))
            .collect();
        let title = format!("Filter · {}", dim.title());
        self.open_view_picker(PickerKind::FilterValue(dim), &title, items, 0);
    }

    /// `o`: the sort orders.
    pub fn open_sort_picker(&mut self) {
        let items = SortKey::ALL
            .iter()
            .map(|key| ListModalItem::new(key.title(), ""));
        let current = SortKey::ALL.iter().position(|key| *key == self.view.sort);
        self.open_view_picker(
            PickerKind::Sort,
            "Sort issues",
            items.collect(),
            current.unwrap_or(0),
        );
    }

    /// `Shift+O`: the properties the list can be grouped by.
    pub fn open_group_picker(&mut self) {
        let items = GroupKey::ALL
            .iter()
            .map(|key| ListModalItem::new(key.title(), ""));
        let current = GroupKey::ALL.iter().position(|key| *key == self.view.group);
        self.open_view_picker(
            PickerKind::Group,
            "Group issue list",
            items.collect(),
            current.unwrap_or(0),
        );
    }

    /// Activates row `option` of a view-options picker. Returns whether the picker stays
    /// open, which the checklist of filter values does.
    pub fn apply_view_picker(&mut self, kind: PickerKind, option: &str) -> bool {
        let Ok(idx) = option.parse::<usize>() else {
            return false;
        };
        match kind {
            PickerKind::Filter => match FilterDim::ALL.get(idx) {
                Some(&dim) => self.open_filter_values(dim),
                None if idx == FilterDim::ALL.len() => self.reset_view_options(),
                None => self.open_filter_prompt(),
            },
            PickerKind::FilterValue(dim) => {
                if let Some((value, _)) = self.filter_options(dim).get(idx) {
                    self.toggle_filter(dim, value);
                }
                return true;
            }
            PickerKind::Sort => {
                if let Some(&key) = SortKey::ALL.get(idx) {
                    self.view.sort = key;
                    self.save_view_pref();
                    self.reset_list_position();
                }
            }
            PickerKind::Group => {
                if let Some(&key) = GroupKey::ALL.get(idx) {
                    self.view.group = key;
                    self.save_view_pref();
                    self.reset_list_position();
                }
            }
            _ => {}
        }
        false
    }
}

/// Draws the options bar on `row` when any option is on. Returns whether it used the row.
pub(super) fn render_filter_bar(buf: &mut Buffer, row: Rect, state: &mut TuiState) -> bool {
    let Some(summary) = state.view_summary() else {
        return false;
    };
    let text = format!(" {summary}  [F: reset]");
    let width = usize::from(row.width);
    buf.set_stringn(
        row.x,
        row.y,
        truncate_width_ascii(&text, width, state.icons.is_ascii()),
        width,
        state.palette.accent(),
    );
    state.hitmap.push(row, HitTarget::FilterBar);
    true
}
