//! Issue List view (`1`) with priority glyphs, workflow icons, identifier, labels, assignee,
//! cycle pill, selection/hover styling, and hairline scrollbar.

use bitefoundry_tui_chrome::{
    render_section_header, selection_offset, truncate_width_ascii, FrameStyles,
};
use bitefoundry_tui_mouse::{render_scrollbar, ScrollbarGeom, ScrollbarStyle};
use ratatui::{buffer::Buffer, layout::Rect};
use unicode_width::UnicodeWidthStr;

use crate::{
    models::{LinearIssue, WorkflowStateType},
    ui::{
        filter_bar::{render_filter_bar, GroupKey},
        hitmap::{HitTarget, ScrollbarId},
        state::{FocusPane, TuiState},
    },
};

/// Renders a Linear priority glyph with ASCII fallback when `--no-nerd-fonts` is set.
#[must_use]
pub const fn priority_glyph(priority: i32, ascii: bool) -> &'static str {
    if ascii {
        return match priority {
            1 => "!",
            2 => "^",
            3 => "=",
            4 => "-",
            _ => ".",
        };
    }
    match priority {
        1 => "▲",
        2 => "▂",
        3 => "▪",
        4 => "▫",
        _ => "·",
    }
}

/// Renders a workflow state glyph with ASCII fallback when `--no-nerd-fonts` is set.
#[must_use]
pub const fn state_glyph(state_type: WorkflowStateType, ascii: bool) -> &'static str {
    if ascii {
        return match state_type {
            WorkflowStateType::Triage => "!",
            WorkflowStateType::Backlog => ".",
            WorkflowStateType::Unstarted => "o",
            WorkflowStateType::Started => "~",
            WorkflowStateType::Completed => "x",
            WorkflowStateType::Canceled | WorkflowStateType::Duplicate => "-",
        };
    }
    match state_type {
        WorkflowStateType::Triage => "◈",
        WorkflowStateType::Backlog => "◌",
        WorkflowStateType::Unstarted => "○",
        WorkflowStateType::Started => "◐",
        WorkflowStateType::Completed => "●",
        WorkflowStateType::Canceled | WorkflowStateType::Duplicate => "⊘",
    }
}

/// Renders the Issue List view into `area`.
pub fn render_list_view(buf: &mut Buffer, area: Rect, state: &mut TuiState) {
    if area.width < 10 || area.height < 2 {
        return;
    }

    let focused = state.focus == FocusPane::Main;
    let is_ascii = state.icons.is_ascii();
    let issues = state.visible_issues();
    let total = issues.len();
    state.sla_wake = crate::models::sla::next_sla_transition(&issues, state.frame_utc);

    // Header row inside list pane
    let header_rect = Rect::new(area.x, area.y, area.width, 1);
    let marked = issues.iter().filter(|i| state.is_marked(&i.id)).count();
    let hint = if focused && matches!(state.active_nav(), crate::ui::state::NavItem::Triage) {
        crate::ui::action::context_keys::TRIAGE_HINT.to_string()
    } else if marked > 0 {
        let sep = if is_ascii { "|" } else { "·" };
        format!(" {sep} {marked} selected  [Esc: clear]")
    } else {
        "  [1:List 2:Board]".to_string()
    };
    let marker = if focused {
        state.icons.chevron_right
    } else {
        ""
    };
    let view_title = format!(
        "{marker} {} ({total}){hint}",
        state.nav_label(state.active_nav())
    );
    buf.set_stringn(
        header_rect.x,
        header_rect.y,
        truncate_width_ascii(&view_title, usize::from(header_rect.width), is_ascii),
        usize::from(header_rect.width),
        if focused {
            state.palette.primary_bold()
        } else {
            state.palette.muted()
        },
    );

    let mut body = Rect::new(
        area.x,
        area.y.saturating_add(1),
        area.width,
        area.height.saturating_sub(1),
    );
    super::state_favorites::render_view_header(buf, &mut body, state, is_ascii);
    if body.height > 1 && render_filter_bar(buf, Rect { height: 1, ..body }, state) {
        body.y = body.y.saturating_add(1);
        body.height -= 1;
    }
    if body.height == 0 {
        return;
    }

    if issues.is_empty() {
        let empty = if state.view.is_filtering() {
            "  No issues match the filters. Press `F` to reset them."
        } else if state.search_query.trim().is_empty() {
            "  No issues in this view. Press `c` to create one."
        } else {
            "  No issues match search query. Press `Esc` to clear."
        };
        buf.set_stringn(
            body.x,
            body.y.saturating_add(1.min(body.height.saturating_sub(1))),
            truncate_width_ascii(empty, usize::from(body.width), is_ascii),
            usize::from(body.width),
            state.palette.muted(),
        );
        return;
    }

    let rows = list_lines(&issues, state.view.group);
    let total_rows = rows.len();
    let view_h = usize::from(body.height);
    let show_sb = total_rows > view_h && body.width > 6;
    let content_w = if show_sb {
        body.width.saturating_sub(1)
    } else {
        body.width
    };

    state.selected_issue_idx = state.selected_issue_idx.min(total.saturating_sub(1));
    state.frame_selected = issues.get(state.selected_issue_idx).map(|i| i.id.clone());
    let is_selected = |line: &ListLine| *line == ListLine::Issue(state.selected_issue_idx);
    let selected_row = rows.iter().position(is_selected).unwrap_or(0);
    let mut scroll = rows_offset(state, selected_row, total_rows, view_h);
    // Keep a group heading on screen together with its first issue.
    let under_heading = selected_row > 0 && matches!(rows[selected_row - 1], ListLine::Group(_));
    if state.list_follow_selection && scroll == selected_row && under_heading && view_h > 1 {
        scroll -= 1;
    }
    state.list_scroll = scroll;

    let frame_styles = FrameStyles {
        ascii: is_ascii,
        ..state.palette.frame_styles()
    };
    for (vis_idx, line) in rows.iter().skip(scroll).take(view_h).enumerate() {
        let y = body.y.saturating_add(vis_idx as u16);
        let row_rect = Rect::new(body.x, y, content_w, 1);
        match line {
            ListLine::Group(title) => {
                render_section_header(buf, row_rect, title, focused, &frame_styles);
            }
            ListLine::Issue(idx) => {
                render_issue_row(buf, row_rect, &issues[*idx], *idx, focused, is_ascii, state);
            }
        }
    }

    if show_sb {
        render_rows_scrollbar(buf, body, total_rows, state);
    }
}

