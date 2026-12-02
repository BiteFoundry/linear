//! Custom CJK-safe input modals: `c` Create Issue modal, `m` Comment composer modal, and
//! the one-line property prompt.

use bitefoundry_tui_chrome::{
    centered_modal_rect, clear_box_area, truncate_width, wrap_plain_text,
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::Span,
    widgets::{Block, BorderType, Borders, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{
    models::priority_label,
    ui::{
        hitmap::HitTarget,
        state::{
            CommentModal, CommentTarget, CreateField, CreateIssueModal, PromptKind, PromptModal,
            TuiState,
        },
        state_search::{SearchStatus, ServerSearch},
    },
};

pub(crate) fn render_server_search(
    buf: &mut Buffer,
    rect: Rect,
    state: &TuiState,
    server: &ServerSearch,
) {
    let mut lines = Vec::new();
    let mut selected_y = 0;
    let palette = &state.palette;
    let message = match &server.status {
        SearchStatus::Editing => " Press Enter to search Linear",
        SearchStatus::Loading(_) => " Searching Linear…",
        SearchStatus::Ready(results) => {
            let mut last_kind = None;
            for (row, hit) in results.iter().enumerate() {
                let (kind, label) = hit.display();
                let line = if server.grouped() {
                    if last_kind != Some(kind) {
                        lines.push((format!(" {kind}s"), palette.primary_bold()));
                        last_kind = Some(kind);
                    }
                    format!("   {label}")
                } else {
                    format!("  {kind:<12} {label}")
                };
                let style = if row == server.selected {
                    selected_y = lines.len();
                    palette.selected()
                } else {
                    palette.canvas()
                };
                lines.push((line, style));
            }
            " No matches found"
        }
    };
    if lines.is_empty() {
        lines.push((message.to_string(), palette.muted()));
    }
    let width = usize::from(rect.width);
    let height = usize::from(rect.height);
    let first = selected_y.saturating_add(1).saturating_sub(height);
    for (offset, (line, style)) in lines.into_iter().skip(first).take(height).enumerate() {
        buf.set_stringn(
            rect.x,
            rect.y + offset as u16,
            truncate_width(&line, width),
            width,
            style,
        );
    }
}

/// Renders the `c` Create Issue modal (team, title, priority, description).
pub fn render_create_issue_modal(
    buf: &mut Buffer,
    area: Rect,
    modal: &CreateIssueModal,
    state: &mut TuiState,
) {
    let rect = centered_modal_rect(area, 68, 17);
    if rect.width < 20 || rect.height < 10 {
        return;
    }
    clear_box_area(buf, rect);
    state.hitmap.push(rect, HitTarget::OverlayBody(rect));

    let p = &state.palette;
    let surface = p.modal_surface();
    let block = Block::default()
        .title(Span::styled(" New Linear Issue (c) ", p.primary_bold()))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(p.rule_focused())
        .style(surface);
    let inner = block.inner(rect);
    block.render(rect, buf);
    if inner.width < 10 || inner.height < 7 {
        return;
    }

    let w = usize::from(inner.width);
    let mut y = inner.y;

    // Team selector row
    let team_label = modal
        .teams
        .get(modal.team_idx)
        .map(|(k, n)| format!("{k} — {n}"))
        .unwrap_or_else(|| "ENG".to_string());
    let team_focus = modal.field == CreateField::Team;
    let team_line = format!(
        " Team:     {}  {}",
        team_label,
        if team_focus { "[←/→ switch]" } else { "" }
    );
    buf.set_stringn(
        inner.x,
        y,
        truncate_width(&team_line, w),
        w,
        if team_focus {
            p.selected()
        } else {
            p.primary()
        },
    );
    y = y.saturating_add(1);

    render_template_field(buf, inner, y, modal, state);
    y = y.saturating_add(1);

    // Priority selector row
    let prio_focus = modal.field == CreateField::Priority;
    let priority = modal.priority;
    let label = priority_label(priority);
    let prio_hint = if prio_focus {
        "  [←/→ or 0..4]"
    } else {
        ""
    };
    let prio_line = if priority == 0 {
        format!(" Priority: {label}{prio_hint}")
    } else {
        format!(" Priority: P{priority} ({label}){prio_hint}")
    };
    buf.set_stringn(
        inner.x,
        y,
        truncate_width(&prio_line, w),
        w,
        if prio_focus {
            p.selected()
        } else {
            p.priority_style(modal.priority)
        },
    );
    y = y.saturating_add(2);

    // Title input row
    let title_focus = modal.field == CreateField::Title;
    let title_hdr = if title_focus {
        "▸ Title:"
    } else {
        "  Title:"
    };
    buf.set_stringn(
        inner.x,
        y,
        title_hdr,
        w,
        if title_focus { p.accent() } else { p.muted() },
    );
    y = y.saturating_add(1);
    let title_val = if modal.title.is_empty() && !title_focus {
        "  (required)".to_string()
    } else if title_focus {
        format!("  {}", tail_width(&format!("{}▏", modal.title), w - 2))
    } else {
        format!("  {}", modal.title)
    };
    buf.set_stringn(
        inner.x,
        y,
        truncate_width(&title_val, w),
        w,
        if title_focus {
            p.selected()
        } else if modal.title.is_empty() {
            p.muted()
        } else {
            p.primary()
        },
    );
    y = y.saturating_add(2);

    if let Some(labels) = &modal.labels {
        let names = labels
            .iter()
            .map(|id| {
                state
                    .labels
                    .iter()
                    .find(|label| label.id == *id)
                    .map_or(id.as_str(), |label| label.name.as_str())
            })
            .collect::<Vec<_>>()
            .join(", ");
        buf.set_stringn(inner.x, y, format!(" Labels:   {names}"), w, p.muted());
        y = y.saturating_add(1);
    }
    let footer = if modal.field == CreateField::Description {
        "Enter New line · Ctrl+S Create · Tab Next · ^U Clear · Esc Close"
    } else {
        "Enter/Ctrl+S Create · Tab Next Field · ^U Clear · Esc Close"
    };
    let footer_y = render_multiline_footer(buf, inner, footer, p.muted());
    render_create_description(buf, inner, y, footer_y, modal, p);
}

fn render_template_field(
    buf: &mut Buffer,
    inner: Rect,
    y: u16,
    modal: &CreateIssueModal,
    state: &TuiState,
) {
    let selected = state
        .templates
        .iter()
        .find(|t| Some(&t.id) == modal.template_id.as_ref());
    let name = selected.map_or("None", |t| &t.name);
    let focused = modal.field == CreateField::Template;
    let hint = if focused { "  [←/→ switch]" } else { "" };
    let p = &state.palette;
    buf.set_stringn(
        inner.x,
        y,
        format!(" Template: {name}{hint}"),
        usize::from(inner.width),
        if focused { p.selected() } else { p.primary() },
    );
}

fn render_create_description(
    buf: &mut Buffer,
    inner: Rect,
    mut y: u16,
    footer_y: u16,
    modal: &CreateIssueModal,
    p: &crate::ui::theme::LinearPalette,
) {
    let w = usize::from(inner.width);
    let desc_focus = modal.field == CreateField::Description;
    let desc_hdr = if desc_focus {
        "▸ Description (Markdown):"
    } else {
        "  Description (Markdown):"
    };
    if y < footer_y {
        buf.set_stringn(
            inner.x,
            y,
            desc_hdr,
            w,
            if desc_focus { p.accent() } else { p.muted() },
        );
        y = y.saturating_add(1);
    }

    let desc_display = if modal.description.is_empty() {
        if desc_focus {
            "▏".to_string()
        } else {
            "(optional)".to_string()
        }
    } else if desc_focus {
        format!("{}▏", modal.description)
    } else {
        modal.description.clone()
    };
    let desc_style = if desc_focus { p.primary() } else { p.muted() };
    let lines = wrap_plain_text(&desc_display, w - 2);
    let rows = usize::from(footer_y.saturating_sub(y));
    for line in lines.iter().skip(lines.len().saturating_sub(rows)) {
        buf.set_stringn(
            inner.x.saturating_add(2),
            y,
            line,
            w.saturating_sub(2),
            desc_style,
        );
        y = y.saturating_add(1);
    }
}

/// Renders the `m` Comment composer modal.
pub fn render_comment_modal(
    buf: &mut Buffer,
    area: Rect,
    modal: &CommentModal,
    state: &mut TuiState,
) {
    let rect = centered_modal_rect(area, 64, 12);
    if rect.width < 20 || rect.height < 7 {
        return;
    }
    clear_box_area(buf, rect);
    state.hitmap.push(rect, HitTarget::OverlayBody(rect));

    let p = &state.palette;
    let surface = p.modal_surface();
    let (title, submit) = match modal.target {
        CommentTarget::New => ("Comment", "Post Comment"),
        CommentTarget::Reply(_) => ("Reply", "Post Reply"),
        CommentTarget::Edit(_) => ("Edit comment", "Save"),
        CommentTarget::EditProjectUpdate { .. } => ("Edit update", "Save"),
        CommentTarget::ProjectUpdate(_) => ("Update", "Post Update"),
    };
    let title = format!(" {title} on {} ", modal.identifier);
    let block = Block::default()
        .title(Span::styled(title, p.primary_bold()))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(p.rule_focused())
        .style(surface);
    let inner = block.inner(rect);
    block.render(rect, buf);
    if inner.width < 8 || inner.height < 4 {
        return;
    }

    let w = usize::from(inner.width);
    buf.set_stringn(
        inner.x.saturating_add(1),
        inner.y,
        truncate_width(&modal.title, w.saturating_sub(1)),
        w.saturating_sub(1),
        p.muted(),
    );

    let mentions = modal
        .mention_selection
        .map(|row| (row, modal.mention_candidates(&state.users)));
    let popup_rows = mentions
        .as_ref()
        .map_or(0, |(_, users)| users.len().clamp(1, 4));
    let footer = if mentions.is_some() {
        "↑/↓ Select · Tab/Enter Mention · Esc Dismiss".into()
    } else {
        format!("Enter New line · Ctrl+S {submit} · ^U Clear · Esc Close")
    };
    let footer_y = render_multiline_footer(buf, inner, &footer, p.muted());
    let body_display = format!("{}▏", modal.body);
    let mut y = inner.y.saturating_add(2);
    let body_end = footer_y.saturating_sub(popup_rows as u16).max(y);
    let lines = wrap_plain_text(&body_display, w - 2);
    let rows = usize::from(body_end - y);
    for line in lines.iter().skip(lines.len().saturating_sub(rows)) {
        buf.set_stringn(
            inner.x.saturating_add(1),
            y,
            line,
            w.saturating_sub(2),
            p.primary(),
        );
        y = y.saturating_add(1);
    }

    if let Some((row, users)) = mentions {
        render_mentions(buf, inner, body_end, footer_y, row, &users, p);
    }
}

fn render_mentions(
    buf: &mut Buffer,
    inner: Rect,
    y: u16,
    footer_y: u16,
    selected: usize,
    users: &[&crate::models::LinearUser],
    p: &crate::ui::theme::LinearPalette,
) {
    if y >= footer_y {
        return;
    }
    let x = inner.x + 1;
    let width = usize::from(inner.width.saturating_sub(2));
    if users.is_empty() {
        buf.set_stringn(x, y, "No matching users", width, p.muted());
        return;
    }
    let rows = usize::from(footer_y - y);
    let start = selected.saturating_add(1).saturating_sub(rows);
    for (line, user) in users.iter().skip(start).take(rows).enumerate() {
        let style = if line + start == selected {
            p.selected()
        } else {
            p.sub_accent()
        };
        buf.set_stringn(
            x,
            y + line as u16,
            format!("@{}", user.display_name),
            width,
            style,
        );
    }
}

/// Renders a one-line issue prompt.
pub fn render_prompt_modal(
    buf: &mut Buffer,
    area: Rect,
    modal: &PromptModal,
    state: &mut TuiState,
) {
    let rect = centered_modal_rect(area, 60, 7);
    if rect.width < 20 || rect.height < 7 {
        return;
    }
    clear_box_area(buf, rect);
    state.hitmap.push(rect, HitTarget::OverlayBody(rect));

    let (title, hint) = match modal.kind {
        PromptKind::DueDate => ("Due date".to_string(), "YYYY-MM-DD, or empty to clear"),
        PromptKind::Reminder => (
            "Schedule reminder".to_string(),
            "YYYY-MM-DD HH:MM or ISO 8601",
        ),
        PromptKind::ViewName => ("Save view".to_string(), "Name of the saved view"),
        PromptKind::RestoreCatalog(catalog) => (
            format!(
                "Restore {}",
                catalog.title().trim_end_matches('s').to_lowercase()
            ),
            "Name or ID",
        ),
        PromptKind::RestoreIssue => ("Restore issue".to_string(), "Issue identifier or ID"),
        PromptKind::AttachFile => ("Attach file from disk".to_string(), "Local file path"),
        PromptKind::AttachUrl => ("Link URL".to_string(), "https://example.com"),
        PromptKind::SubIssue => ("New sub-issue".to_string(), "Title of the sub-issue"),
        PromptKind::Relate(kind) => (kind.label().to_string(), "Issue identifier, e.g. ENG-12"),
    };
    let p = &state.palette;
    let block = Block::default()
        .title(Span::styled(
            if modal.identifier.is_empty() {
                format!(" {title} ")
            } else {
                format!(" {title} · {} ", modal.identifier)
            },
            p.primary_bold(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(p.rule_focused())
        .style(p.modal_surface());
    let inner = block.inner(rect);
    block.render(rect, buf);

    let x = inner.x.saturating_add(1);
    let w = usize::from(inner.width.saturating_sub(2));
    buf.set_stringn(x, inner.y, truncate_width(hint, w), w, p.muted());
    let value = format!("{}▏", modal.value);
    let row = inner.y.saturating_add(2);
    buf.set_stringn(x, row, tail_width(&value, w), w, p.selected());
    let footer = "Enter Save · Esc Cancel";
    let footer_y = inner.bottom().saturating_sub(1);
    buf.set_stringn(x, footer_y, truncate_width(footer, w), w, p.muted());
}

fn render_multiline_footer(buf: &mut Buffer, inner: Rect, footer: &str, style: Style) -> u16 {
    let width = usize::from(inner.width - 1);
    let lines = wrap_plain_text(footer, width);
    let rows = lines.len().min(usize::from(inner.height / 2));
    let y = inner.bottom() - rows as u16;
    for (offset, line) in lines.iter().take(rows).enumerate() {
        buf.set_stringn(inner.x + 1, y + offset as u16, line, width, style);
    }
    y
}

fn tail_width(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.width() <= max {
        return s.to_string();
    }
    let mut remaining = max - 1;
    let mut start = s.len();
    for (index, ch) in s.char_indices().rev() {
        let width = ch.width().unwrap_or(0);
        if width > remaining {
            break;
        }
        remaining -= width;
        start = index;
    }
    format!("…{}", &s[start..])
}
