//! Shared helpers: a demo state, key presses, and rendering to plain text.

use ratatui::{
    backend::TestBackend,
    buffer::Buffer,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    Terminal,
};

use linear_cli::ui::{action::handle_key_event, render, state::TuiState};

pub fn demo_state() -> TuiState {
    let mut state = TuiState::new_demo("linear-dark", false, false);
    state.icons = bitefoundry_tui_chrome::IconSet::unicode();
    state
}

/// Presses each character of `keys` as an unmodified key.
pub fn type_keys(state: &mut TuiState, keys: &str) {
    for ch in keys.chars() {
        press(state, KeyCode::Char(ch));
    }
}

pub fn press(state: &mut TuiState, code: KeyCode) {
    let _ = handle_key_event(state, KeyEvent::new(code, KeyModifiers::NONE));
}

pub fn ctrl(state: &mut TuiState, ch: char) {
    let _ = handle_key_event(
        state,
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL),
    );
}

pub fn draw(state: &mut TuiState, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
    terminal
        .draw(|frame| render(frame, state))
        .expect("draw frame");
    terminal.backend().buffer().clone()
}

pub fn buffer_to_text(buf: &Buffer) -> String {
    let area = buf.area;
    let mut lines = Vec::with_capacity(usize::from(area.height));
    for y in area.y..area.bottom() {
        let line: String = (area.x..area.right())
            .map(|x| buf[(x, y)].symbol())
            .collect();
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}
