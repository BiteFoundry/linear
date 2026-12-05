//! The Initiatives catalog: list rows with health and status, and the inspector with an
//! initiative's properties and the projects it groups.

use std::sync::Arc;

use bitefoundry_tui_chrome::{truncate_width, wrap_plain_text, SegmentedLineStreamBuilder};
use ratatui::text::{Line, Span};

use crate::{
    models::{LinearInitiative, LinearProject, ProjectHealth},
    ui::{
        catalog_view::CatalogRow,
        detail_view::{parse_display_markdown, render_rich_blocks},
        projects_view::{health_mark, health_style, progress_bar},
        state::{DetailCacheKey, DetailSegment, DetailStream, TuiState},
        theme::LinearPalette,
    },
};

/// `active` -> `Active`.
fn status_label(status: &str) -> String {
    let mut chars = status.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Rows of the Initiatives list, in the order of [`TuiState::visible_initiatives`].
pub(super) fn initiative_rows(state: &TuiState, ascii: bool) -> Vec<CatalogRow> {
    let rows = state.visible_initiatives().into_iter().map(|initiative| {
        let projects = match initiative.project_ids.len() {
            1 => "1 project".to_string(),
            n => format!("{n} projects"),
        };
        let mut meta = vec![projects, status_label(&initiative.status)];
        meta.extend(initiative.target_date.clone());
        meta.extend(initiative.owner_name.clone());
        CatalogRow {
            mark: health_mark(initiative.health, &state.palette, ascii),
            title: initiative.name.clone(),
            meta,
        }
    });
    rows.collect()
}

/// The cache key and inputs of the selected initiative's inspector, or `None` when the list
/// is empty.
pub(super) fn selected_initiative_inspector(
    state: &TuiState,
    width: u16,
    ascii: bool,
) -> Option<(DetailCacheKey, impl FnOnce(&TuiState) -> DetailStream)> {
    let initiative = state.selected_initiative()?;
    let grouped = |p: &&LinearProject| initiative.project_ids.contains(&p.id);
    let projects: Vec<&LinearProject> = state.projects.iter().filter(grouped).collect();
    let key = DetailCacheKey {
        issue_id: format!("initiative:{}", initiative.id),
        // Everything the lines show.
        updated_at: format!("{initiative:?}|{projects:?}"),
        comment_count: 0,
        sub_issue_count: projects.len(),
        extras_count: (0, 0, 0),
        width,
        theme_id: state.palette.resolved_id.clone(),
        ascii_icons: ascii,
    };
    let build = move |state: &TuiState| {
        let initiative = state.selected_initiative().expect("selected above");
        let grouped = |p: &&LinearProject| initiative.project_ids.contains(&p.id);
        let projects: Vec<_> = state.projects.iter().filter(grouped).cloned().collect();
        let width = usize::from(width);
        build_initiative_stream(initiative, &projects, width, &state.palette, ascii)
    };
    Some((key, build))
}

/// Builds the inspector lines of an initiative and the projects it groups.
#[must_use]
pub fn build_initiative_stream(
    initiative: &LinearInitiative,
    projects: &[LinearProject],
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
) -> DetailStream {
    let rule = if ascii { "-" } else { "─" }.repeat(width.min(56));
    let meta = |label: &str, value: Span<'static>| {
        Line::from(vec![
            Span::styled(format!("{label:<10}"), palette.muted()),
            value,
        ])
    };
    let plain = |text: String| Span::styled(text, palette.primary());

    let mut lines: Vec<Line<'static>> = wrap_plain_text(&initiative.name, width)
        .into_iter()
        .map(|line| Line::styled(line, palette.primary_bold()))
        .collect();
    lines.push(Line::styled(rule.clone(), palette.rule()));
    lines.push(meta("Status", plain(status_label(&initiative.status))));
    let health = initiative.health;
    lines.push(meta(
        "Health",
        Span::styled(
            health.map_or("Not reported", ProjectHealth::label),
            health_style(health, palette),
        ),
    ));
    if let Some(owner) = &initiative.owner_name {
        lines.push(meta("Owner", plain(owner.clone())));
    }
    if let Some(target) = &initiative.target_date {
        lines.push(meta("Target", plain(target.clone())));
    }
    lines.push(Line::styled(rule, palette.rule()));

    if let Some(description) = initiative.description.as_deref().map(str::trim) {
        let blocks = parse_display_markdown(description);
        render_rich_blocks(&blocks, width, palette, ascii, &mut lines);
    }

    lines.push(Line::default());
    lines.push(Line::styled(
        format!("Projects ({})", projects.len()),
        palette.sub_accent(),
    ));
    for project in projects {
        let bar = progress_bar(project.progress, 8, ascii);
        let name_width = width.saturating_sub(bar.chars().count() + 4);
        let name = truncate_width(&project.name, name_width);
        let mut mark = health_mark(project.health, palette, ascii);
        mark.content = format!(" {} ", mark.content).into();
        lines.push(Line::from(vec![
            mark,
            Span::styled(format!("{name:<name_width$} "), palette.primary()),
            Span::styled(bar, palette.muted()),
        ]));
    }
    if projects.is_empty() {
        lines.push(Line::styled(" No projects yet.", palette.muted()));
    }

    let mut builder = SegmentedLineStreamBuilder::new();
    builder.push_segment(DetailSegment::Text, Arc::from(lines));
    builder.build()
}
