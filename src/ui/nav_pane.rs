//! Left Rail navigation pane (`Inbox`, `My Issues`, `Triage`, `Active Cycle`, `All Issues`,
//! `Saved Views`, `Teams`, `Projects`).

use bitefoundry_tui_chrome::{
    render_section_header, selection_offset, truncate_width_ascii, FrameStyles,
};
use bitefoundry_tui_mouse::{render_scrollbar, ScrollbarGeom, ScrollbarStyle};
use ratatui::{buffer::Buffer, layout::Rect};
use unicode_width::UnicodeWidthStr;

use crate::ui::{
    hitmap::{HitTarget, ScrollbarId},
    state::{FocusPane, NavItem, TuiState},
};

enum RailLine {
    Header(&'static str),
    Item(usize),
}

/// Renders the Left Rail pane and registers [`HitTarget::NavRow`] for clicking and drag-and-drop.
pub fn render_nav_pane(buf: &mut Buffer, area: Rect, state: &mut TuiState) {
    if area.width < 6 || area.height < 2 {
        return;
    }
    state.hitmap.push(area, HitTarget::NavPane);

    let focused = state.focus == FocusPane::Nav;
    let is_ascii = state.icons.is_ascii();
    let rows = build_rail_lines(&state.nav_items);
    let total_rows = rows.len();

    let view_h = usize::from(area.height);
    let show_sb = total_rows > view_h && area.width > 4;
    let content_w = if show_sb {
        area.width.saturating_sub(1)
    } else {
        area.width
    };

    let selected_line = rows
        .iter()
        .position(|r| matches!(r, RailLine::Item(idx) if *idx == state.selected_nav))
        .unwrap_or(0);
    state.nav_scroll = if state.nav_follow_selection {
        selection_offset(selected_line, total_rows, state.nav_scroll, view_h)
    } else {
        state.nav_scroll.min(total_rows.saturating_sub(view_h))
    };

    let frame_styles = FrameStyles {
        ascii: is_ascii,
        ..state.palette.frame_styles()
    };
    let shown: Vec<_> = rows.iter().skip(state.nav_scroll).take(view_h).collect();
    let navs: Vec<_> = shown
        .iter()
        .filter_map(|line| match line {
            RailLine::Item(idx) => state.nav_items.get(*idx),
            RailLine::Header(_) => None,
        })
        .collect();
    let mut counts = state.nav_counts(&navs).into_iter();
    for (vis_idx, line) in shown.into_iter().enumerate() {
        let y = area.y.saturating_add(vis_idx as u16);
        let row_rect = Rect::new(area.x, y, content_w, 1);
        match line {
            RailLine::Header(title) => {
                let label = focused.then(|| format!("{} {title}", state.icons.chevron_right));
                render_section_header(
                    buf,
                    row_rect,
                    label.as_deref().unwrap_or(title),
                    focused,
                    &frame_styles,
                );
            }
            RailLine::Item(idx) => {
                let count = counts.next().unwrap_or_default();
                render_nav_item_row(buf, row_rect, *idx, count, focused, is_ascii, state);
            }
        }
    }

    if show_sb {
        let sb_rect = Rect::new(area.right().saturating_sub(1), area.y, 1, area.height);
        let geom = ScrollbarGeom::new(sb_rect, total_rows, view_h, state.nav_scroll);
        let thumb = if state.scrollbar_drag.active_id() == Some(ScrollbarId::Nav) {
            state.palette.accent()
        } else {
            state.palette.muted()
        };
        render_scrollbar(
            buf,
            geom,
            thumb,
            state.palette.rule(),
            if is_ascii {
                ScrollbarStyle::BareAscii
            } else {
                ScrollbarStyle::BareHairline
            },
        );
        state.scrollbar_geoms.insert(ScrollbarId::Nav, geom);
    }
}

fn build_rail_lines(items: &[NavItem]) -> Vec<RailLine> {
    let mut rows = Vec::with_capacity(items.len() + 5);
    rows.push(RailLine::Header("VIEWS"));
    let mut added_views = false;
    let mut added_favorites = false;
    let mut added_catalogs = false;
    let mut added_teams = false;
    let mut added_projects = false;
    for (idx, item) in items.iter().enumerate() {
        match item {
            NavItem::Favorite { .. } if !added_favorites => {
                added_favorites = true;
                rows.push(RailLine::Header("FAVORITES"));
            }
            NavItem::SavedView { .. } if !added_views => {
                added_views = true;
                rows.push(RailLine::Header("SAVED VIEWS"));
            }
            NavItem::Catalog(_) if !added_catalogs => {
                added_catalogs = true;
                rows.push(RailLine::Header("WORKSPACE"));
            }
            NavItem::Team { .. } if !added_teams => {
                added_teams = true;
                rows.push(RailLine::Header("TEAMS"));
            }
            NavItem::Project { .. } if !added_projects => {
                added_projects = true;
                rows.push(RailLine::Header("PROJECTS"));
            }
            _ => {}
        }
        rows.push(RailLine::Item(idx));
    }
    rows
}

fn render_nav_item_row(
    buf: &mut Buffer,
    row_rect: Rect,
    idx: usize,
    count: usize,
    focused: bool,
    is_ascii: bool,
    state: &mut TuiState,
) {
    let Some(item) = state.nav_items.get(idx) else {
        return;
    };
    let selected = idx == state.selected_nav;
    let hovered = !selected && state.hover.is_hovered(row_rect);

    let style = if selected && focused {
        state.palette.selected()
    } else if selected {
        state.palette.accent()
    } else if hovered {
        state.palette.hover()
    } else {
        state.palette.primary()
    };

    let glyph = nav_glyph(item, is_ascii);
    let label = state.nav_label(item);
    let count_str = match item {
        NavItem::Favorite { .. } => String::new(),
        _ => format!(" {count}"),
    };
    let w = usize::from(row_rect.width);
    let cw = UnicodeWidthStr::width(count_str.as_str());
    let marker = if selected {
        if is_ascii {
            ">"
        } else {
            "┃"
        }
    } else {
        " "
    };

    let prefix = format!("{marker}{glyph} ");
    let pw = UnicodeWidthStr::width(prefix.as_str());
    let label_budget = w.saturating_sub(pw + cw);
    let fitted = truncate_width_ascii(&label, label_budget, is_ascii);
    let used = pw + UnicodeWidthStr::width(fitted.as_str());
    let pad = w.saturating_sub(used + cw);

    buf.set_stringn(
        row_rect.x,
        row_rect.y,
        format!("{prefix}{fitted}{}{count_str}", " ".repeat(pad)),
        w,
        style,
    );
    state.hitmap.push(row_rect, HitTarget::NavRow(idx));
}

fn nav_glyph(item: &NavItem, ascii: bool) -> &'static str {
    if ascii {
        return match item {
            NavItem::Inbox => "I",
            NavItem::MyIssues => "@",
            NavItem::Triage => "!",
            NavItem::ActiveCycle => "*",
            NavItem::AllIssues => "#",
            NavItem::SavedView { .. } => "V",
            NavItem::Favorite { .. } => "*",
            NavItem::Catalog(_) => "W",
            NavItem::Team { .. } => "T",
            NavItem::Project { .. } => "P",
        };
    }
    match item {
        NavItem::Inbox => "▤",
        NavItem::MyIssues => "◎",
        NavItem::Triage => "◈",
        NavItem::ActiveCycle => "⟳",
        NavItem::AllIssues => "☰",
        NavItem::SavedView { .. } => "◇",
        NavItem::Favorite { .. } => "★",
        NavItem::Catalog(_) => "▣",
        NavItem::Team { .. } => "■",
        NavItem::Project { .. } => "◆",
    }
}
