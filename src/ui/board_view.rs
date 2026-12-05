//! Kanban Board view (`2`) with team workflow columns, card stacks, column drop zones,
//! and horizontal windowing.

use bitefoundry_tui_chrome::{selection_offset, truncate_width, wrap_plain_text, ASCII_ICONS};
use ratatui::{buffer::Buffer, layout::Rect};
use unicode_width::UnicodeWidthStr;

use crate::{
    models::LinearIssue,
    ui::{
        hitmap::HitTarget,
        list_view::{priority_glyph, state_glyph},
        state::{BoardColumnData, FocusPane, TuiState},
        state_ops::board_pick,
    },
};

const CARD_HEIGHT: u16 = 4;
const MIN_COL_WIDTH: u16 = 18;

/// Renders the Kanban Board view into `area`, registering [`HitTarget::BoardColumn`] and
/// [`HitTarget::BoardCard`] for keyboard navigation, click selection, and Day-1 drag-and-drop.
pub fn render_board_view(buf: &mut Buffer, area: Rect, state: &mut TuiState) {
    if area.width < 16 || area.height < 4 {
        return;
    }

    let focused = state.focus == FocusPane::Main;
    let is_ascii = state.icons == ASCII_ICONS;
    let cols = state.board_columns();
    let all_cards = cols.iter().flat_map(|c| &c.issues);
    state.sla_wake = crate::models::sla::next_sla_transition(all_cards, state.frame_utc);
    if cols.is_empty() {
        return;
    }

    state.board_col = state.board_col.min(cols.len().saturating_sub(1));
    let selected = board_pick(&cols, state.board_col, state.board_row);
    state.frame_selected = selected.map(|i| i.id.clone());
    if state.board_col_scrolls.len() < cols.len() {
        state.board_col_scrolls.resize(cols.len(), 0);
    }

    // Header bar
    let total_issues: usize = cols.iter().map(|c| c.issues.len()).sum();
    let marked = cols
        .iter()
        .flat_map(|c| &c.issues)
        .filter(|i| state.is_marked(&i.id))
        .count();
    let hint = if focused && matches!(state.active_nav(), crate::ui::state::NavItem::Triage) {
        crate::ui::action::context_keys::TRIAGE_HINT.to_string()
    } else if marked > 0 {
        format!(" · {marked} selected  [Esc: clear]")
    } else {
        "  [Left/Right cols · j/k cards · drag card -> column/sidebar]".to_string()
    };
    let marker = if focused {
        state.icons.chevron_right
    } else {
        ""
    };
    let header_txt = format!(
        "{marker} {} · Kanban ({total_issues}){hint}",
        state.nav_label(state.active_nav())
    );
    buf.set_stringn(
        area.x,
        area.y,
        truncate_width(&header_txt, usize::from(area.width)),
        usize::from(area.width),
        if focused {
            state.palette.primary_bold()
        } else {
            state.palette.muted()
        },
    );

    let mut board_area = Rect::new(
        area.x,
        area.y.saturating_add(1),
        area.width,
        area.height.saturating_sub(1),
    );
    let bar_row = Rect {
        height: 1,
        ..board_area
    };
    if board_area.height > 3 && super::filter_bar::render_filter_bar(buf, bar_row, state) {
        board_area.y = board_area.y.saturating_add(1);
        board_area.height -= 1;
    }
    if board_area.height < 3 {
        return;
    }

    // Determine how many columns fit side-by-side cleanly
    let max_visible_cols = usize::from((board_area.width / MIN_COL_WIDTH).max(1)).min(cols.len());
    state.board_horiz_offset = selection_offset(
        state.board_col,
        cols.len(),
        state.board_horiz_offset,
        max_visible_cols,
    );

    let visible_count = max_visible_cols;
    let gap_w: u16 = 1;
    let total_gaps = (visible_count.saturating_sub(1) as u16).saturating_mul(gap_w);
    let usable_w = board_area.width.saturating_sub(total_gaps);
    let base_col_w = usable_w / (visible_count as u16).max(1);
    let extra_w = usable_w % (visible_count as u16).max(1);

    let mut cur_x = board_area.x;
    for vis_slot in 0..visible_count {
        let col_idx = state.board_horiz_offset + vis_slot;
        let Some(col_data) = cols.get(col_idx) else {
            break;
        };
        let col_w = base_col_w + u16::from((vis_slot as u16) < extra_w);
        let col_rect = Rect::new(cur_x, board_area.y, col_w, board_area.height);

        render_board_column(buf, col_rect, col_idx, col_data, focused, is_ascii, state);

        cur_x = cur_x.saturating_add(col_w);
        if vis_slot + 1 < visible_count && cur_x < board_area.right() {
            let sep = if is_ascii { "|" } else { "│" };
            let rule = state.palette.rule();
            for y in board_area.y..board_area.bottom() {
                buf.set_stringn(cur_x, y, sep, 1, rule);
            }
            cur_x = cur_x.saturating_add(1);
        }
    }
}

