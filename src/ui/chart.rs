//! Compact scope and completion histories, plotted against the same scale.

use ratatui::text::{Line, Span};

use super::{projects_view::progress_bar, theme::LinearPalette};

pub fn scope_progress_lines(
    scope: &[f64],
    completed: &[f64],
    progress: f64,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
) -> Vec<Line<'static>> {
    let graph_width = width.saturating_sub(8);
    let max = scope.iter().chain(completed).copied().fold(0.0, f64::max);
    let row = |label, history: &[f64], style| {
        Line::from(vec![
            Span::styled(label, palette.muted()),
            Span::styled(sparkline(history, max, graph_width, ascii), style),
        ])
    };
    vec![
        row(" Scope  ", scope, palette.primary_bold()),
        row(" Done   ", completed, palette.accent()),
        Line::styled(
            progress_bar(progress, width.saturating_sub(5).min(16), ascii),
            palette.accent(),
        ),
    ]
}

fn sparkline(history: &[f64], max: f64, width: usize, ascii: bool) -> String {
    let glyphs = if ascii {
        "._-=+*#"
    } else {
        "▁▂▃▄▅▆▇█"
    };
    let glyphs: Vec<_> = glyphs.chars().collect();
    let samples = history.len().min(width);
    (0..samples)
        .map(|i| {
            let last = history.len() - 1;
            let from_end = (samples - i - 1) * last / (samples - 1).max(1);
            let index = last - from_end;
            let ratio = if max > 0.0 {
                (history[index] / max).clamp(0.0, 1.0)
            } else {
                0.0
            };
            glyphs[(ratio * (glyphs.len() - 1) as f64).round() as usize]
        })
        .collect()
}
