//! Top-level 60fps Linear TUI renderer: outer rounded chrome, responsive 3-pane layout,
//! inline `/` search bar, status bar, Day-1 drag-and-drop overlay, `which-key` leader popup,
//! modal overlays, and drag text selection highlight.

use std::time::Instant;

use bitefoundry_tui_chrome::{
    draw_surface_frame, fill_surface, paint_vertical_divider,
    render_responsive_keycap_hints_clickable, render_which_key_for_leader, truncate_width_ascii,
    FrameHeader, FrameHint, FrameStyles, FrameTab, WHICH_KEY_TIMEOUT,
};
use bitefoundry_tui_mouse::{divider_hit_rect, render_drag_drop_overlay};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::ui::{
    action::mouse::selection_scroll,
    board_view::render_board_view,
    catalog_view::render_catalog_view,
    detail_view::render_detail_view,
    hitmap::{ButtonId, DividerId, HitTarget},
    inbox_view::render_inbox_view,
    list_view::render_list_view,
    nav_pane::render_nav_pane,
    overlays::{render_onboarding, render_overlay},
    overlays_extra::render_server_search,
    registry::{leader_title, responsive_hint_tiers, LinearActionId, LINEAR_ACTIONS},
    state::{FocusPane, TuiState, ViewMode},
};

struct PaneLayout {
    nav: Option<Rect>,
    nav_divider_x: Option<u16>,
    main: Rect,
    detail_divider_x: Option<u16>,
    detail: Option<Rect>,
}

/// Renders one complete frame of the Linear TUI into `frame`.
pub fn render(frame: &mut Frame, state: &mut TuiState) {
    state.frame_utc = chrono::Utc::now();
    state.frame_selected = None;
    state.sla_wake = None;
    let area = frame.area();
    state.term_width = area.width;
    state.term_height = area.height;
    state.hitmap.clear();
    state.link_hits.clear();
    state.scrollbar_geoms.clear();
    state.pane_rects.clear();
    state.detail_rect = None;

    if area.width < 20 || area.height < 6 {
        return;
    }

    // Base canvas fill on dark/colored themes
    if !state.palette.no_color() {
        let canvas = state.palette.canvas();
        let buf = frame.buffer_mut();
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                buf[(x, y)].set_style(canvas);
            }
        }
    }

    // Outer rounded frame with border-embedded tabs (`1 List`, `2 Board`) & clickable hints
    let signed_out = !state.authenticated && !state.demo_mode;
    let mode_badge = if state.demo_mode {
        Some(("Demo", state.palette.warn_pill()))
    } else if state.authenticated {
        state
            .viewer
            .as_ref()
            .map(|v| (v.organization.name.as_str(), state.palette.ok_pill()))
    } else {
        Some(("Signed Out", state.palette.muted()))
    };
    let tabs = [
        FrameTab {
            index: 0,
            label: "1 List".to_string(),
            active: state.view_mode == ViewMode::List,
        },
        FrameTab {
            index: 1,
            label: "2 Board".to_string(),
            active: state.view_mode == ViewMode::Board,
        },
    ];
    let hints = [
        FrameHint {
            key: "c".to_string(),
            label: "New".to_string(),
            button: ButtonId::CreateIssue,
            active: false,
        },
        FrameHint {
            key: "^K".to_string(),
            label: "Cmd".to_string(),
            button: ButtonId::CommandPalette,
            active: false,
        },
        FrameHint {
            key: "?".to_string(),
            label: "Help".to_string(),
            button: ButtonId::Help,
            active: false,
        },
    ];
    let header = FrameHeader {
        title_prefix: "Linear",
        mode_badge,
        tabs: &tabs,
        hints: if signed_out { &hints[2..] } else { &hints },
    };
    let frame_styles = FrameStyles {
        ascii: state.icons.is_ascii(),
        ..state.palette.frame_styles()
    };
    let inner = draw_surface_frame(
        frame.buffer_mut(),
        area,
        &header,
        &frame_styles,
        state.hover.pos,
        &mut state.hitmap,
        HitTarget::Tab,
        HitTarget::Button,
    );
    if inner.width < 12 || inner.height < 3 {
        return;
    }

    let body = Rect::new(
        inner.x,
        inner.y,
        inner.width,
        inner.height.saturating_sub(1),
    );
    let status_rect = Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1);

    if signed_out {
        render_onboarding(frame, body, state);
    } else {
        render_workspace_body(frame, body, state);
    }

    render_status_bar(frame, status_rect, state);

    // Z-order rule: render active drag-and-drop ghost & drop indicator strictly BEFORE modal overlays!
    draw_item_drag_overlay(frame, state);

    // `which-key` leader popup when no modal is open
    if !state.overlay.is_open() {
        if let Some(leader) = state.leader {
            if !leader.is_expired(Instant::now(), WHICH_KEY_TIMEOUT) {
                let _ = render_which_key_for_leader(
                    frame.buffer_mut(),
                    body,
                    &LINEAR_ACTIONS,
                    leader.leader,
                    state.focus,
                    leader_title(leader.leader),
                    &state.palette.styles,
                );
            }
        }
    }

    // Active floating modal overlay (renders on top of panes, status bar & DnD)
    render_overlay(frame, area, state);

    // Active or held text selection: snapshot its pane's lines and highlight it at its scroll
    let sel_scroll = selection_scroll(state);
    state
        .drag_selection
        .record_and_highlight(frame.buffer_mut(), sel_scroll, Style::default());
}