/// A line of the list: an issue (by its index among the visible issues), or the heading of
/// the group that starts there.
#[derive(PartialEq, Eq)]
enum ListLine {
    Group(String),
    Issue(usize),
}

fn list_lines(issues: &[LinearIssue], group: GroupKey) -> Vec<ListLine> {
    let mut lines = Vec::with_capacity(issues.len() + 8);
    let mut current = None;
    for (idx, issue) in issues.iter().enumerate() {
        if group != GroupKey::None {
            let key = group.of(issue);
            if current.as_ref() != Some(&key) {
                let rest = issues[idx..].iter();
                let count = rest.take_while(|i| group.of(i) == key).count();
                lines.push(ListLine::Group(format!("{} ({count})", key.1)));
                current = Some(key);
            }
        }
        lines.push(ListLine::Issue(idx));
    }
    lines
}

pub(super) fn rows_offset(state: &TuiState, selected: usize, total: usize, view_h: usize) -> usize {
    if state.list_follow_selection {
        selection_offset(selected, total, view_h, state.list_scroll)
    } else {
        state.list_scroll.min(total.saturating_sub(view_h))
    }
}

/// Draws the main pane's row scrollbar on the right edge of `body`, at `state.list_scroll`.
pub(super) fn render_rows_scrollbar(
    buf: &mut Buffer,
    body: Rect,
    total: usize,
    state: &mut TuiState,
) {
    let sb_rect = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
    let view_h = usize::from(body.height);
    let geom = ScrollbarGeom::new(sb_rect, total, view_h, state.list_scroll);
    let thumb = if state.scrollbar_drag.active_id() == Some(ScrollbarId::List) {
        state.palette.accent()
    } else {
        state.palette.muted()
    };
    render_scrollbar(
        buf,
        geom,
        thumb,
        state.palette.rule(),
        if state.icons.is_ascii() {
            ScrollbarStyle::BareAscii
        } else {
            ScrollbarStyle::BareHairline
        },
    );
    state.scrollbar_geoms.insert(ScrollbarId::List, geom);
}

