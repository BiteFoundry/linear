//! Right Inspector / Reader pane powered by `bitefoundry_html::rich_ast::parse_markdown_to_blocks`,
//! `FrameLruCache`, and `SegmentedLineStream` for O(log S + height) 60fps scrolling.

use std::sync::Arc;

use bitefoundry_html::{
    layout::{wrap_styled_spans, WrapPrefix},
    pulldown_cmark::{Event, Options, Parser, Tag},
    rich_ast::{parse_markdown_to_blocks, RichBlock, RichSpan},
};
use bitefoundry_tui_chrome::{truncate_width_ascii, wrap_plain_text, SegmentedLineStreamBuilder};
use bitefoundry_tui_mouse::{render_scrollbar, ScrollbarGeom, ScrollbarStyle};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

use crate::{
    models::{priority_label, IssueDetail},
    ui::{
        detail_extras::{push_extra_segments, reaction_summary},
        docs_view::selected_document_inspector,
        hitmap::{HitTarget, ScrollbarId},
        inbox_view::render_notification_summary,
        initiatives_view::selected_initiative_inspector,
        list_view::{priority_glyph, state_glyph},
        projects_view::selected_project_inspector,
        state::{DetailCacheKey, DetailSegment, DetailStream, FocusPane, TuiState},
        state_catalog::Catalog,
        theme::LinearPalette,
    },
};

/// Renders the Right Inspector / Reader pane into `area`.
pub fn render_detail_view(buf: &mut Buffer, area: Rect, state: &mut TuiState) {
    state.detail_rect = Some(area);
    if area.width < 12 || area.height < 3 {
        return;
    }
    state.hitmap.push(area, HitTarget::DetailPane);

    let ascii = state.icons.is_ascii();
    let focused = state.focus == FocusPane::Detail;
    let content_w = area.width.saturating_sub(2).max(8);
    let Some(stream) = inspector_stream(state, content_w, ascii) else {
        state.detail_max_scroll = 0;
        if state.inbox_active() {
            render_notification_summary(buf, area, state);
            return;
        }
        let empty = if state.issue_list_active() {
            "Select an issue to inspect."
        } else {
            "Nothing selected."
        };
        buf.set_stringn(
            area.x.saturating_add(1),
            area.y.saturating_add(1),
            truncate_width_ascii(empty, usize::from(area.width - 1), ascii),
            usize::from(area.width - 1),
            state.palette.muted(),
        );
        return;
    };

    let total_lines = stream.total_lines();
    let view_h = usize::from(area.height);
    let max_scroll = total_lines.saturating_sub(view_h);
    state.detail_max_scroll = max_scroll;
    if state.activity.jump
        && stream
            .segments()
            .last()
            .is_some_and(|(segment, _)| *segment == DetailSegment::Activity)
    {
        state.activity.jump = false;
        state.detail_scroll = stream
            .prefix_sums()
            .iter()
            .rev()
            .nth(1)
            .copied()
            .unwrap_or(0);
    }
    if state.detail_scroll > max_scroll {
        state.detail_scroll = max_scroll;
    }

    let show_sb = total_lines > view_h && area.width > 4;
    let text_w = if show_sb {
        area.width.saturating_sub(2)
    } else {
        area.width.saturating_sub(1)
    };

    // Sub-issue and attachment rows are clickable; each follows a blank line and a heading.
    let scroll = state.detail_scroll;
    let mut row_hits: Vec<(u16, HitTarget)> = Vec::new();
    let mut visible_lines: Vec<Line<'static>> = Vec::with_capacity(view_h);
    stream.for_each_visible_line(scroll, view_h, |global, local, segment, line| {
        visible_lines.push(line.clone());
        let target = match (segment, local.checked_sub(2)) {
            (DetailSegment::SubIssues, Some(idx)) => HitTarget::DetailSubIssue(idx),
            (DetailSegment::Attachments, Some(idx)) => HitTarget::DetailAttachment(idx),
            (DetailSegment::ProjectLinks, Some(idx)) => HitTarget::DetailProjectLink(idx),
            _ => return,
        };
        row_hits.push(((global - scroll) as u16, target));
    });

    let text_area = Rect::new(area.x.saturating_add(1), area.y, text_w, area.height);
    for (row, target) in row_hits {
        let row_rect = Rect::new(text_area.x, area.y.saturating_add(row), text_w, 1);
        state.hitmap.push(row_rect, target);
    }
    let para = Paragraph::new(visible_lines).style(if focused {
        state.palette.primary()
    } else {
        state.palette.body()
    });
    para.render(text_area, buf);

    if show_sb {
        let sb_rect = Rect::new(area.right().saturating_sub(1), area.y, 1, area.height);
        let geom = ScrollbarGeom::new(sb_rect, total_lines, view_h, state.detail_scroll);
        let thumb = if state.scrollbar_drag.active_id() == Some(ScrollbarId::Detail) {
            state.palette.accent()
        } else {
            state.palette.muted()
        };
        render_scrollbar(
            buf,
            geom,
            thumb,
            state.palette.rule(),
            if ascii {
                ScrollbarStyle::BareAscii
            } else {
                ScrollbarStyle::BareHairline
            },
        );
        state.scrollbar_geoms.insert(ScrollbarId::Detail, geom);
    }
}

