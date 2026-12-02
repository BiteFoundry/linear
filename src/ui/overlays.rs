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
    overlays_extra::{render_comment_modal, render_create_issue_modal, render_prompt_modal},
    registry::LINEAR_ACTIONS,
    state::{OverlayState, TuiState},
};

/// Draws the `[ Sign In ]` and `[ Open Security & access ]` buttons; returns the next free row.
fn render_onboarding_api_key_buttons(
    buf: &mut ratatui::buffer::Buffer,
    state: &mut TuiState,
    x: u16,
    mut row: u16,
    col_w: u16,
    bottom: u16,
) -> u16 {
    let p = &state.palette;
    let sign_in_lbl = "[ Sign In ]";
    let sign_in_w = u16::try_from(sign_in_lbl.width()).unwrap_or(0).min(col_w);
    let sign_in_rect = Rect::new(x, row, sign_in_w, 1);
    let sign_in_style = if state.onboarding_submitting {
        p.muted()
    } else if state.hover.is_hovered(sign_in_rect) {
        p.selected()
    } else {
        p.accent()
    };
    buf.set_stringn(x, row, sign_in_lbl, usize::from(sign_in_w), sign_in_style);
    state
        .hitmap
        .push(sign_in_rect, HitTarget::Button(ButtonId::SubmitSignIn));

    let settings_lbl = "[ Open Security & access (^O) ]";
    let settings_w = u16::try_from(settings_lbl.width()).unwrap_or(0).min(col_w);
    let gap = 2u16;
    let (sx, sy) = if sign_in_w.saturating_add(gap).saturating_add(settings_w) <= col_w {
        (x.saturating_add(sign_in_w).saturating_add(gap), row)
    } else {
        row = row.saturating_add(1);
        (x, row)
    };
    if sy < bottom {
        let settings_rect = Rect::new(sx, sy, settings_w, 1);
        let settings_style = if state.hover.is_hovered(settings_rect) {
            p.selected()
        } else {
            p.link()
        };
        buf.set_stringn(
            sx,
            sy,
            settings_lbl,
            usize::from(settings_w),
            settings_style,
        );
        state.hitmap.push(
            settings_rect,
            HitTarget::Button(ButtonId::OpenApiKeySettings),
        );
    }
    row.saturating_add(2)
}

