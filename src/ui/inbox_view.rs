//! Inbox view: the viewer's notifications, newest first, shown in the main pane while the
//! Left Rail selection is `Inbox`.

use bitefoundry_tui_chrome::{selection_offset, truncate_width, ASCII_ICONS};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    text::Line,
    widgets::{Paragraph, Widget, Wrap},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    models::LinearNotification,
    ui::{
        hitmap::HitTarget,
        list_view::render_rows_scrollbar,
        state::{FocusPane, TuiState},
    },
};

/// Renders the Inbox into `area`.
pub fn render_inbox_view(buf: &mut Buffer, area: Rect, state: &mut TuiState) {
    if area.width < 10 || area.height < 2 {
        return;
    }

    let focused = state.focus == FocusPane::Main;
    let ascii = state.icons == ASCII_ICONS;
    let rows: Vec<LinearNotification> =
        state.visible_notifications().into_iter().cloned().collect();
    let total = rows.len();

    let header = format!(
        " Inbox ({total})  {} unread  [R:Read all E:Archive all u:Undo]",
        state.unread_notification_count()
    );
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
            "  Inbox zero. Nothing needs your attention."
        } else {
            "  No notifications match search query. Press `Esc` to clear."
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

    state.selected_notification = state.selected_notification.min(total - 1);
    state.list_scroll = selection_offset(
        state.selected_notification,
        total,
        state.list_scroll,
        view_h,
    );

    for (vis_idx, notification) in rows.iter().skip(state.list_scroll).take(view_h).enumerate() {
        let abs_idx = state.list_scroll + vis_idx;
        let row_rect = Rect::new(body.x, body.y.saturating_add(vis_idx as u16), content_w, 1);
        render_notification_row(buf, row_rect, notification, abs_idx, focused, ascii, state);
    }

    if show_sb {
        render_rows_scrollbar(buf, body, total, state);
    }
}

fn render_notification_row(
    buf: &mut Buffer,
    row_rect: Rect,
    notification: &LinearNotification,
    abs_idx: usize,
    focused: bool,
    ascii: bool,
    state: &mut TuiState,
) {
    let selected = abs_idx == state.selected_notification;
    let unread = notification.is_unread();
    let base = if selected && focused {
        state.palette.selected()
    } else if selected || state.hover.is_hovered(row_rect) {
        state.palette.hover()
    } else if unread {
        state.palette.primary_bold()
    } else {
        state.palette.muted()
    };

    let w = usize::from(row_rect.width);
    buf.set_stringn(row_rect.x, row_rect.y, " ".repeat(w), w, base);

    let marker = match (selected, ascii) {
        (false, _) => " ",
        (true, true) => ">",
        (true, false) => "▸",
    };
    let dot = match (unread, ascii) {
        (false, _) => " ",
        (true, true) => "*",
        (true, false) => "●",
    };
    let badge = format!("[{}]", notification.subject_kind());
    let left = format!("{marker}{dot} {badge} ");
    let left_w = left.width().min(w);
    buf.set_stringn(row_rect.x, row_rect.y, &left, w, base);
    if unread && !selected {
        buf.set_stringn(row_rect.x + 1, row_rect.y, dot, 1, state.palette.accent());
    }

    let avail = w - left_w;
    let meta = truncate_width(
        &notification_meta(notification, avail),
        avail.saturating_sub(16),
    );
    let meta_w = meta.width();
    let title_budget = (w - left_w).saturating_sub(if meta_w > 0 { meta_w + 2 } else { 0 });
    if title_budget > 0 {
        let title = notification_title(notification);
        buf.set_stringn(
            row_rect.x + left_w as u16,
            row_rect.y,
            truncate_width(&title, title_budget),
            title_budget,
            base,
        );
    }
    if meta_w > 0 {
        let meta_style = if selected && focused {
            base
        } else {
            state.palette.muted()
        };
        buf.set_stringn(
            row_rect.right().saturating_sub(meta_w as u16),
            row_rect.y,
            &meta,
            meta_w,
            meta_style,
        );
    }

    state.hitmap.push(row_rect, HitTarget::InboxRow(abs_idx));
}

/// What the notification is about: the issue title, the project name, or the event itself.
fn notification_title(notification: &LinearNotification) -> String {
    let title = notification
        .subject_title()
        .map_or_else(|| notification.kind_label(), str::to_owned);
    match &notification.issue_identifier {
        Some(identifier) => format!("{identifier} {title}"),
        None => title,
    }
}

/// Right-aligned `event · actor  MM-DD`. The event is kept longest as `avail` shrinks.
fn notification_meta(notification: &LinearNotification, avail: usize) -> String {
    let day = notification.created_at.get(5..10).unwrap_or_default();
    let kind = notification.kind_label();
    match (&notification.actor_name, avail) {
        (_, 0..=29) => String::new(),
        (_, 30..=47) => kind,
        (Some(actor), 64..) => format!("{kind} · {actor}  {day}"),
        _ => format!("{kind}  {day}"),
    }
}

/// Fills the inspector when the selected notification has no cached issue to show.
pub fn render_notification_summary(buf: &mut Buffer, area: Rect, state: &TuiState) {
    let inner = Rect::new(
        area.x.saturating_add(1),
        area.y,
        area.width.saturating_sub(2),
        area.height,
    );
    let Some(notification) = state.selected_notification() else {
        Paragraph::new("Select a notification to inspect.")
            .style(state.palette.muted())
            .render(inner, buf);
        return;
    };
    let mut meta = notification.kind_label();
    if let Some(actor) = &notification.actor_name {
        meta.push_str(" · ");
        meta.push_str(actor);
    }
    if let Some(day) = notification.created_at.get(..10) {
        meta.push_str(" · ");
        meta.push_str(day);
    }
    let mut lines = vec![
        Line::styled(
            notification_title(notification),
            state.palette.primary_bold(),
        ),
        Line::styled(meta, state.palette.muted()),
    ];
    if let Some(body) = &notification.comment_body {
        lines.push(Line::default());
        lines.extend(
            body.lines()
                .map(|l| Line::styled(l.to_string(), state.palette.primary())),
        );
    }
    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(inner, buf);
}