/// The lines the inspector shows: the selected row of the open catalog, or else the selected
/// issue. Built once per cache key.
fn inspector_stream(state: &mut TuiState, width: u16, ascii: bool) -> Option<DetailStream> {
    match state.active_catalog() {
        Some(Catalog::Projects) => {
            let (key, build) = selected_project_inspector(state, width, ascii)?;
            return Some(cached_stream(state, key, build));
        }
        Some(Catalog::Documents) => {
            let (key, build) = selected_document_inspector(state, width, ascii)?;
            return Some(cached_stream(state, key, build));
        }
        Some(Catalog::Initiatives) => {
            let (key, build) = selected_initiative_inspector(state, width, ascii)?;
            return Some(cached_stream(state, key, build));
        }
        None => {}
    }
    // The list or board drawn before this pane already picked the issue.
    let id = match state.frame_selected.clone() {
        Some(id) => id,
        None => state.selected_issue()?.id,
    };
    let pos = state.issues.iter().position(|i| i.id == id)?;
    let extras = state.extras_by_issue.get(&id);
    let key = DetailCacheKey {
        updated_at: state.issues[pos].updated_at.clone(),
        comment_count: state.comments_by_issue.get(&id).map_or(0, Vec::len),
        sub_issue_count: state.child_issues(&id).count(),
        extras_count: extras.map_or((0, 0, 0), |e| {
            (e.relations.len(), e.attachments.len(), e.reactions.len())
        }),
        issue_id: id,
        width,
        theme_id: state.palette.resolved_id.clone(),
        ascii_icons: ascii,
    };
    Some(cached_stream(state, key, |state| {
        let detail = state.issue_detail(state.issues[pos].clone());
        let estimate = state.issue_estimate_label(&detail.issue);
        let activity = (state.activity.open.as_ref() == Some(&detail.issue.id)).then(|| {
            state
                .activity
                .entries
                .get(&detail.issue.id)
                .map(Vec::as_slice)
        });
        build_issue_stream(
            &detail,
            usize::from(width),
            &state.palette,
            ascii,
            estimate.as_deref(),
            activity,
            &state.documents,
        )
    }))
}

fn cached_stream(
    state: &mut TuiState,
    key: DetailCacheKey,
    build: impl FnOnce(&TuiState) -> DetailStream,
) -> DetailStream {
    let frame_id = state.detail_cache.bump_frame();
    if let Some(cached) = state.detail_cache.get_cloned(&key, frame_id) {
        return cached;
    }
    let built = build(state);
    state.detail_cache.insert(key, frame_id, built.clone());
    built
}

/// Builds the inspector lines for an [`IssueDetail`] (also reused by ANSI print output).
#[must_use]
pub fn build_detail_stream(
    detail: &IssueDetail,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
    estimate: Option<&str>,
) -> DetailStream {
    build_issue_stream(detail, width, palette, ascii, estimate, None, &[])
}

