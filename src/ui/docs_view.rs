//! The Documents catalog: list rows, and the inspector with a document's Markdown.

use std::sync::Arc;

use bitefoundry_tui_chrome::{truncate_width, wrap_plain_text, SegmentedLineStreamBuilder};
use ratatui::text::{Line, Span};

use crate::{
    models::LinearDocument,
    ui::{
        catalog_view::CatalogRow,
        detail_view::{parse_display_markdown, render_rich_blocks},
        state::{DetailCacheKey, DetailSegment, DetailStream, TuiState},
        theme::LinearPalette,
    },
};

/// Widest a project or initiative name gets in a list row.
const HOME_WIDTH: usize = 18;

/// `YYYY-MM-DD` of an RFC 3339 timestamp.
fn day(timestamp: &str) -> &str {
    timestamp.get(..10).unwrap_or(timestamp)
}

/// The project or initiative a document belongs to.
fn home(document: &LinearDocument) -> Option<&str> {
    let project = document.project_name.as_deref();
    project.or(document.initiative_name.as_deref())
}

/// Rows of the Documents list, in the order of [`TuiState::visible_documents`].
pub(super) fn document_rows(state: &TuiState, ascii: bool) -> Vec<CatalogRow> {
    let glyph = if ascii { "=" } else { "≡" };
    let rows = state.visible_documents().into_iter().map(|document| {
        let mut meta = vec![
            day(&document.updated_at).to_string(),
            truncate_width(home(document).unwrap_or_default(), HOME_WIDTH),
        ];
        meta.extend(document.creator_name.clone());
        CatalogRow {
            mark: Span::styled(glyph, state.palette.muted()),
            title: document.title.clone(),
            meta,
        }
    });
    rows.collect()
}

/// The cache key and inputs of the selected document's inspector, or `None` when the list
/// is empty.
pub(super) fn selected_document_inspector(
    state: &TuiState,
    width: u16,
    ascii: bool,
) -> Option<(DetailCacheKey, impl FnOnce(&TuiState) -> DetailStream)> {
    let document = state.selected_document()?;
    let key = DetailCacheKey {
        issue_id: format!("document:{}", document.id),
        updated_at: format!(
            "{}|{}|{:?}",
            document.title,
            document.updated_at,
            home(document)
        ),
        comment_count: document.content.as_ref().map_or(0, String::len),
        sub_issue_count: 0,
        extras_count: (0, 0, 0),
        width,
        theme_id: state.palette.resolved_id.clone(),
        ascii_icons: ascii,
    };
    let build = move |state: &TuiState| {
        let document = state.selected_document().expect("selected above");
        build_document_stream(document, usize::from(width), &state.palette, ascii)
    };
    Some((key, build))
}

/// Builds the inspector lines of a document.
#[must_use]
pub fn build_document_stream(
    document: &LinearDocument,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
) -> DetailStream {
    let rule = if ascii { "-" } else { "─" }.repeat(width.min(56));
    let meta = |label: &str, value: &str| {
        Line::from(vec![
            Span::styled(format!("{label:<10}"), palette.muted()),
            Span::styled(value.to_string(), palette.primary()),
        ])
    };

    let mut lines: Vec<Line<'static>> = wrap_plain_text(&document.title, width)
        .into_iter()
        .map(|line| Line::styled(line, palette.primary_bold()))
        .collect();
    lines.push(Line::styled(rule.clone(), palette.rule()));
    if let Some(project) = &document.project_name {
        lines.push(meta("Project", project));
    }
    if let Some(initiative) = &document.initiative_name {
        lines.push(meta("Initiative", initiative));
    }
    if let Some(creator) = &document.creator_name {
        lines.push(meta("Author", creator));
    }
    lines.push(meta("Updated", day(&document.updated_at)));
    lines.push(Line::styled(rule, palette.rule()));

    let content = document.content.as_deref().map(str::trim);
    let content = content
        .filter(|c| !c.is_empty())
        .unwrap_or("_Empty document. Press `e` to write it in $EDITOR._");
    let blocks = parse_display_markdown(content);
    render_rich_blocks(&blocks, width, palette, ascii, &mut lines);

    let mut builder = SegmentedLineStreamBuilder::new();
    builder.push_segment(DetailSegment::Text, Arc::from(lines));
    builder.build()
}