fn render_workspace_body(frame: &mut Frame, body: Rect, state: &mut TuiState) {
    let layout = compute_pane_layout(body, state);
    let buf = frame.buffer_mut();

    let frame_styles = FrameStyles {
        ascii: state.icons.is_ascii(),
        ..state.palette.frame_styles()
    };
    let show_hairlines = !frame_styles.use_tonal_chrome();
    if let Some(nav) = layout.nav {
        fill_surface(buf, nav, frame_styles.sidebar);
        state.last_nav_width = nav.width;
        state.pane_rects.push(nav);
        render_nav_pane(buf, nav, state);
    }
    if let Some(div_x) = layout.nav_divider_x {
        let dragging = state.divider_drag.active_id() == Some(DividerId::NavRail);
        let active = dragging || state.focus == FocusPane::Nav;
        if active || show_hairlines {
            paint_vertical_divider(buf, div_x, body.y, body.height, active, &frame_styles);
        } else {
            fill_surface(
                buf,
                Rect::new(div_x, body.y, 1, body.height),
                frame_styles.rule,
            );
        }
        let hit_r = divider_hit_rect(div_x, body.y, body.height, 1);
        state
            .hitmap
            .push(hit_r, HitTarget::PaneDivider(DividerId::NavRail));
    }

    // Center Main (optional inline `/` search bar + List or Kanban Board)
    let main_rect = layout.main;
    state.pane_rects.push(main_rect);
    let content_main = if state.search_active || !state.search_query.is_empty() {
        render_search_bar(
            buf,
            Rect::new(main_rect.x, main_rect.y, main_rect.width, 1),
            state,
        );
        Rect::new(
            main_rect.x,
            main_rect.y.saturating_add(1),
            main_rect.width,
            main_rect.height.saturating_sub(1),
        )
    } else {
        main_rect
    };

    if let Some(server) = &state.server_search {
        render_server_search(buf, content_main, state, server);
    } else if state.zoomed_pane == Some(FocusPane::Detail) {
        render_detail_view(buf, main_rect, state);
    } else if state.zoomed_pane == Some(FocusPane::Nav) {
        render_nav_pane(buf, main_rect, state);
    } else if state.inbox_active() {
        render_inbox_view(buf, content_main, state);
    } else if let Some(catalog) = state.active_catalog() {
        render_catalog_view(buf, content_main, state, catalog);
    } else {
        match state.view_mode {
            ViewMode::List => render_list_view(buf, content_main, state),
            ViewMode::Board => render_board_view(buf, content_main, state),
        }
    }

    if let Some(div_x) = layout.detail_divider_x {
        let dragging = state.divider_drag.active_id() == Some(DividerId::DetailPane);
        let active = dragging || state.focus == FocusPane::Detail;
        if active || show_hairlines {
            paint_vertical_divider(buf, div_x, body.y, body.height, active, &frame_styles);
        } else {
            fill_surface(
                buf,
                Rect::new(div_x, body.y, 1, body.height),
                frame_styles.rule,
            );
        }
        let hit_r = divider_hit_rect(div_x, body.y, body.height, 1);
        state
            .hitmap
            .push(hit_r, HitTarget::PaneDivider(DividerId::DetailPane));
    }

    if let Some(detail) = layout.detail {
        fill_surface(buf, detail, frame_styles.sidebar);
        state.last_detail_width = detail.width;
        state.pane_rects.push(detail);
        render_detail_view(buf, detail, state);
    }
    // Keep visible scrollbar columns clickable where divider hit padding overlaps them.
    for (&id, geom) in &state.scrollbar_geoms {
        state.hitmap.push(geom.track, HitTarget::Scrollbar(id));
    }
}