fn build_issue_stream(
    detail: &IssueDetail,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
    estimate: Option<&str>,
    activity: Option<Option<&[crate::models::IssueHistoryEntry]>>,
    documents: &[crate::models::LinearDocument],
) -> DetailStream {
    let mut builder = SegmentedLineStreamBuilder::new();
    let issue = &detail.issue;
    let rule_str = if ascii { "-" } else { "─" }.repeat(width.min(56));

    // Segment 1: Header + Metadata Properties
    let mut header_lines = Vec::new();
    header_lines.push(Line::from(vec![
        Span::styled(
            format!("{} ", state_glyph(issue.state_type, ascii)),
            palette.state_style(issue.state_type),
        ),
        Span::styled(issue.identifier.clone(), palette.accent()),
        Span::styled(format!("  [{}]", issue.team_key), palette.muted()),
    ]));
    for wrapped in wrap_plain_text(&issue.title, width) {
        header_lines.push(Line::from(Span::styled(wrapped, palette.primary_bold())));
    }
    header_lines.push(Line::from(Span::styled(rule_str.clone(), palette.rule())));

    if !detail.truncated_collections.is_empty() {
        let notice = format!(
            "Truncated collections: {}",
            detail.truncated_collections.join(", ")
        );
        for line in wrap_plain_text(&notice, width) {
            header_lines.push(Line::styled(line, palette.badge_warn()));
        }
    }
    let p_glyph = priority_glyph(issue.priority, ascii);
    header_lines.push(meta_line(
        "Status",
        &issue.state_name,
        palette.state_style(issue.state_type),
        palette,
    ));
    header_lines.push(meta_line(
        "Priority",
        &format!("{p_glyph} {}", priority_label(issue.priority)),
        palette.priority_style(issue.priority),
        palette,
    ));
    header_lines.push(meta_line(
        "Assignee",
        issue.assignee_name.as_deref().unwrap_or("Unassigned"),
        palette.primary(),
        palette,
    ));
    if let Some(ref cyc) = issue.cycle_name {
        header_lines.push(meta_line("Cycle", cyc, palette.sub_accent(), palette));
    }
    if let Some(ref proj) = issue.project_name {
        header_lines.push(meta_line("Project", proj, palette.primary(), palette));
    }
    if !issue.label_names.is_empty() {
        let joined = issue
            .label_names
            .iter()
            .map(|l| format!("#{l}"))
            .collect::<Vec<_>>()
            .join("  ");
        header_lines.push(meta_line("Labels", &joined, palette.brand_pill(), palette));
    }
    if let Some(estimate) = estimate {
        header_lines.push(meta_line("Estimate", estimate, palette.muted(), palette));
    }
    if let Some(milestone) = &issue.project_milestone_name {
        header_lines.push(meta_line(
            "Milestone",
            milestone,
            palette.primary(),
            palette,
        ));
    }
    if !issue.subscriber_names.is_empty() {
        header_lines.push(Line::from(vec![
            Span::styled("Subscribers: ", palette.muted()),
            Span::styled(issue.subscriber_names.join(", "), palette.primary()),
        ]));
    }
    if let Some(deadline) = issue
        .sla_breaches_at
        .as_ref()
        .filter(|_| issue.canceled_at.is_none())
    {
        header_lines.push(meta_line(
            "SLA deadline",
            deadline,
            palette.primary(),
            palette,
        ));
    }
    if let Some(ref due) = issue.due_date {
        header_lines.push(meta_line("Due", due, palette.primary(), palette));
    }
    if let Some(ref parent) = issue.parent_identifier {
        header_lines.push(meta_line("Parent", parent, palette.accent(), palette));
    }
    if let Some(reactions) = reaction_summary(&detail.reactions, None) {
        header_lines.push(meta_line(
            "Reactions",
            &reactions,
            palette.sub_accent(),
            palette,
        ));
    }
    header_lines.push(Line::from(Span::styled(rule_str.clone(), palette.rule())));
    builder.push_segment(DetailSegment::Text, Arc::from(header_lines));

    // Segment 2: Markdown Description parsed via `bitefoundry_html::rich_ast::parse_markdown_to_blocks`
    let mut desc_lines = Vec::new();
    let desc_text = issue
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("_No description provided. Press `e` to edit in $EDITOR._");
    let blocks = parse_display_markdown(desc_text);
    render_rich_blocks(&blocks, width, palette, ascii, &mut desc_lines);
    if first_image_url(desc_text).is_some() {
        desc_lines.push(Line::from(Span::styled(
            "v: open first image in browser",
            palette.muted(),
        )));
    }
    builder.push_segment(DetailSegment::Text, Arc::from(desc_lines));

    push_extra_segments(&mut builder, detail, width, palette, ascii, documents);
    if let Some(history) = activity {
        let lines = super::state_detail_v03::activity_lines(history, width, palette);
        builder.push_segment(DetailSegment::Activity, Arc::from(lines));
    }
    builder.build()
}

