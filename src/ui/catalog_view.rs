//! Catalog lists in the main pane: one row per entry of the open catalog (see
//! `state_catalog.rs`), with the cursor, hover, scrolling, and click targets they share.

use bitefoundry_tui_chrome::{selection_offset, truncate_width, ASCII_ICONS};
use ratatui::{buffer::Buffer, layout::Rect, text::Span};
use unicode_width::UnicodeWidthStr;

use crate::ui::{
    docs_view::document_rows,
    hitmap::HitTarget,
    initiatives_view::initiative_rows,
    list_view::render_rows_scrollbar,
    projects_view::project_rows,
    state::{FocusPane, TuiState},
    state_catalog::Catalog,
};

/// Narrowest title a row keeps before it starts dropping `meta` columns.
const MIN_TITLE_WIDTH: usize = 18;
/// Cells in front of the title: the cursor, the mark, and a space.
const LEFT_WIDTH: usize = 3;

/// One line of a catalog list.
pub struct CatalogRow {
    /// A one-cell glyph in front of the title, in its own color.
    pub mark: Span<'static>,
    pub title: String,
    /// Right-aligned columns; the last ones are dropped first when the row is narrow.
    pub meta: Vec<String>,
}

/// Renders the open catalog into `area`.
pub fn render_catalog_view(buf: &mut Buffer, area: Rect, state: &mut TuiState, catalog: Catalog) {
    if area.width < 10 || area.height < 2 {
        return;
    }
    let focused = state.focus == FocusPane::Main;
    let ascii = state.icons == ASCII_ICONS;
    let rows = match catalog {
        Catalog::Projects => project_rows(state, ascii),
        Catalog::Documents => document_rows(state, ascii),
        Catalog::Initiatives => initiative_rows(state, ascii),
    };
    let total = rows.len();

    let header = format!(" {} ({total}){}", catalog.title(), catalog.hint());
    buf.set_stringn(
        area.x,
        area.y,
        truncate_width(&header, usize::from(area.width)),
        usize::from(area.width),
        if focused {
            state.palette.primary_bold()
        } else {
            state.palette.muted()
        },
    );

    let body = Rect::new(
        area.x,
        area.y.saturating_add(1),
        area.width,
        area.height.saturating_sub(1),
    );
    if body.height == 0 {
        return;
    }
    if rows.is_empty() {
        let empty = if state.search_query.trim().is_empty() {
            "  Nothing here yet."
        } else {
            "  Nothing matches the search query. Press `Esc` to clear."
        };
        buf.set_stringn(
            body.x,
            body.y.saturating_add(1.min(body.height.saturating_sub(1))),
            truncate_width(empty, usize::from(body.width)),
            usize::from(body.width),
            state.palette.muted(),
        );
        return;
    }

    let view_h = usize::from(body.height);
    let show_sb = total > view_h && body.width > 6;
    let content_w = if show_sb {
        body.width.saturating_sub(1)
    } else {
        body.width
    };
    let selected = state.catalog_row(catalog);
    state.list_scroll = selection_offset(selected, total, state.list_scroll, view_h);
    let meta_widths = fitted_meta_widths(&rows, usize::from(content_w));

    for (vis_idx, row) in rows.iter().skip(state.list_scroll).take(view_h).enumerate() {
        let abs_idx = state.list_scroll + vis_idx;
        let row_rect = Rect::new(body.x, body.y.saturating_add(vis_idx as u16), content_w, 1);
        let meta = aligned_meta(&row.meta, &meta_widths);
        render_catalog_row(
            buf,
            row_rect,
            row,
            &meta,
            abs_idx == selected,
            focused,
            state,
        );
        state.hitmap.push(row_rect, HitTarget::CatalogRow(abs_idx));
    }
    if show_sb {
        render_rows_scrollbar(buf, body, total, state);
    }
}

fn render_catalog_row(
    buf: &mut Buffer,
    row_rect: Rect,
    row: &CatalogRow,
    meta: &str,
    selected: bool,
    focused: bool,
    state: &TuiState,
) {
    let base = if selected && focused {
        state.palette.selected()
    } else if selected || state.hover.is_hovered(row_rect) {
        state.palette.hover()
    } else {
        state.palette.primary()
    };
    let w = usize::from(row_rect.width);
    buf.set_stringn(row_rect.x, row_rect.y, " ".repeat(w), w, base);

    let marker = match (selected, state.icons == ASCII_ICONS) {
        (false, _) => " ",
        (true, true) => ">",
        (true, false) => "▸",
    };
    buf.set_stringn(row_rect.x, row_rect.y, marker, w, base);
    let mark_style = if selected && focused {
        base
    } else {
        row.mark.style
    };
    buf.set_stringn(
        row_rect.x + 1,
        row_rect.y,
        row.mark.content.as_ref(),
        1,
        mark_style,
    );

    // `▸● ` takes three cells; the title follows, the meta columns end the row.
    let left_w = LEFT_WIDTH.min(w);
    let meta_w = meta.width();
    let title_budget = (w - left_w).saturating_sub(if meta_w > 0 { meta_w + 2 } else { 0 });
    buf.set_stringn(
        row_rect.x + left_w as u16,
        row_rect.y,
        truncate_width(&row.title, title_budget),
        title_budget,
        base,
    );
    if meta_w > 0 {
        let meta_style = if selected && focused {
            base
        } else {
            state.palette.muted()
        };
        buf.set_stringn(
            row_rect.right().saturating_sub(meta_w as u16 + 1),
            row_rect.y,
            meta,
            meta_w,
            meta_style,
        );
    }
}

/// Width of each meta column that fits a row `row_width` cells wide: the widest value of
/// that column in any row, for as many leading columns as leave the title its minimum.
fn fitted_meta_widths(rows: &[CatalogRow], row_width: usize) -> Vec<usize> {
    let budget = row_width.saturating_sub(LEFT_WIDTH + MIN_TITLE_WIDTH);
    let columns = rows.iter().map(|row| row.meta.len()).max().unwrap_or(0);
    let mut widths = Vec::with_capacity(columns);
    let mut used = 0;
    for column in 0..columns {
        let cells = rows.iter().filter_map(|row| row.meta.get(column));
        let width = cells.map(|cell| cell.width()).max().unwrap_or(0);
        used += width + if column == 0 { 0 } else { 2 };
        if used > budget {
            break;
        }
        widths.push(width);
    }
    widths
}

/// The meta columns of one row, each padded to its column's width.
fn aligned_meta(columns: &[String], widths: &[usize]) -> String {
    let cells = widths.iter().enumerate().map(|(idx, &width)| {
        let cell = columns.get(idx).map_or("", String::as_str);
        format!("{cell}{}", " ".repeat(width.saturating_sub(cell.width())))
    });
    cells.collect::<Vec<_>>().join("  ")
}
