//! The Projects catalog: list rows with health and progress, and the inspector with a
//! project's properties, milestones, and status update feed.

use std::sync::Arc;

use bitefoundry_tui_chrome::{truncate_width, wrap_plain_text, SegmentedLineStreamBuilder};
use ratatui::{
    style::Style,
    text::{Line, Span},
};

use crate::{
    models::{LinearProject, ProjectHealth, WorkflowStateType},
    ui::{
        catalog_view::CatalogRow,
        chart::scope_progress_lines,
        detail_view::{parse_display_markdown, render_rich_blocks},
        state::{DetailCacheKey, DetailSegment, DetailStream, TuiState},
        state_catalog::ProjectExtras,
        theme::LinearPalette,
    },
};

type Lines = Vec<Line<'static>>;

/// `████████░░ 80%`: `progress` (`0.0..=1.0`) over `cells` cells, then the percentage.
#[must_use]
pub fn progress_bar(progress: f64, cells: usize, ascii: bool) -> String {
    let share = progress.clamp(0.0, 1.0);
    let filled = ((share * cells as f64).round() as usize).min(cells);
    let (full, empty) = if ascii { ("#", "-") } else { ("█", "░") };
    let percent = (share * 100.0).round() as u32;
    format!(
        "{}{} {percent:>3}%",
        full.repeat(filled),
        empty.repeat(cells - filled)
    )
}

pub(super) fn health_style(health: Option<ProjectHealth>, palette: &LinearPalette) -> Style {
    match health {
        Some(ProjectHealth::OnTrack) => palette.badge_ok(),
        Some(ProjectHealth::AtRisk) => palette.badge_warn(),
        Some(ProjectHealth::OffTrack) => palette.badge_err(),
        None => palette.muted(),
    }
}

/// A dot in the color of the health; hollow when none was reported.
pub(super) fn health_mark(
    health: Option<ProjectHealth>,
    palette: &LinearPalette,
    ascii: bool,
) -> Span<'static> {
    let glyph = match (health, ascii) {
        (Some(ProjectHealth::OnTrack), true) => "+",
        (Some(ProjectHealth::AtRisk), true) => "!",
        (Some(ProjectHealth::OffTrack), true) => "x",
        (None, true) => "-",
        (Some(_), false) => "●",
        (None, false) => "○",
    };
    Span::styled(glyph, health_style(health, palette))
}

/// Rows of the Projects list, in the order of [`TuiState::visible_projects`].
pub(super) fn project_rows(state: &TuiState, ascii: bool) -> Vec<CatalogRow> {
    let rows = state.visible_projects().into_iter().map(|project| {
        let status = project.status_name.as_deref().unwrap_or(&project.state);
        let mut meta = vec![progress_bar(project.progress, 8, ascii), status.to_string()];
        meta.extend(project.target_date.clone());
        meta.extend(project.lead_name.clone());
        CatalogRow {
            mark: health_mark(project.health, &state.palette, ascii),
            title: project.name.clone(),
            meta,
        }
    });
    rows.collect()
}

/// The cache key and inputs of the selected project's inspector, or `None` when the list
/// is empty.
pub(super) fn selected_project_inspector(
    state: &TuiState,
    width: u16,
    ascii: bool,
) -> Option<(DetailCacheKey, impl FnOnce(&TuiState) -> DetailStream)> {
    let project = state.selected_project()?;
    let extras = state.project_extras.get(&project.id);
    let in_project = |i: &&crate::models::LinearIssue| {
        !i.archived && i.project_id.as_deref() == Some(project.id.as_str())
    };
    let issues: Vec<_> = state.issues.iter().filter(in_project).collect();
    let done = issues
        .iter()
        .filter(|i| i.state_type == WorkflowStateType::Completed);
    let counts = (issues.len(), done.count());

    let key = DetailCacheKey {
        issue_id: format!("project:{}", project.id),
        // Everything the lines show that the counts below do not cover.
        updated_at: format!(
            "{}|{:?}|{:?}|{}|{:?}|{:?}",
            project.name,
            project.status_name,
            project.health,
            project.progress,
            project.target_date,
            project.description
        ),
        comment_count: extras.map_or(0, |e| e.updates.len()),
        sub_issue_count: extras.map_or(0, |e| e.milestones.len()),
        extras_count: (counts.0, counts.1, 0),
        width,
        theme_id: state.palette.resolved_id.clone(),
        ascii_icons: ascii,
    };
    let build = move |state: &TuiState| {
        let project = state.selected_project().expect("selected above");
        let extras = state.project_extras.get(&project.id);
        build_project_stream(
            project,
            &extras.cloned().unwrap_or_default(),
            counts,
            usize::from(width),
            &state.palette,
            ascii,
        )
    };
    Some((key, build))
}

