//! Inspector sections below the description: sub-issues, relations, attachments, and
//! threaded comments with their reactions.

use std::sync::Arc;

use bitefoundry_tui_chrome::{truncate_width_ascii, SegmentedLineStreamBuilder};
use ratatui::text::{Line, Span};

use crate::{
    models::{IssueDetail, IssueReaction, LinearComment},
    ui::{
        detail_view::{parse_display_markdown, render_rich_blocks},
        list_view::state_glyph,
        state::DetailSegment,
        theme::LinearPalette,
    },
};

type Lines = Vec<Line<'static>>;

/// `:tada: 2  :+1: 1` for the reactions on the issue itself (`comment_id` `None`) or on
/// one of its comments.
#[must_use]
pub fn reaction_summary(reactions: &[IssueReaction], comment_id: Option<&str>) -> Option<String> {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for reaction in reactions {
        if reaction.comment_id.as_deref() != comment_id {
            continue;
        }
        match counts
            .iter_mut()
            .find(|(emoji, _)| *emoji == reaction.emoji)
        {
            Some((_, count)) => *count += 1,
            None => counts.push((&reaction.emoji, 1)),
        }
    }
    let parts: Vec<String> = counts
        .into_iter()
        // Linear stores shortcodes (`+1`), shown as `:+1:`; anything else is shown as is.
        .map(|(emoji, count)| match emoji.is_ascii() {
            true => format!(":{emoji}: {count}"),
            false => format!("{emoji} {count}"),
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("  "))
}

/// Appends the sub-issue, relation, attachment, and comment sections of `detail`.
pub(super) fn push_extra_segments(
    builder: &mut SegmentedLineStreamBuilder<Line<'static>, DetailSegment>,
    detail: &IssueDetail,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
    documents: &[crate::models::LinearDocument],
) {
    let title_width = width.saturating_sub(14);
    if !detail.sub_issues.is_empty() {
        let mut lines = section(format!("Sub-issues ({})", detail.sub_issues.len()), palette);
        for sub in &detail.sub_issues {
            let glyph = state_glyph(sub.state_type, ascii);
            lines.push(Line::from(vec![
                Span::styled(format!(" {glyph} "), palette.state_style(sub.state_type)),
                Span::styled(format!("{} ", sub.identifier), palette.accent()),
                Span::styled(
                    truncate_width_ascii(&sub.title, title_width, ascii),
                    palette.primary(),
                ),
            ]));
        }
        builder.push_segment(DetailSegment::SubIssues, Arc::from(lines));
    }

    if !detail.relations.is_empty() {
        let mut lines = section(format!("Relations ({})", detail.relations.len()), palette);
        for rel in &detail.relations {
            let label = rel.kind.label();
            let rest = width.saturating_sub(label.len() + rel.other_identifier.len() + 3);
            lines.push(Line::from(vec![
                Span::styled(format!(" {label} "), palette.muted()),
                Span::styled(format!("{} ", rel.other_identifier), palette.accent()),
                Span::styled(
                    truncate_width_ascii(&rel.other_title, rest, ascii),
                    palette.primary(),
                ),
            ]));
        }
        builder.push_segment(DetailSegment::Text, Arc::from(lines));
    }

    if !detail.attachments.is_empty() {
        let heading = format!("Attachments ({})  [A: open]", detail.attachments.len());
        let mut lines = section(heading, palette);
        let arrow = if ascii { ">" } else { "↗" };
        for att in &detail.attachments {
            let badge = |source| format!("[{source}] ");
            let source = att.source_type.as_deref().map(badge).unwrap_or_default();
            let title =
                truncate_width_ascii(&att.title, width.saturating_sub(3 + source.len()), ascii);
            let mut spans = vec![
                Span::styled(format!(" {arrow} "), palette.link()),
                Span::styled(source, palette.muted()),
                Span::styled(title, palette.primary()),
            ];
            if let Some(ref subtitle) = att.subtitle {
                let sep = if ascii { "|" } else { "·" };
                spans.push(Span::styled(format!(" {sep} {subtitle}"), palette.muted()));
            }
            lines.push(Line::from(spans));
        }
        builder.push_segment(DetailSegment::Attachments, Arc::from(lines));
    }
    let mut docs = section("Issue documents".into(), palette);
    for doc in documents {
        if doc.issue_id.as_deref() == Some(&detail.issue.id) {
            let link = format!("{}  {}", doc.title, doc.url);
            let rows = bitefoundry_tui_chrome::wrap_plain_text(&link, width);
            docs.extend(rows.into_iter().map(Line::from));
        }
    }
    if docs.len() > 2 {
        builder.push_segment(DetailSegment::Text, Arc::from(docs));
    }
    let comments = comment_lines(detail, width, palette, ascii);
    builder.push_segment(DetailSegment::Text, Arc::from(comments));
}

/// A blank line followed by a section heading.
fn section(heading: String, palette: &LinearPalette) -> Lines {
    vec![
        Line::from(""),
        Line::from(Span::styled(heading, palette.sub_accent())),
    ]
}

/// Comments as threads: each top-level comment is followed by its replies.
fn comment_lines(
    detail: &IssueDetail,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
) -> Lines {
    let comments = &detail.comments;
    let sep = if ascii { "|" } else { "·" };
    let heading = format!("Comments ({})  [m: add {sep} M: more]", comments.len());
    let mut lines = section(heading, palette);
    if comments.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No comments yet.",
            palette.muted(),
        )));
        return lines;
    }
    // A reply whose thread is not cached is shown on its own rather than dropped.
    let is_reply = |c: &LinearComment| {
        let parent = c.parent_id.as_deref();
        parent.is_some_and(|p| comments.iter().any(|t| t.id == p))
    };
    for top in comments.iter().filter(|c| !is_reply(c)) {
        push_comment(&mut lines, top, detail, false, width, palette, ascii);
        let replies = comments
            .iter()
            .filter(|c| c.parent_id.as_deref() == Some(top.id.as_str()));
        for reply in replies {
            push_comment(&mut lines, reply, detail, true, width, palette, ascii);
        }
    }
    lines
}

fn push_comment(
    lines: &mut Lines,
    comment: &LinearComment,
    detail: &IssueDetail,
    reply: bool,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
) {
    let (marker, indent) = match (reply, ascii) {
        (false, _) => (" ", ""),
        (true, false) => (" ↳ ", "   "),
        (true, true) => (" > ", "   "),
    };
    let author = comment.user_name.as_deref().unwrap_or("Unknown");
    let date = comment.created_at.get(..10).unwrap_or(&comment.created_at);
    let sep = if ascii { "|" } else { "·" };
    let mut heading = vec![
        Span::styled(format!("{marker}{author}"), palette.primary_bold()),
        Span::styled(format!(" {sep} {date}"), palette.muted()),
    ];
    if comment.edited_at.is_some() {
        heading.push(Span::styled(" (edited)", palette.muted()));
    }
    if !reply && comment.resolved_at.is_some() {
        heading.push(Span::styled(" [Resolved]", palette.sub_accent()));
    }
    lines.push(Line::from(heading));

    let mut body = Vec::new();
    let blocks = parse_display_markdown(&comment.body);
    let body_width = width.saturating_sub(2 + indent.len());
    render_rich_blocks(&blocks, body_width, palette, ascii, &mut body);
    if let Some(summary) = reaction_summary(&detail.reactions, Some(&comment.id)) {
        body.push(Line::from(Span::styled(summary, palette.sub_accent())));
    }
    for mut line in body {
        if reply {
            line.spans.insert(0, Span::raw(indent));
        }
        lines.push(line);
    }
    lines.push(Line::from(""));
}