fn meta_line(label: &str, value: &str, val_style: Style, palette: &LinearPalette) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<10}"), palette.muted()),
        Span::styled(value.to_string(), val_style),
    ])
}

pub(super) fn first_image_url(description: &str) -> Option<String> {
    Parser::new(description).find_map(|event| match event {
        Event::Start(Tag::Image { dest_url, .. })
            if bitefoundry_runtime::is_http_url(&dest_url) =>
        {
            Some(dest_url.into_string())
        }
        _ => None,
    })
}

pub(super) fn parse_display_markdown(input: &str) -> Vec<RichBlock> {
    if !input.contains("![]") {
        return parse_markdown_to_blocks(input);
    }
    // Match the rich parser's recovery from an unclosed HTML comment without shifting offsets.
    let masked = input.replace("<!--", "xxxx");
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_GFM;
    let mut labeled = String::new();
    let mut cursor = 0;
    for (event, range) in Parser::new_ext(&masked, options).into_offset_iter() {
        if let Event::Start(Tag::Image { dest_url, .. }) = event {
            if !input[range.start..].starts_with("![]") {
                continue;
            }
            let alt_start = range.start + 2;
            let url = url::Url::parse(&dest_url).ok();
            let label = url
                .as_ref()
                .and_then(|url| url.path_segments()?.next_back())
                .filter(|name| !name.is_empty())
                .unwrap_or(&dest_url);
            labeled.push_str(&input[cursor..alt_start]);
            labeled.push_str(r"\[image: ");
            for ch in label.chars() {
                if ch.is_ascii_punctuation() {
                    labeled.push('\\');
                }
                labeled.push(ch);
            }
            labeled.push_str(r"\]");
            cursor = alt_start;
        }
    }
    labeled.push_str(&input[cursor..]);
    parse_markdown_to_blocks(&labeled)
}

pub(super) fn render_rich_blocks(
    blocks: &[RichBlock],
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
    out: &mut Vec<Line<'static>>,
) {
    let w = width.max(8);
    for (idx, block) in blocks.iter().enumerate() {
        match block {
            RichBlock::Heading { level, spans } => {
                let text = flatten_spans(spans);
                let style = if *level <= 2 {
                    palette.accent()
                } else {
                    palette.sub_accent()
                };
                for line in wrap_plain_text(&text, w) {
                    out.push(Line::from(Span::styled(line, style)));
                }
            }
            RichBlock::Paragraph(spans) => {
                render_styled_spans(spans, w, "", palette.body(), palette, out);
            }
            RichBlock::Quote(spans) => {
                let pfx = if ascii { "| " } else { "▎ " };
                render_styled_spans(spans, w, pfx, palette.muted(), palette, out);
            }
            RichBlock::CodeBlock { lang, code } => {
                let tag = lang.as_deref().unwrap_or("code");
                let (top, side, bottom) = if ascii {
                    ("+-", "| ", "+--")
                } else {
                    ("┌─", "│ ", "└──")
                };
                out.push(Line::from(Span::styled(
                    format!("{top} {tag}"),
                    palette.muted(),
                )));
                for raw in code.lines() {
                    for seg in wrap_plain_text(raw, w.saturating_sub(2).max(4)) {
                        out.push(Line::from(vec![
                            Span::styled(side, palette.rule()),
                            Span::styled(seg, palette.code_bg()),
                        ]));
                    }
                }
                out.push(Line::from(Span::styled(bottom, palette.muted())));
            }
            RichBlock::BulletList(items) => {
                let bullet = if ascii { "- " } else { "• " };
                for item in items {
                    let marker = match item.checked {
                        Some(true) => "[x] ",
                        Some(false) => "[ ] ",
                        None => bullet,
                    };
                    let prefix = format!("{}{marker}", "  ".repeat(usize::from(item.depth)));
                    render_styled_spans(&item.spans, w, &prefix, palette.body(), palette, out);
                }
            }
            RichBlock::OrderedList { start, items } => {
                for (i, item) in items.iter().enumerate() {
                    let pfx = format!("{}. ", start.saturating_add(i as u64));
                    render_styled_spans(&item.spans, w, &pfx, palette.body(), palette, out);
                }
            }
            RichBlock::Divider => {
                let ch = if ascii { "-" } else { "─" };
                out.push(Line::from(Span::styled(
                    ch.repeat(w.min(48)),
                    palette.rule(),
                )));
            }
            RichBlock::InlineImageChip { src, .. } => {
                out.push(Line::from(Span::styled(
                    format!(
                        "[Image: {}]",
                        truncate_width_ascii(src, w.saturating_sub(9), ascii)
                    ),
                    palette.brand_pill(),
                )));
            }
            RichBlock::AttachmentChip { id, name } => {
                let lbl = name.as_deref().unwrap_or(id.as_str());
                out.push(Line::from(Span::styled(
                    format!(
                        "[Attachment: {}]",
                        truncate_width_ascii(lbl, w.saturating_sub(16), ascii)
                    ),
                    palette.brand_pill(),
                )));
            }
            RichBlock::Table(table) => {
                let hdr: Vec<String> = table.headers.iter().map(|c| flatten_spans(c)).collect();
                if !hdr.is_empty() {
                    out.push(Line::from(Span::styled(
                        truncate_width_ascii(&hdr.join(" | "), w, ascii),
                        palette.primary_bold(),
                    )));
                }
                for row in &table.rows {
                    let vals: Vec<String> = row.iter().map(|c| flatten_spans(c)).collect();
                    out.push(Line::from(Span::styled(
                        truncate_width_ascii(&vals.join(" | "), w, ascii),
                        palette.body(),
                    )));
                }
            }
            RichBlock::Custom(()) => {}
        }
        if idx + 1 < blocks.len() {
            out.push(Line::from(""));
        }
    }
}