/// Calm frameless onboarding sign-in screen shown when launched unauthenticated (0.0% idle CPU).
pub fn render_onboarding(frame: &mut Frame, inner: Rect, state: &mut TuiState) {
    if inner.width < 20 || inner.height < 8 {
        return;
    }
    let col_w = inner.width.saturating_sub(6).min(82);
    let x = inner.x + inner.width.saturating_sub(col_w) / 2;
    let y = inner.y + inner.height.saturating_sub(19) / 2;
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

    put(buf, &mut row, "Sign in to Linear", p.accent());
    put(buf, &mut row, &"━".repeat(w.min(36)), p.rule_focused());
    row = row.saturating_add(1);
    // Primary one-click browser sign-in button
    if row < inner.bottom() {
        let browser_lbl = "[ Sign in with Linear (Browser) ]";
        let browser_w = u16::try_from(browser_lbl.width()).unwrap_or(0).min(col_w);
        let browser_rect = Rect::new(x, row, browser_w, 1);
        let browser_style = if state.onboarding_submitting {
            p.muted()
        } else if state.hover.is_hovered(browser_rect) {
            p.selected()
        } else {
            p.accent()
        };
        buf.set_stringn(x, row, browser_lbl, usize::from(browser_w), browser_style);
        state
            .hitmap
            .push(browser_rect, HitTarget::Button(ButtonId::SignInWithBrowser));
        row = row.saturating_add(2);
    }
    put(
        buf,
        &mut row,
        "Or paste a Personal API Key (lin_api_...) to connect your workspace:",
        p.body(),
    );

    // Masked Personal API Key input field (never renders raw secret characters)
    if row < inner.bottom() {
        let field_bg = p.code_bg();
        buf.set_stringn(x, row, " ".repeat(w), w, field_bg);
        let prompt_prefix = " > ";
        buf.set_stringn(x, row, prompt_prefix, 3, p.accent());
        let val_x = x.saturating_add(3);
        let val_w = w.saturating_sub(4);
        let (display_val, is_placeholder) = format_masked_api_key(
            &state.onboarding_api_key,
            state.onboarding_submitting,
            val_w,
        );
        let val_style = if is_placeholder {
            p.muted()
        } else {
            p.primary_bold()
        };
        buf.set_stringn(
            val_x,
            row,
            truncate_width(&display_val, val_w),
            val_w,
            val_style,
        );
        row = row.saturating_add(1);
    }

    // Inline verification / error status line
    if state.onboarding_browser_pending {
        put(
            buf,
            &mut row,
            "Waiting for approval in your browser... (Esc to cancel)",
            p.accent(),
        );
    } else if state.onboarding_submitting {
        put(buf, &mut row, "Verifying API key...", p.accent());
    } else if let Some(ref err) = state.onboarding_error {
        put(buf, &mut row, err, p.badge_err());
    } else {
        row = row.saturating_add(1);
    }
    row = row.saturating_add(1);

    // Sign In & Open API Key Settings clickable buttons
    if row < inner.bottom() {
        row = render_onboarding_api_key_buttons(buf, state, x, row, col_w, inner.bottom());
    }
    let p = &state.palette;

    put(
        buf,
        &mut row,
        "Or authenticate from your shell:",
        p.primary_bold(),
    );
    put(buf, &mut row, "  linear login --oauth", p.body());
    put(
        buf,
        &mut row,
        "  linear login --api-key lin_api_...",
        p.body(),
    );
    put(
        buf,
        &mut row,
        "  export LINEAR_API_KEY=lin_api_...",
        p.body(),
    );
    row = row.saturating_add(1);
    let keys = "Enter Sign in (browser, or the pasted key) · ^O Get API Key · ^T Theme · Esc Quit";
    let theme_at = keys.find("^T Theme").map_or(0, |i| keys[..i].width());
    let theme_x = x.saturating_add(u16::try_from(theme_at).unwrap_or(u16::MAX));
    let theme_rect = Rect::new(theme_x, row, 8, 1);
    put(buf, &mut row, keys, p.muted());
    // Clicking `^T Theme` opens the theme picker, like the key.
    if theme_rect.y < row && theme_at + 8 <= w {
        let theme = HitTarget::Button(ButtonId::ThemePicker);
        state.hitmap.push(theme_rect, theme);
    }
}

fn format_masked_api_key(key: &str, submitting: bool, max_chars: usize) -> (String, bool) {
    let cursor = if submitting { "" } else { "▏" };
    if key.is_empty() {
        return (format!("lin_api_...{cursor}"), true);
    }
    let count = key.chars().count();
    let avail = max_chars.saturating_sub(if submitting { 0 } else { 1 });
    let bullets = "•".repeat(count.min(avail));
    (format!("{bullets}{cursor}"), false)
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
        }
        | OverlayState::LabelPicker(crate::ui::action::overlays_v03::LabelPicker {
            list: list_state,
            ..
        }) => {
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
        OverlayState::CatalogForm(form) => form.render(frame.buffer_mut(), area, state),
        OverlayState::Prompt(modal) => {
            render_prompt_modal(frame.buffer_mut(), area, modal, state);
        }
        OverlayState::ConfirmArchive { spec, layout, .. }
        | OverlayState::ConfirmDeleteView { spec, layout, .. }
        | OverlayState::ConfirmDeleteIssue { spec, layout, .. }
        | OverlayState::ConfirmCatalogDelete { spec, layout, .. }
        | OverlayState::ConfirmDeleteComment { spec, layout, .. }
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
            let ascii = state.icons.is_ascii();
            let cfg = HelpModalConfig {
                title: if ascii {
                    "Linear TUI Help - Keyboard, Mouse & Drag-and-Drop"
                } else {
                    "Linear TUI Help — Keyboard, Mouse & Drag-and-Drop"
                },
                scroll: *scroll,
                two_column: true,
                ascii,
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
