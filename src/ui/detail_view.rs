//! Right Inspector / Reader pane powered by `bitefoundry_html::rich_ast::parse_markdown_to_blocks`,
//! `FrameLruCache`, and `SegmentedLineStream` for O(log S + height) 60fps scrolling.

use std::sync::Arc;

use bitefoundry_html::rich_ast::{parse_markdown_to_blocks, RichBlock, RichSpan};
use bitefoundry_tui_chrome::{
    truncate_width, wrap_plain_text, SegmentedLineStream, SegmentedLineStreamBuilder, ASCII_ICONS,
};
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
        hitmap::{HitTarget, ScrollbarId},
        inbox_view::render_notification_summary,
        list_view::{priority_glyph, state_glyph},
        state::{DetailCacheKey, FocusPane, TuiState},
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

    let Some(detail) = state.selected_issue_detail() else {
        state.detail_max_scroll = 0;
        if state.inbox_active() {
            render_notification_summary(buf, area, state);
            return;
        }
        buf.set_stringn(
            area.x.saturating_add(1),
            area.y.saturating_add(1),
            truncate_width("Select an issue to inspect.", usize::from(area.width - 1)),
            usize::from(area.width - 1),
            state.palette.muted(),
        );
        return;
    };

    let ascii = state.icons == ASCII_ICONS;
    let focused = state.focus == FocusPane::Detail;
    let content_w = area.width.saturating_sub(2).max(8);

    let frame_id = state.detail_cache.bump_frame();
    let cache_key = DetailCacheKey {
        issue_id: detail.issue.id.clone(),
        updated_at: detail.issue.updated_at.clone(),
        comment_count: detail.comments.len(),
        sub_issue_count: detail.sub_issues.len(),
        width: content_w,
        theme_id: state.palette.resolved_id.clone(),
        ascii_icons: ascii,
    };

    let stream = if let Some(cached) = state.detail_cache.get_cloned(&cache_key, frame_id) {
        cached
    } else {
        let built = build_detail_stream(&detail, usize::from(content_w), &state.palette, ascii);
        state
            .detail_cache
            .insert(cache_key, frame_id, built.clone());
        built
    };

    let total_lines = stream.total_lines();
    let view_h = usize::from(area.height);
    let max_scroll = total_lines.saturating_sub(view_h);
    state.detail_max_scroll = max_scroll;
    if state.detail_scroll > max_scroll {
        state.detail_scroll = max_scroll;
    }

    let show_sb = total_lines > view_h && area.width > 4;
    let text_w = if show_sb {
        area.width.saturating_sub(2)
    } else {
        area.width.saturating_sub(1)
    };

    let mut visible_lines: Vec<Line<'static>> = Vec::with_capacity(view_h);
    stream.for_each_visible_line(state.detail_scroll, view_h, |_g, _l, _m, line| {
        visible_lines.push(line.clone());
    });

    let text_area = Rect::new(area.x.saturating_add(1), area.y, text_w, area.height);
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
            ScrollbarStyle::BareHairline,
        );
        state.scrollbar_geoms.insert(ScrollbarId::Detail, geom);
        state
            .hitmap
            .push(sb_rect, HitTarget::Scrollbar(ScrollbarId::Detail));
    }
}

/// Builds a [`SegmentedLineStream`] for an [`IssueDetail`] (also reused by ANSI print output).
#[must_use]
pub fn build_detail_stream(
    detail: &IssueDetail,
    width: usize,
    palette: &LinearPalette,
    ascii: bool,
) -> SegmentedLineStream<Line<'static>, ()> {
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
    if let Some(est) = issue.estimate {
        header_lines.push(meta_line(
            "Estimate",
            &format!("{est} pts"),
            palette.muted(),
            palette,
        ));
    }
    header_lines.push(Line::from(Span::styled(rule_str.clone(), palette.rule())));
    builder.push_segment((), Arc::from(header_lines));

    // Segment 2: Markdown Description parsed via `bitefoundry_html::rich_ast::parse_markdown_to_blocks`
    let mut desc_lines = Vec::new();
    let desc_text = issue
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("_No description provided. Press `e` to edit in $EDITOR._");
    let blocks = parse_markdown_to_blocks(desc_text);
    render_rich_blocks(&blocks, width, palette, ascii, &mut desc_lines);
    builder.push_segment((), Arc::from(desc_lines));

    // Segment 3: Sub-issues
    if !detail.sub_issues.is_empty() {
        let mut sub_lines = Vec::new();
        sub_lines.push(Line::from(""));
        sub_lines.push(Line::from(Span::styled(
            format!("Sub-issues ({})", detail.sub_issues.len()),
            palette.sub_accent(),
        )));
        for sub in &detail.sub_issues {
            let sg = state_glyph(sub.state_type, ascii);
            sub_lines.push(Line::from(vec![
                Span::styled(format!(" {sg} "), palette.state_style(sub.state_type)),
                Span::styled(format!("{} ", sub.identifier), palette.accent()),
                Span::styled(
                    truncate_width(&sub.title, width.saturating_sub(14)),
                    palette.primary(),
                ),
            ]));
        }
        builder.push_segment((), Arc::from(sub_lines));
    }

    // Segment 4: Comments
    let mut cmt_lines = Vec::new();
    cmt_lines.push(Line::from(""));
    cmt_lines.push(Line::from(Span::styled(
        format!("Comments ({})  [m: add comment]", detail.comments.len()),
        palette.sub_accent(),
    )));
    if detail.comments.is_empty() {
        cmt_lines.push(Line::from(Span::styled(
            "  No comments yet.",
            palette.muted(),
        )));
    } else {
        for cmt in &detail.comments {
            let author = cmt.user_name.as_deref().unwrap_or("Unknown");
            let date = cmt.created_at.get(..10).unwrap_or(&cmt.created_at);
            cmt_lines.push(Line::from(vec![
                Span::styled(format!(" {author}"), palette.primary_bold()),
                Span::styled(format!(" · {date}"), palette.muted()),
            ]));
            let c_blocks = parse_markdown_to_blocks(&cmt.body);
            render_rich_blocks(
                &c_blocks,
                width.saturating_sub(2),
                palette,
                ascii,
                &mut cmt_lines,
            );
            cmt_lines.push(Line::from(""));
        }
    }
    builder.push_segment((), Arc::from(cmt_lines));

    builder.build()
}