fn render_issue_row(
    buf: &mut Buffer,
    row_rect: Rect,
    issue: &LinearIssue,
    abs_idx: usize,
    focused: bool,
    ascii: bool,
    state: &mut TuiState,
) {
    let selected = abs_idx == state.selected_issue_idx;
    let hovered = !selected && state.hover.is_hovered(row_rect);
    let base_style = if selected && focused {
        state.palette.selected()
    } else if selected || hovered {
        state.palette.hover()
    } else {
        state.palette.primary()
    };

    let w = usize::from(row_rect.width);
    // Clear row with base background so selection highlight spans full width.
    buf.set_stringn(row_rect.x, row_rect.y, " ".repeat(w), w, base_style);

    let mut x = row_rect.x;
    let right_limit = row_rect.right();

    let marked = state.is_marked(&issue.id);
    let marker = match (marked, selected, ascii) {
        (true, _, false) => "✓",
        (true, _, true) => "*",
        (false, true, false) => "▸",
        (false, true, true) => ">",
        (false, false, _) => " ",
    };
    let marker_style = if marked && !selected {
        state.palette.accent()
    } else {
        base_style
    };
    buf.set_stringn(x, row_rect.y, marker, 1, marker_style);
    x = x.saturating_add(1);

    // Priority glyph
    let p_glyph = priority_glyph(issue.priority, ascii);
    let p_style = if selected {
        base_style
    } else {
        state.palette.priority_style(issue.priority)
    };
    if x < right_limit {
        buf.set_stringn(x, row_rect.y, p_glyph, 2, p_style);
        x = x.saturating_add(2);
    }

    // State glyph
    let s_glyph = state_glyph(issue.state_type, ascii);
    let s_style = if selected {
        base_style
    } else {
        state.palette.state_style(issue.state_type)
    };
    if x < right_limit {
        buf.set_stringn(x, row_rect.y, s_glyph, 2, s_style);
        x = x.saturating_add(2);
    }

    // Identifier (e.g. ENG-12)
    let id_text = format!("{:<7}", issue.identifier);
    let id_style = if selected {
        base_style
    } else {
        state.palette.muted()
    };
    if x < right_limit {
        let rem = usize::from(right_limit.saturating_sub(x));
        buf.set_stringn(x, row_rect.y, &id_text, rem, id_style);
        x = x.saturating_add(id_text.width().min(rem) as u16);
    }

    if let Some(status) = crate::models::sla::compute_sla_status(issue, state.frame_utc) {
        let badge = format!(" {} ", status.badge(ascii));
        let width = badge
            .width()
            .min(usize::from(right_limit.saturating_sub(x)));
        buf.set_stringn(x, row_rect.y, badge, width, base_style);
        x = x.saturating_add(width as u16);
    }

    // Right-side metadata pills (Cycle, Label, Assignee) when width allows
    let right_meta = format_row_right_meta(issue, usize::from(right_limit.saturating_sub(x)));
    let meta_w = right_meta.width();
    let title_budget = usize::from(right_limit.saturating_sub(x))
        .saturating_sub(meta_w.saturating_add(if meta_w > 0 { 1 } else { 0 }));

    if title_budget > 0 && x < right_limit {
        let fitted = truncate_width_ascii(&issue.title, title_budget, ascii);
        buf.set_stringn(x, row_rect.y, &fitted, title_budget, base_style);
    }

    if meta_w > 0 && right_limit >= row_rect.x.saturating_add(meta_w as u16) {
        let mx = right_limit.saturating_sub(meta_w as u16);
        let m_style = if selected {
            base_style
        } else {
            state.palette.muted()
        };
        buf.set_stringn(mx, row_rect.y, &right_meta, meta_w, m_style);
    }

    state.hitmap.push(row_rect, HitTarget::ListRow(abs_idx));
}

fn format_row_right_meta(issue: &LinearIssue, avail: usize) -> String {
    if avail < 22 {
        return String::new();
    }
    let mut parts = Vec::new();
    if avail >= 42 {
        if let Some(lbl) = issue.label_names.first() {
            parts.push(format!("[{lbl}]"));
        }
    }
    if avail >= 32 {
        if let Some(ref cyc) = issue.cycle_name {
            if let Some(short) = cyc.split_whitespace().nth(1) {
                parts.push(format!("C{short}"));
            }
        }
    }
    if let Some(ref name) = issue.assignee_name {
        let initials: String = name
            .split_whitespace()
            .filter_map(|w| w.chars().next())
            .take(2)
            .collect();
        if !initials.is_empty() {
            parts.push(initials);
        }
    }
    parts.join(" ")
}