/// Builds the inspector lines of a project. `issues` is how many issues it has and how
/// many of them are done.
#[must_use]
pub fn build_project_stream(
    project: &LinearProject,
    extras: &ProjectExtras,
    issues: (usize, usize),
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

    let mut lines: Lines = wrap_plain_text(&project.name, width)
        .into_iter()
        .map(|line| Line::styled(line, palette.primary_bold()))
        .collect();
    lines.push(Line::styled(rule.clone(), palette.rule()));
    let overview = &extras.overview;
    let has_history =
        !overview.scope_history.is_empty() || !overview.completed_scope_history.is_empty();
    if has_history {
        lines.extend(scope_progress_lines(
            &overview.scope_history,
            &overview.completed_scope_history,
            project.progress,
            width,
            palette,
            ascii,
        ));
    }
    let status = project.status_name.as_deref().unwrap_or(&project.state);
    lines.push(meta("Status", plain(status.to_string())));
    let health = project.health.map_or("Not reported", ProjectHealth::label);
    lines.push(meta(
        "Health",
        Span::styled(health, health_style(project.health, palette)),
    ));
    if !has_history {
        let bar = progress_bar(project.progress, 10, ascii);
        lines.push(meta("Progress", Span::styled(bar, palette.accent())));
    }
    if let Some(lead) = &project.lead_name {
        lines.push(meta("Lead", plain(lead.clone())));
    }
    if let Some(start) = &project.start_date {
        lines.push(meta("Start", plain(start.clone())));
    }
    if let Some(target) = &project.target_date {
        lines.push(meta("Target", plain(target.clone())));
    }
    let (total, done) = issues;
    lines.push(meta("Issues", plain(format!("{total} ({done} done)"))));
    lines.push(Line::styled(rule, palette.rule()));

    for markdown in [project.description.as_deref(), overview.content.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        let blocks = parse_display_markdown(markdown);
        render_rich_blocks(&blocks, width, palette, ascii, &mut lines);
    }

    for (label, values) in [
        (
            "Members:",
            overview
                .members
                .iter()
                .map(|m| m.display_name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        (
            "Labels:",
            overview
                .label_names
                .iter()
                .map(|name| format!("[{name}]"))
                .collect::<Vec<_>>()
                .join(" "),
        ),
    ] {
        if !values.is_empty() {
            lines.extend(
                wrap_plain_text(&format!("{label} {values}"), width)
                    .into_iter()
                    .map(|line| Line::styled(line, palette.primary())),
            );
        }
    }

    let mut builder = SegmentedLineStreamBuilder::new();
    builder.push_segment(DetailSegment::Text, Arc::from(lines));
    if !overview.external_links.is_empty() {
        let mut links = vec![
            Line::default(),
            Line::styled("Links: [Enter]", palette.sub_accent()),
        ];
        links.extend(
            overview
                .external_links
                .iter()
                .map(|link| Line::styled(truncate_width(&link.label, width), palette.link())),
        );
        builder.push_segment(DetailSegment::ProjectLinks, Arc::from(links));
    }

    let mut lines = Vec::new();
    if extras.milestones.is_empty() && extras.updates.is_empty() {
        lines.push(Line::default());
        lines.push(Line::styled(
            "No milestones or updates loaded.",
            palette.muted(),
        ));
        lines.push(Line::styled(
            "Enter: refresh · u: post update",
            palette.muted(),
        ));
    }
    push_milestones(&mut lines, extras, width, palette, ascii);
    push_updates(&mut lines, extras, width, palette, ascii);

    builder.push_segment(DetailSegment::Text, Arc::from(lines));
    builder.build()
}

fn push_milestones(
    lines: &mut Lines,
    extras: &ProjectExtras,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
) {
    if extras.milestones.is_empty() {
        return;
    }
    lines.push(Line::default());
    lines.push(Line::styled(
        format!("Milestones ({})", extras.milestones.len()),
        palette.sub_accent(),
    ));
    for milestone in &extras.milestones {
        let (glyph, style) = match (milestone.progress, ascii) {
            (p, true) if p >= 1.0 => ("x", palette.badge_ok()),
            (p, false) if p >= 1.0 => ("✓", palette.badge_ok()),
            (p, true) if p > 0.0 => ("~", palette.accent()),
            (p, false) if p > 0.0 => ("◐", palette.accent()),
            (_, true) => ("o", palette.muted()),
            (_, false) => ("○", palette.muted()),
        };
        let percent = (milestone.progress.clamp(0.0, 1.0) * 100.0).round() as u32;
        let date = milestone.target_date.as_deref().unwrap_or("");
        let tail = format!("{date} {percent:>3}%");
        let name_width = width.saturating_sub(tail.len() + 4);
        let name = truncate_width(&milestone.name, name_width);
        lines.push(Line::from(vec![
            Span::styled(format!(" {glyph} "), style),
            Span::styled(format!("{name:<name_width$} "), palette.primary()),
            Span::styled(tail, palette.muted()),
        ]));
    }
}

fn push_updates(
    lines: &mut Lines,
    extras: &ProjectExtras,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
) {
    if extras.updates.is_empty() {
        return;
    }
    lines.push(Line::default());
    lines.push(Line::styled(
        format!("Updates ({})  [u: post]", extras.updates.len()),
        palette.sub_accent(),
    ));
    for update in &extras.updates {
        let author = update.user_name.as_deref().unwrap_or("Unknown");
        let date = update.created_at.get(..10).unwrap_or(&update.created_at);
        // The health leads: it is what a narrow pane must not cut off.
        let mut heading = Vec::new();
        if let Some(health) = update.health {
            let style = health_style(Some(health), palette);
            heading.push(Span::styled(health.label(), style));
            heading.push(Span::styled(" · ", palette.muted()));
        }
        heading.push(Span::styled(format!("{author} · {date}"), palette.muted()));
        lines.push(Line::default());
        lines.push(Line::from(heading));
        let mut body = Vec::new();
        let blocks = parse_display_markdown(update.body.trim());
        render_rich_blocks(&blocks, width.saturating_sub(2), palette, ascii, &mut body);
        for mut line in body {
            line.spans.insert(0, Span::raw("  "));
            lines.push(line);
        }
    }
}