fn meta_line(label: &str, value: &str, val_style: Style, palette: &LinearPalette) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<10}"), palette.muted()),
        Span::styled(value.to_string(), val_style),
    ])
}

fn render_rich_blocks(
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
                out.push(Line::from(Span::styled(
                    format!("┌─ {tag}"),
                    palette.muted(),
                )));
                for raw in code.lines() {
                    for seg in wrap_plain_text(raw, w.saturating_sub(2).max(4)) {
                        out.push(Line::from(vec![
                            Span::styled("│ ", palette.rule()),
                            Span::styled(seg, palette.code_bg()),
                        ]));
                    }
                }
                out.push(Line::from(Span::styled("└──", palette.muted())));
            }
            RichBlock::BulletList(items) => {
                let bullet = if ascii { "- " } else { "• " };
                for item in items {
                    render_styled_spans(&item.spans, w, bullet, palette.body(), palette, out);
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
                        "[Image: {} — press v to preview]",
                        truncate_width(src, w.saturating_sub(28))
                    ),
                    palette.brand_pill(),
                )));
            }
            RichBlock::AttachmentChip { id, name } => {
                let lbl = name.as_deref().unwrap_or(id.as_str());
                out.push(Line::from(Span::styled(
                    format!(
                        "[Attachment: {}]",
                        truncate_width(lbl, w.saturating_sub(16))
                    ),
                    palette.brand_pill(),
                )));
            }
            RichBlock::Table(table) => {
                let hdr: Vec<String> = table.headers.iter().map(|c| flatten_spans(c)).collect();
                if !hdr.is_empty() {
                    out.push(Line::from(Span::styled(
                        truncate_width(&hdr.join(" | "), w),
                        palette.primary_bold(),
                    )));
                }
                for row in &table.rows {
                    let vals: Vec<String> = row.iter().map(|c| flatten_spans(c)).collect();
                    out.push(Line::from(Span::styled(
                        truncate_width(&vals.join(" | "), w),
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
    let text = flatten_spans(spans);
    let inner_w = width.saturating_sub(prefix.len()).max(4);
    let has_code_or_bold = spans
        .iter()
        .any(|s| s.style.is_code() || s.style.is_bold() || s.style.is_link());
    if !has_code_or_bold || spans.len() <= 1 {
        let style = spans
            .first()
            .map_or(base, |s| map_rich_style(s, base, palette));
        for (i, line) in wrap_plain_text(&text, inner_w).into_iter().enumerate() {
            let pfx = if i == 0 {
                prefix.to_string()
            } else {
                " ".repeat(prefix.len())
            };
            out.push(Line::from(vec![
                Span::styled(pfx, palette.accent()),
                Span::styled(line, style),
            ]));
        }
        return;
    }

    // Inline multi-span rendering for short single-line rich paragraphs; wrap longer lines cleanly.
    let total_len: usize = spans.iter().map(|s| s.text.len()).sum();
    if total_len <= inner_w {
        let mut line_spans = Vec::with_capacity(spans.len() + 1);
        if !prefix.is_empty() {
            line_spans.push(Span::styled(prefix.to_string(), palette.accent()));
        }
        for s in spans {
            line_spans.push(Span::styled(
                s.text.clone(),
                map_rich_style(s, base, palette),
            ));
        }
        out.push(Line::from(line_spans));
    } else {
        for (i, line) in wrap_plain_text(&text, inner_w).into_iter().enumerate() {
            let pfx = if i == 0 {
                prefix.to_string()
            } else {
                " ".repeat(prefix.len())
            };
            out.push(Line::from(vec![
                Span::styled(pfx, palette.accent()),
                Span::styled(line, base),
            ]));
        }
    }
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
