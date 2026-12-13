//! Captures real `ratatui::TestBackend` frames (`120x34`) from `linear_cli::ui::render`
//! using 100% English demo data and emits JSON frames for `render_frames_media.mjs`.
//!
//! Run with:
//!   DEMO_THEME_MODE=dark DEMO_FRAMES_OUT=out-dark.json cargo run --example demo_capture
//!   DEMO_THEME_MODE=light DEMO_FRAMES_OUT=out-light.json cargo run --example demo_capture

use std::path::PathBuf;

use bitefoundry_theme::ThemeTokens;
use linear_cli::{
    models::LinearComment,
    ui::{
        render,
        state::{FocusPane, NavItem, OverlayState, PickerKind, TuiState, ViewMode},
        theme::LinearPalette,
    },
};
use ratatui::{
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
    Terminal,
};
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

const DEFAULT_WIDTH: u16 = 120;
const DEFAULT_HEIGHT: u16 = 34;

fn demo_cols() -> u16 {
    std::env::var("DEMO_COLS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(DEFAULT_WIDTH)
}

fn demo_rows() -> u16 {
    std::env::var("DEMO_ROWS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(DEFAULT_HEIGHT)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn is_light_mode() -> bool {
    std::env::var("DEMO_THEME_MODE")
        .map(|v| v.trim().eq_ignore_ascii_case("light"))
        .unwrap_or(false)
}

fn indexed_to_rgb(idx: u8) -> [u8; 3] {
    match idx {
        0 => [24, 26, 33],
        1 => [247, 118, 142],
        2 => [158, 206, 106],
        3 => [224, 175, 104],
        4 => [122, 162, 247],
        5 => [187, 154, 247],
        6 => [125, 207, 255],
        7 => [169, 177, 214],
        8 => [86, 95, 137],
        9 => [255, 140, 160],
        10 => [175, 224, 128],
        11 => [240, 200, 130],
        12 => [148, 184, 255],
        13 => [205, 176, 255],
        14 => [155, 222, 255],
        15 => [240, 244, 252],
        16..=231 => {
            let n = idx - 16;
            let b = n % 6;
            let g = (n / 6) % 6;
            let r = n / 36;
            let map = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            [map(r), map(g), map(b)]
        }
        232..=255 => {
            let v = 8 + (idx - 232) * 10;
            [v, v, v]
        }
    }
}

fn theme_rgb(c: Color, fallback: [u8; 3]) -> [u8; 3] {
    match c {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Indexed(idx) => indexed_to_rgb(idx),
        _ => fallback,
    }
}

fn frame_bg_fg(tokens: &ThemeTokens) -> ([u8; 3], [u8; 3]) {
    let default_bg = if tokens.is_light() {
        [255, 255, 255]
    } else {
        [22, 25, 37]
    };
    let default_fg = if tokens.is_light() {
        [24, 28, 38]
    } else {
        [226, 230, 243]
    };
    (
        theme_rgb(tokens.bg_canvas, default_bg),
        theme_rgb(tokens.fg_primary, default_fg),
    )
}

fn color_to_json(c: Color) -> Value {
    match c {
        Color::Reset => Value::Null,
        Color::Rgb(r, g, b) => json!([r, g, b]),
        Color::Indexed(idx) => json!(indexed_to_rgb(idx)),
        Color::Black => json!("Black"),
        Color::Red => json!("Red"),
        Color::Green => json!("Green"),
        Color::Yellow => json!("Yellow"),
        Color::Blue => json!("Blue"),
        Color::Magenta => json!("Magenta"),
        Color::Cyan => json!("Cyan"),
        Color::Gray => json!("Gray"),
        Color::DarkGray => json!("DarkGray"),
        Color::LightRed => json!("LightRed"),
        Color::LightGreen => json!("LightGreen"),
        Color::LightYellow => json!("LightYellow"),
        Color::LightBlue => json!("LightBlue"),
        Color::LightMagenta => json!("LightMagenta"),
        Color::LightCyan => json!("LightCyan"),
        Color::White => json!("White"),
    }
}

fn modifier_to_flags(m: Modifier) -> u8 {
    let mut f = 0u8;
    if m.contains(Modifier::BOLD) {
        f |= 1;
    }
    if m.contains(Modifier::ITALIC) {
        f |= 2;
    }
    if m.contains(Modifier::DIM) {
        f |= 4;
    }
    if m.contains(Modifier::UNDERLINED) {
        f |= 8;
    }
    if m.contains(Modifier::REVERSED) {
        f |= 16;
    }
    f
}

fn normalize_cell_char(sym: &str) -> &str {
    match sym {
        "" => " ",
        "☰" => "≡",
        "★" => "*",
        "⟳" => "◎",
        "☑" => "✓",
        "☐" => "□",
        "↗" | "↳" => "›",
        "⤢" => "+",
        other => other,
    }
}

fn capture_buffer(buf: &Buffer, duration_ms: u32, bg: [u8; 3], fg: [u8; 3]) -> Value {
    let area = buf.area;
    let mut rows = Vec::with_capacity(usize::from(area.height));

    for y in area.y..area.bottom() {
        let mut runs: Vec<Value> = Vec::new();
        let mut cur_text = String::new();
        let mut cur_fg: Option<Color> = None;
        let mut cur_bg: Option<Color> = None;
        let mut cur_flags: u8 = 0;

        let mut x = area.x;
        while x < area.right() {
            let cell = &buf[(x, y)];
            let sym = cell.symbol();
            let step = u16::try_from(UnicodeWidthStr::width(sym))
                .unwrap_or(1)
                .max(1);
            let piece = normalize_cell_char(sym);
            let piece_w = u16::try_from(UnicodeWidthStr::width(piece))
                .unwrap_or(1)
                .max(1);
            let pad_spaces = usize::from(step.saturating_sub(piece_w));
            let c_fg = cell.fg;
            let c_bg = cell.bg;
            let c_flags = modifier_to_flags(cell.modifier);

            if cur_fg == Some(c_fg) && cur_bg == Some(c_bg) && cur_flags == c_flags {
                cur_text.push_str(piece);
                for _ in 0..pad_spaces {
                    cur_text.push(' ');
                }
            } else {
                if !cur_text.is_empty() {
                    runs.push(json!([
                        cur_text,
                        color_to_json(cur_fg.unwrap_or(Color::Reset)),
                        color_to_json(cur_bg.unwrap_or(Color::Reset)),
                        cur_flags
                    ]));
                    cur_text.clear();
                }
                cur_text.push_str(piece);
                for _ in 0..pad_spaces {
                    cur_text.push(' ');
                }
                cur_fg = Some(c_fg);
                cur_bg = Some(c_bg);
                cur_flags = c_flags;
            }
            x = x.saturating_add(step);
        }
        if !cur_text.is_empty() {
            runs.push(json!([
                cur_text,
                color_to_json(cur_fg.unwrap_or(Color::Reset)),
                color_to_json(cur_bg.unwrap_or(Color::Reset)),
                cur_flags
            ]));
        }
        rows.push(Value::Array(runs));
    }

    json!({
        "duration_ms": duration_ms,
        "bg": bg,
        "fg": fg,
        "rows": rows,
    })
}

fn render_and_capture(state: &mut TuiState, duration_ms: u32) -> Value {
    let backend = TestBackend::new(demo_cols(), demo_rows());
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| render(frame, state))
        .expect("render linear frame");
    let (bg, fg) = frame_bg_fg(state.palette.tokens());
    capture_buffer(terminal.backend().buffer(), duration_ms, bg, fg)
}

/// Ensures 100% English demo copy with accurate `linear v0.6.2` facts
/// (61 MCP tools, `:8798` local HTTP API, WebSocket live sync, Kanban DnD, SQLite FTS5).
fn polish_english_demo_state(state: &mut TuiState) {
    for issue in &mut state.issues {
        match issue.identifier.as_str() {
            "ENG-2" => {
                issue.title =
                    "WebSocket real-time sync + Relay cursor incremental delta sync".into();
                issue.description = Some(
                    "## Sync Engine (v0.6.2)\n\
                     Stream live workspace mutations over WebSocket and persist `issues_updated_at` \
                     watermarks in SQLite WAL so incremental delta sync preserves API quota.\n\n\
                     ## Highlights\n\
                     - Sub-second live updates across TUI and daemon clients\n\
                     - Automatic Relay `endCursor` catch-up after reconnect"
                        .into(),
                );
            }
            "ENG-3" => {
                issue.title = "Add trigram SQLite FTS5 index with short-token LIKE fallback".into();
                issue.description = Some(
                    "Combine SQLite WAL trigram FTS5 indexing with a short-token LIKE fallback \
                     so offline workspace queries return in < 1ms across 10k+ cached issues."
                        .into(),
                );
            }
            "ENG-7" => {
                issue.title = "Ship 61 stdio MCP tools with confirm:true destructive guards".into();
                issue.description = Some(
                    "## Linear v0.6.2 MCP Suite\n\
                     31 read-only tools + 30 write tools over `bitefoundry-mcp` with 8 MiB \
                     bounded framing, `--read-only` mode, and literal `confirm: true` guards."
                        .into(),
                );
            }
            "ENG-8" => {
                issue.title =
                    "Expose local HTTP REST API on :8798 with CSRF & Host hardening".into();
                issue.description = Some(
                    "## Local HTTP API (v0.6.2)\n\
                     Bind strictly to `127.0.0.1:8798` via `bitefoundry-serve::harden_router` \
                     with DNS-rebinding `Host` guards, `Sec-Fetch-Site` CSRF rejection, and \
                     constant-time 64-hex Bearer token auth (zero collision with gdocs :8794)."
                        .into(),
                );
            }
            _ => {}
        }
    }

    if let Some(comments) = state.comments_by_issue.get_mut("iss-eng-3") {
        for c in comments.iter_mut() {
            c.body = "Verified multi-token FTS5 and 2-char prefix queries return in < 1ms on 10k issues."
                .into();
        }
    }
    state.comments_by_issue.insert(
        "iss-eng-8".into(),
        vec![LinearComment {
            id: "cmt-eng8-1".into(),
            issue_id: "iss-eng-8".into(),
            body: "Port :8798 verified clean alongside gdocs :8794 and 61 MCP tools in v0.6.2."
                .into(),
            user_id: Some("usr-alex".into()),
            user_name: Some("Alex Kim".into()),
            created_at: "2026-12-10T09:30:00Z".into(),
            updated_at: "2026-12-10T09:30:00Z".into(),
            parent_id: None,
            edited_at: None,
            resolved_at: None,
            resolving_user_name: None,
        }],
    );

    for project in &mut state.projects {
        if project.id == "proj-mcp" {
            project.description =
                Some("61 hardened stdio MCP tools + local HTTP API on :8798 (v0.6.2).".into());
        }
    }

    for doc in &mut state.documents {
        if !doc.title.is_ascii() {
            doc.title = "Team Onboarding Guide".into();
            doc.content = Some(
                "# Team Onboarding Guide\n\nFirst-week checklist for new engineers using linear v0.6.2."
                    .into(),
            );
        }
    }

    for extras in state.extras_by_issue.values_mut() {
        for rel in &mut extras.relations {
            if rel.other_identifier == "ENG-2" {
                rel.other_title =
                    "WebSocket real-time sync + Relay cursor incremental delta sync".into();
            }
        }
    }

    for notif in &mut state.notifications {
        if notif.issue_identifier.as_deref() == Some("ENG-3") {
            notif.issue_title =
                Some("Add trigram SQLite FTS5 index with short-token LIKE fallback".into());
        }
    }

    state.detail_cache.clear();
}

fn select_issue_by_identifier(state: &mut TuiState, identifier: &str) {
    if let Some(pos) = state.issues.iter().position(|i| i.identifier == identifier) {
        state.selected_issue_idx = pos;
        state.detail_scroll = 0;
    }
}

fn main() {
    let light_mode = is_light_mode();
    let base_theme_id = if light_mode {
        "linear-light"
    } else {
        "linear-dark"
    };

    let mut state = TuiState::new_demo(base_theme_id, false, false);
    state.icons = bitefoundry_tui_chrome::IconSet::unicode();
    polish_english_demo_state(&mut state);
    state.jump_to_nav(|n| matches!(n, NavItem::AllIssues));
    state.view_mode = ViewMode::List;
    state.focus = FocusPane::Main;

    let (base_bg, base_fg) = frame_bg_fg(state.palette.tokens());
    let mut frames: Vec<Value> = Vec::new();

    // Frame 1: All Issues 3-pane List view (Modern TUI v2 borderless chrome)
    select_issue_by_identifier(&mut state, "ENG-1");
    frames.push(render_and_capture(&mut state, 2200));

    // Frame 2: Different issue selected (ENG-2 WebSocket sync) & Inspector scrolled to sub-issues/comments
    select_issue_by_identifier(&mut state, "ENG-2");
    state.focus = FocusPane::Detail;
    let _ = render_and_capture(&mut state, 0);
    state.detail_scroll = state.detail_max_scroll.min(6);
    frames.push(render_and_capture(&mut state, 2000));

    // Frame 3: Kanban Board view (`2 Board`) with 61 MCP tools & :8798 cards visible
    state.focus = FocusPane::Main;
    state.detail_scroll = 0;
    state.view_mode = ViewMode::Board;
    state.board_col = 1; // Todo column (ENG-7 61 MCP tools, ENG-8 :8798, DES-2 Kanban DnD)
    state.board_row = 0;
    frames.push(render_and_capture(&mut state, 2200));

    // Frame 4: Status Picker (`s`) on ENG-8 (:8798 HTTP API v0.6.2) in List view
    state.view_mode = ViewMode::List;
    select_issue_by_identifier(&mut state, "ENG-8");
    state.open_property_picker(PickerKind::Status);
    frames.push(render_and_capture(&mut state, 1950));
    state.close_overlay();

    // Frame 5: Command Palette (`Ctrl+K`)
    select_issue_by_identifier(&mut state, "ENG-1");
    state.open_command_palette();
    frames.push(render_and_capture(&mut state, 1950));
    state.close_overlay();

    // Frames 6-8: Live-Preview Theme Picker (`t` / `Ctrl+T`) cycling 3 distinct built-in themes
    state.open_theme_picker();
    let theme_steps: &[&str] = if light_mode {
        &["daylight-light", "catppuccin-latte", "gruvbox-light"]
    } else {
        &["catppuccin-mocha", "tokyo-night", "gruvbox-dark"]
    };

    for theme_id in theme_steps {
        state.palette =
            LinearPalette::resolve(theme_id, &state.theme_catalog, state.no_color, true);
        state.detail_cache.clear();
        if let OverlayState::ThemePicker { ref mut state, .. } = state.overlay {
            if let Some(pos) = state
                .filtered
                .iter()
                .position(|&idx| state.entries[idx].id == *theme_id)
            {
                state.selected = pos;
            }
        }
        frames.push(render_and_capture(&mut state, 950));
    }
    state.close_overlay();

    let mode_str = if light_mode { "light" } else { "dark" };
    let spec = json!({
        "width": demo_cols(),
        "height": demo_rows(),
        "mode": mode_str,
        "bg": base_bg,
        "fg": base_fg,
        "frames": frames,
    });

    let out_path = env_path("DEMO_FRAMES_OUT").unwrap_or_else(|| {
        PathBuf::from("target")
            .join("demo-frames")
            .join(format!("linear-{mode_str}.json"))
    });
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).expect("create frames output dir");
    }
    std::fs::write(
        &out_path,
        serde_json::to_string(&spec).expect("serialize linear frames"),
    )
    .expect("write frames json");
    println!(
        "Wrote {} frames ({mode_str}) to {}",
        frames.len(),
        out_path.display()
    );
}
