//! Floating modal overlays (`CommandPalette`, `ListPicker`, `ConfirmArchive`, `ConfirmQuit`,
//! `Help`, `ThemePicker`, `ContextMenu`, `HtmlPreview`, `ImagePreview`) and calm unauthenticated
//! onboarding view.

use bitefoundry_theme::draw_theme_picker_layout;
use bitefoundry_tui_chrome::{
    render_confirm_modal_with_layout, render_context_menu, render_help_modal, render_list_modal,
    render_palette_modal, truncate_width, HelpModalConfig,
};
use bitefoundry_tui_preview::{
    render_html_preview_modal, render_image_preview_modal, HtmlRenderContext, ImageRenderContext,
};
use ratatui::{layout::Rect, Frame};
use unicode_width::UnicodeWidthStr;

use crate::ui::{
    hitmap::{ButtonId, HitTarget},
    overlays_extra::{render_comment_modal, render_create_issue_modal},
    registry::LINEAR_ACTIONS,
    state::{OverlayState, TuiState},
};

/// Calm frameless onboarding screen shown when launched unauthenticated (0.0% idle CPU).
pub fn render_onboarding(frame: &mut Frame, inner: Rect, state: &mut TuiState) {
    if inner.width < 20 || inner.height < 8 {
        return;
    }
    let col_w = inner.width.saturating_sub(6).min(68);
    let x = inner.x + inner.width.saturating_sub(col_w) / 2;
    let y = inner.y + inner.height.saturating_sub(14) / 2;
    let buf = frame.buffer_mut();
    let p = &state.palette;
    let w = usize::from(col_w);

    let mut row = y;
    let put = |buf: &mut ratatui::buffer::Buffer, r: &mut u16, txt: &str, st| {
        if *r < inner.bottom() {
            buf.set_stringn(x, *r, truncate_width(txt, w), w, st);
            *r = r.saturating_add(1);
        }
    };

    put(buf, &mut row, "Linear — 60fps Terminal Client", p.accent());
    put(buf, &mut row, &"━".repeat(w.min(36)), p.rule_focused());
    row = row.saturating_add(1);
    put(
        buf,
        &mut row,
        "Not signed in yet. Try the built-in 20-issue offline demo or sign in:",
        p.body(),
    );
    row = row.saturating_add(1);

    if row < inner.bottom() {
        let label = "[ Launch Offline Demo (d) ]";
        let bw = u16::try_from(label.width()).unwrap_or(0).min(col_w);
        let btn_rect = Rect::new(x, row, bw, 1);
        let style = if state.hover.is_hovered(btn_rect) {
            p.selected()
        } else {
            p.accent()
        };
        buf.set_stringn(x, row, label, usize::from(bw), style);
        state
            .hitmap
            .push(btn_rect, HitTarget::Button(ButtonId::LaunchDemo));
        row = row.saturating_add(2);
    }

    put(
        buf,
        &mut row,
        "10-Second Personal API Key:",
        p.primary_bold(),
    );
    put(
        buf,
        &mut row,
        "  linear login --api-key lin_api_...",
        p.body(),
    );
    row = row.saturating_add(1);
    put(buf, &mut row, "Environment / CI Token:", p.primary_bold());
    put(
        buf,
        &mut row,
        "  export LINEAR_API_KEY=lin_api_...",
        p.body(),
    );
    row = row.saturating_add(1);
    put(
        buf,
        &mut row,
        "Press d for Demo · t for Theme Picker · ? for Help · q to Quit",
        p.muted(),
    );
}