fn compute_pane_layout(body: Rect, state: &TuiState) -> PaneLayout {
    if state.zoomed_pane.is_some() {
        return PaneLayout {
            nav: None,
            nav_divider_x: None,
            main: body,
            detail_divider_x: None,
            detail: None,
        };
    }

    // Narrow responsive breakpoint (< 80 cols): show focused pane cleanly
    if body.width < 78 {
        if state.focus == FocusPane::Nav {
            return PaneLayout {
                nav: Some(body),
                nav_divider_x: None,
                main: Rect::ZERO,
                detail_divider_x: None,
                detail: None,
            };
        }
        if state.focus == FocusPane::Detail {
            return PaneLayout {
                nav: None,
                nav_divider_x: None,
                main: Rect::ZERO,
                detail_divider_x: None,
                detail: Some(body),
            };
        }
        return PaneLayout {
            nav: None,
            nav_divider_x: None,
            main: body,
            detail_divider_x: None,
            detail: None,
        };
    }

    let default_nav = if body.width >= 115 { 23 } else { 19 };
    let nav_w = state
        .nav_width_override
        .unwrap_or(default_nav)
        .clamp(16, (body.width / 3).max(16));
    let nav_rect = Rect::new(body.x, body.y, nav_w, body.height);
    let nav_div_x = nav_rect.right();
    let rem_x = nav_div_x.saturating_add(1);
    let rem_w = body.right().saturating_sub(rem_x);

    // Show Right Inspector in List view on Medium/Wide, or in Board view when >= 134 cols or Detail focused.
    // The Inbox and the catalogs are lists whichever view mode is set.
    let board = state.view_mode == ViewMode::Board && state.issue_list_active();
    let show_detail = if board {
        rem_w >= 112 || state.focus == FocusPane::Detail
    } else {
        rem_w >= 54
    };

    if !show_detail {
        return PaneLayout {
            nav: Some(nav_rect),
            nav_divider_x: Some(nav_div_x),
            main: Rect::new(rem_x, body.y, rem_w, body.height),
            detail_divider_x: None,
            detail: None,
        };
    }

    let default_detail = if board {
        (rem_w * 30 / 100).clamp(28, 44)
    } else {
        (rem_w * 42 / 100).clamp(28, 56)
    };
    let detail_w = state
        .detail_width_override
        .unwrap_or(default_detail)
        .clamp(24, rem_w.saturating_sub(24).max(24));
    let main_w = rem_w.saturating_sub(detail_w.saturating_add(1));
    let detail_div_x = rem_x.saturating_add(main_w);
    let detail_x = detail_div_x.saturating_add(1);

    PaneLayout {
        nav: Some(nav_rect),
        nav_divider_x: Some(nav_div_x),
        main: Rect::new(rem_x, body.y, main_w, body.height),
        detail_divider_x: Some(detail_div_x),
        detail: Some(Rect::new(detail_x, body.y, detail_w, body.height)),
    }
}

fn render_search_bar(buf: &mut ratatui::buffer::Buffer, rect: Rect, state: &mut TuiState) {
    let w = usize::from(rect.width);
    let ascii = state.icons.is_ascii();
    let cursor = match (state.search_active, ascii) {
        (false, _) => "",
        (true, true) => "|",
        (true, false) => "▏",
    };
    let (mode, query, placeholder) = match &state.server_search {
        Some(server) => (
            server.label(),
            server.query.as_str(),
            match server.label() {
                "Filter" => "Describe the issues to match",
                "Semantic" => "Search across the workspace",
                _ => "Issues, projects, and documents",
            },
        ),
        None => ("Local", state.search_query.as_str(), "Search this view"),
    };
    let input = if query.is_empty() { placeholder } else { query };
    let hint = if state.search_active {
        "Tab switch"
    } else {
        "Esc clear"
    };
    let text = format!(" / [{mode}] {input}{cursor}  [{hint}]");
    let style = if state.search_active {
        state.palette.selected()
    } else {
        state.palette.brand_pill()
    };
    let fitted = truncate_width_ascii(&text, w, ascii);
    buf.set_stringn(rect.x, rect.y, fitted, w, style);
    state.hitmap.push(rect, HitTarget::SearchBar);
}