fn render_styled_spans(
    spans: &[RichSpan],
    width: usize,
    prefix: &str,
    base: Style,
    palette: &LinearPalette,
    out: &mut Vec<Line<'static>>,
) {
    let styled: Vec<_> = spans
        .iter()
        .map(|s| Span::styled(s.text.clone(), map_rich_style(s, base, palette)))
        .collect();
    let first = &[Span::styled(prefix.to_owned(), palette.accent())];
    let cont = &[Span::raw(" ".repeat(first[0].width()))];
    let prefix = WrapPrefix { first, cont };
    out.extend(wrap_styled_spans(&styled, width, prefix));
}

fn map_rich_style(span: &RichSpan, base: Style, palette: &LinearPalette) -> Style {
    if span.style.is_code() {
        return palette.code_bg();
    }
    if span.style.is_link() {
        return palette.link();
    }
    let mut st = base;
    if span.style.is_bold() {
        st = palette.primary_bold();
    }
    if span.style.is_italic() {
        st = st.add_modifier(Modifier::ITALIC);
    }
    if span.style.is_strike() {
        st = st.add_modifier(Modifier::CROSSED_OUT);
    }
    st
}

fn flatten_spans(spans: &[RichSpan]) -> String {
    let mut out = String::new();
    for s in spans {
        out.push_str(&s.text);
    }
    out
}

#[cfg(test)]
mod wrap_tests {
    use super::*;

    #[test]
    fn wrapped_rich_text_keeps_cjk_styles_and_hanging_indent() {
        let palette = TuiState::new_demo("linear-dark", false, false).palette;
        for (marker, prefix) in [("> ", "▎ "), ("- ", "• ")] {
            let blocks = parse_display_markdown(&format!(
                "{marker}**한글 굵게**, [링크](https://example.com), `code` *italic*"
            ));
            let mut lines = Vec::new();
            render_rich_blocks(&blocks, 20, &palette, false, &mut lines);
            assert!(lines.len() >= 2);
            assert!(lines.iter().all(|l| l.width() <= 20));
            assert!(lines[0].to_string().starts_with(prefix));
            assert!(lines[1].to_string().starts_with("  "));
            let spans: Vec<_> = lines.iter().flat_map(|l| &l.spans).collect();
            for (text, style) in [
                ("한글", palette.primary_bold()),
                ("링크", palette.link()),
                ("code", palette.code_bg()),
            ] {
                assert!(
                    spans
                        .iter()
                        .any(|s| s.content.contains(text) && s.style == style),
                    "{text}: {lines:?}"
                );
            }
            assert!(spans
                .iter()
                .any(|s| s.content.contains("italic")
                    && s.style.add_modifier.contains(Modifier::ITALIC)));
        }
    }
}