fn render_board_column(
    buf: &mut Buffer,
    col_rect: Rect,
    col_idx: usize,
    col: &BoardColumnData,
    focused: bool,
    ascii: bool,
    state: &mut TuiState,
) {
    // Register full column drop zone first (cards render on top in z-order)
    state.hitmap.push(col_rect, HitTarget::BoardColumn(col_idx));

    let is_active_col = col_idx == state.board_col;
    let glyph = state_glyph(col.state_type, ascii);
    let col_hdr = format!(" {glyph} {} ({})", col.title, col.issues.len());
    let hdr_style = if is_active_col && focused {
        state.palette.accent()
    } else {
        state.palette.state_style(col.state_type)
    };
    buf.set_stringn(
        col_rect.x,
        col_rect.y,
        truncate_width(&col_hdr, usize::from(col_rect.width)),
        usize::from(col_rect.width),
        hdr_style,
    );

    // Subtle column header underline
    if col_rect.height >= 2 {
        let rule_ch = if ascii { "-" } else { "─" };
        let rule_style = if is_active_col && focused {
            state.palette.rule_focused()
        } else {
            state.palette.rule()
        };
        buf.set_stringn(
            col_rect.x,
            col_rect.y.saturating_add(1),
            rule_ch.repeat(usize::from(col_rect.width)),
            usize::from(col_rect.width),
            rule_style,
        );
    }

    let cards_area = Rect::new(
        col_rect.x,
        col_rect.y.saturating_add(2),
        col_rect.width,
        col_rect.height.saturating_sub(2),
    );
    if cards_area.height == 0 {
        return;
    }

    if col.issues.is_empty() {
        buf.set_stringn(
            cards_area.x.saturating_add(1),
            cards_area.y,
            truncate_width("(empty)", usize::from(cards_area.width.saturating_sub(1))),
            usize::from(cards_area.width.saturating_sub(1)),
            state.palette.muted(),
        );
        return;
    }

    let slots = usize::from((cards_area.height / CARD_HEIGHT).max(1));
    let scroll_ref = &mut state.board_col_scrolls[col_idx];
    if is_active_col {
        let sel = state.board_row.min(col.issues.len().saturating_sub(1));
        *scroll_ref = selection_offset(sel, col.issues.len(), *scroll_ref, slots);
    } else if *scroll_ref >= col.issues.len() {
        *scroll_ref = 0;
    }
    let scroll = *scroll_ref;

    for (vis_idx, issue) in col.issues.iter().skip(scroll).take(slots).enumerate() {
        let row_idx = scroll + vis_idx;
        let card_y = cards_area
            .y
            .saturating_add((vis_idx as u16).saturating_mul(CARD_HEIGHT));
        let card_h = CARD_HEIGHT
            .min(cards_area.bottom().saturating_sub(card_y))
            .max(1);
        let card_rect = Rect::new(cards_area.x, card_y, cards_area.width, card_h);
        let selected = is_active_col && row_idx == state.board_row;
        render_kanban_card(
            buf, card_rect, col_idx, row_idx, issue, selected, focused, ascii, state,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_kanban_card(
    buf: &mut Buffer,
    rect: Rect,
    col_idx: usize,
    row_idx: usize,
    issue: &LinearIssue,
    selected: bool,
    focused: bool,
    ascii: bool,
    state: &mut TuiState,
) {
    let hovered = !selected && state.hover.is_hovered(rect);
    let card_style = if selected && focused {
        state.palette.selected()
    } else if selected || hovered {
        state.palette.hover()
    } else {
        state.palette.primary()
    };

    let w = usize::from(rect.width);
    let inner_w = w.saturating_sub(2);
    let bar = if selected {
        if ascii {
            ">"
        } else {
            "┃"
        }
    } else if ascii {
        "|"
    } else {
        "│"
    };
    let bar_style = if selected {
        state.palette.accent()
    } else {
        state.palette.rule()
    };

    // Row 0: priority + identifier + assignee initials
    let p_glyph = priority_glyph(issue.priority, ascii);
    let initials: String = issue
        .assignee_name
        .as_deref()
        .map(|n| {
            n.split_whitespace()
                .filter_map(|part| part.chars().next())
                .take(2)
                .collect()
        })
        .unwrap_or_default();
    let mut left_hdr = format!("{p_glyph} {}", issue.identifier);
    if let Some(status) = crate::models::sla::compute_sla_status(issue, state.frame_utc) {
        left_hdr.push(' ');
        left_hdr.push_str(status.badge(ascii));
    }
    let pad = inner_w.saturating_sub(left_hdr.width() + initials.width());
    let row0 = format!("{left_hdr}{}{initials}", " ".repeat(pad));

    // A marked card shows a check in place of the first bar segment.
    if state.is_marked(&issue.id) {
        let check = if ascii { "*" } else { "✓" };
        buf.set_stringn(rect.x, rect.y, check, 1, state.palette.accent());
    } else {
        buf.set_stringn(rect.x, rect.y, bar, 1, bar_style);
    }
    buf.set_stringn(
        rect.x.saturating_add(1),
        rect.y,
        format!(" {}", truncate_width(&row0, inner_w)),
        w.saturating_sub(1),
        if selected {
            card_style
        } else {
            state.palette.priority_style(issue.priority)
        },
    );

    // Rows 1..2: wrapped title lines
    let wrapped = wrap_plain_text(&issue.title, inner_w.max(4));
    for line_offset in 0..2u16 {
        let y = rect.y.saturating_add(1 + line_offset);
        if y >= rect.bottom() {
            break;
        }
        buf.set_stringn(rect.x, y, bar, 1, bar_style);
        let text = wrapped
            .get(usize::from(line_offset))
            .map_or("", String::as_str);
        let fit = truncate_width(text, inner_w);
        let fill = inner_w.saturating_sub(fit.width());
        buf.set_stringn(
            rect.x.saturating_add(1),
            y,
            format!(" {fit}{}", " ".repeat(fill)),
            w.saturating_sub(1),
            card_style,
        );
    }

    // Row 3: subtle label / spacing separator
    if rect.height >= 4 {
        let y = rect.y.saturating_add(3);
        let lbl = issue
            .label_names
            .first()
            .map(|l| format!("  #{l}"))
            .unwrap_or_default();
        buf.set_stringn(rect.x, y, truncate_width(&lbl, w), w, state.palette.muted());
    }

    state.hitmap.push(
        rect,
        HitTarget::BoardCard {
            col: col_idx,
            row: row_idx,
        },
    );
}