fn render_status_bar(frame: &mut Frame, rect: Rect, state: &mut TuiState) {
    if rect.width < 12 || rect.height == 0 {
        return;
    }
    let buf = frame.buffer_mut();
    let bar_style = state.palette.styles.tokens().surface_bar_style();
    fill_surface(buf, rect, bar_style);
    let with_bar_bg = |st: Style| match bar_style.bg {
        Some(bg) => st.bg(bg),
        None => st,
    };
    let now = Instant::now();
    state.toasts.tick(now);
    let ascii = state.icons.is_ascii();
    let ellipsis = if ascii { "..." } else { "…" };

    if state.quitting {
        let pending = state.pending_writes + state.queued_writes();
        let text =
            format!(" Saving {pending} change(s){ellipsis} q/Ctrl+C again: quit without saving");
        let width = usize::from(rect.width);
        buf.set_stringn(
            rect.x,
            rect.y,
            truncate_width_ascii(&text, width, ascii),
            width,
            state.palette.accent(),
        );
        return;
    }

    // Deduplicated toasts refresh their timestamp in place.
    let toast = state
        .toasts
        .visible()
        .iter()
        .max_by_key(|toast| toast.created_at);
    let has_toast = toast.is_some();
    let left_text = if let Some(toast) = toast {
        format!(" {}", toast.message)
    } else {
        let mut parts = Vec::new();
        if let Some(zoom) = state.zoomed_pane {
            parts.push(format!("ZOOM:{zoom:?}"));
        }
        if let (Some(rem), Some(lim)) = (
            state.rate_limit.requests_remaining,
            state.rate_limit.requests_limit,
        ) {
            parts.push(format!("API {rem}/{lim}"));
        }
        if state.has_active_spinner() {
            if !state.authenticated && !state.demo_mode && state.onboarding_submitting {
                parts.push(format!("Signing in{ellipsis}"));
            } else {
                parts.push(format!("Syncing{ellipsis}"));
            }
        } else {
            parts.push("Idle".to_string());
        }
        format!(" {}", parts.join(if ascii { " | " } else { " · " }))
    };

    let signed_out = !state.authenticated && !state.demo_mode;
    let tiers_owned: Vec<Vec<(String, &str, Option<ButtonId>)>> = if signed_out {
        let sign_in = if state.onboarding_api_key.trim().is_empty() {
            ButtonId::SignInWithBrowser
        } else {
            ButtonId::SubmitSignIn
        };
        vec![vec![
            ("Enter".into(), "Sign in", Some(sign_in)),
            ("^O".into(), "API key", Some(ButtonId::OpenApiKeySettings)),
            ("Esc".into(), "Quit", Some(ButtonId::Quit)),
        ]]
    } else {
        let tiers = responsive_hint_tiers(state.focus).into_iter();
        tiers
            .map(|tier| {
                tier.into_iter()
                    .map(|(k, l)| (k, l, hint_button(l)))
                    .collect()
            })
            .collect()
    };
    let tier_vecs: Vec<Vec<(&str, &str, Option<ButtonId>)>> = tiers_owned
        .iter()
        .map(|tier| tier.iter().map(|(k, l, b)| (k.as_str(), *l, *b)).collect())
        .collect();
    let tier_slices: Vec<&[(&str, &str, Option<ButtonId>)]> =
        tier_vecs.iter().map(Vec::as_slice).collect();
    let mut hint_budget = rect.width.saturating_sub(2);
    if has_toast {
        hint_budget = hint_budget.saturating_sub(left_text.width().try_into().unwrap_or(u16::MAX));
    }
    let hints_left_x = render_responsive_keycap_hints_clickable(
        buf,
        rect.right().saturating_sub(1),
        rect.y,
        hint_budget,
        &tier_slices,
        with_bar_bg(state.palette.styles.keycap_style()),
        with_bar_bg(state.palette.muted()),
        with_bar_bg(state.palette.rule()),
        ascii,
        &mut state.hitmap,
        HitTarget::Button,
    );
    let left_budget = usize::from(hints_left_x.saturating_sub(rect.x).saturating_sub(1));
    let left_style = with_bar_bg(if has_toast {
        state.palette.accent()
    } else {
        state.palette.muted()
    });
    buf.set_stringn(
        rect.x,
        rect.y,
        truncate_width_ascii(&left_text, left_budget, ascii),
        left_budget,
        left_style,
    );
}

/// The button a status-bar hint clicks: the registry action whose hint is `label`.
fn hint_button(label: &str) -> Option<ButtonId> {
    let action = LINEAR_ACTIONS
        .all()
        .iter()
        .find(|a| a.hint_label == Some(label))?;
    Some(match action.id {
        // Like the `c` key, creates whatever the open catalog holds.
        LinearActionId::CreateIssue => ButtonId::CreateIssue,
        id => ButtonId::Action(id),
    })
}

fn draw_item_drag_overlay(frame: &mut Frame, state: &TuiState) {
    if !state.item_drag.is_active() {
        return;
    }
    let (accent_style, ghost_style, invalid_style) = if state.palette.no_color() {
        (
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
            Style::default().add_modifier(Modifier::REVERSED),
        )
    } else {
        (
            state.palette.selected(),
            state.palette.brand_pill().add_modifier(Modifier::BOLD),
            state.palette.badge_err().add_modifier(Modifier::REVERSED),
        )
    };
    render_drag_drop_overlay(
        frame.buffer_mut(),
        &state.item_drag,
        accent_style,
        ghost_style,
        invalid_style,
    );
}