/// Renders whichever floating modal overlay is active, blocking background hit-targets.
pub fn render_overlay(frame: &mut Frame, area: Rect, state: &mut TuiState) {
    if !state.overlay.is_open() {
        return;
    }

    // Clear underlying pane hitmap so modal backdrop intercepts outside clicks.
    state.hitmap.clear();
    state.link_hits.clear();
    state.hitmap.push(area, HitTarget::OverlayBackdrop);

    let mut overlay = std::mem::take(&mut state.overlay);
    match &mut overlay {
        OverlayState::None => {}
        OverlayState::CommandPalette {
            state: pal_state, ..
        } => {
            let rect =
                render_palette_modal(frame.buffer_mut(), area, pal_state, &state.palette.styles);
            register_list_overlay_hits(rect, 2, pal_state.filtered_indices().len(), state);
        }
        OverlayState::ListPicker {
            state: list_state, ..
        } => {
            let rect =
                render_list_modal(frame.buffer_mut(), area, list_state, &state.palette.styles);
            register_list_overlay_hits(rect, 1, list_state.items.len(), state);
        }
        OverlayState::CreateIssue(modal) => {
            render_create_issue_modal(frame.buffer_mut(), area, modal, state);
        }
        OverlayState::CommentComposer(modal) => {
            render_comment_modal(frame.buffer_mut(), area, modal, state);
        }
        OverlayState::ConfirmArchive { spec, layout, .. }
        | OverlayState::ConfirmQuit { spec, layout } => {
            *layout = render_confirm_modal_with_layout(
                frame.buffer_mut(),
                area,
                spec,
                &state.palette.styles,
            );
            if !layout.modal.is_empty() {
                state
                    .hitmap
                    .push(layout.modal, HitTarget::OverlayBody(layout.modal));
            }
            if !layout.ok_button.is_empty() {
                state
                    .hitmap
                    .push(layout.ok_button, HitTarget::Button(ButtonId::ConfirmOk));
            }
            if !layout.cancel_button.is_empty() {
                state.hitmap.push(
                    layout.cancel_button,
                    HitTarget::Button(ButtonId::ConfirmCancel),
                );
            }
        }
        OverlayState::Help { scroll } => {
            let cfg = HelpModalConfig {
                title: "Linear TUI Help — Keyboard, Mouse & Drag-and-Drop",
                scroll: *scroll,
                two_column: true,
            };
            let modal = render_help_modal(
                frame.buffer_mut(),
                area,
                &LINEAR_ACTIONS,
                &cfg,
                &state.palette.styles,
            );
            if !modal.is_empty() {
                state.hitmap.push(modal, HitTarget::OverlayBody(modal));
            }
        }
        OverlayState::ThemePicker {
            state: picker,
            layout,
            hover,
        } => {
            *layout = draw_theme_picker_layout(frame, area, picker, state.palette.tokens(), *hover);
            state
                .hitmap
                .push(layout.modal_area, HitTarget::OverlayBody(layout.modal_area));
        }
        OverlayState::ContextMenu {
            state: menu_state, ..
        } => {
            let rect =
                render_context_menu(frame.buffer_mut(), area, menu_state, &state.palette.styles);
            register_list_overlay_hits(rect, 1, menu_state.items.len(), state);
        }
        OverlayState::HtmlPreview {
            state: html_state, ..
        } => {
            let mut pixels = Vec::new();
            let layout = render_html_preview_modal(
                frame.buffer_mut(),
                area,
                html_state,
                &HtmlRenderContext::new(&state.palette.styles),
                &mut pixels,
            );
            if !layout.modal.is_empty() {
                state
                    .hitmap
                    .push(layout.modal, HitTarget::OverlayBody(layout.modal));
            }
        }
        OverlayState::ImagePreview {
            state: img_state,
            cache_key,
        } => {
            let mut pixels = Vec::new();
            let layout = render_image_preview_modal(
                frame.buffer_mut(),
                area,
                img_state,
                &ImageRenderContext::new(&state.palette.styles, cache_key, None),
                &mut pixels,
            );
            if !layout.modal.is_empty() {
                state
                    .hitmap
                    .push(layout.modal, HitTarget::OverlayBody(layout.modal));
            }
        }
    }
    state.overlay = overlay;
}

fn register_list_overlay_hits(rect: Rect, top_offset: u16, count: usize, state: &mut TuiState) {
    if rect.is_empty() {
        return;
    }
    state.hitmap.push(rect, HitTarget::OverlayBody(rect));
    let list_y = rect.y.saturating_add(top_offset);
    let max_rows = usize::from(rect.bottom().saturating_sub(list_y.saturating_add(1)));
    for idx in 0..count.min(max_rows) {
        let row_rect = Rect::new(
            rect.x.saturating_add(1),
            list_y.saturating_add(idx as u16),
            rect.width.saturating_sub(2),
            1,
        );
        state.hitmap.push(row_rect, HitTarget::OverlayItem(idx));
    }
}
