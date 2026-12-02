//! Onboarding sign-in screen tests: real Personal API Key flow, secret masking,
//! paste cleaning, mouse buttons, async login transitions, and 0.0% idle CPU invariants.

use std::sync::Arc;
use std::time::Instant;

use bitefoundry_tui_chrome::{FramePacer, TermEventBacklog};
use ratatui::{
    backend::TestBackend,
    buffer::Buffer,
    crossterm::event::{
        Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    Terminal,
};

use linear_cli::{
    demo::demo_viewer_context,
    service::LinearService,
    tui::{
        effects::{apply_async_result, AsyncResult},
        input::process_event_batch,
        runner::compute_loop_deadline,
    },
    ui::{
        action::{handle_key_event, handle_mouse_event},
        hitmap::{ButtonId, HitTarget},
        render,
        state::{OverlayState, TuiState, UiEffect},
    },
};

fn unauth_state() -> TuiState {
    let mut state = TuiState::new_unauthenticated("linear-dark", false, false, true);
    state.icons = bitefoundry_tui_chrome::IconSet::unicode();
    state
}

fn draw_to_buffer(state: &mut TuiState, width: u16, height: u16) -> Buffer {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("create test terminal");
    terminal
        .draw(|frame| render(frame, state))
        .expect("draw frame");
    terminal.backend().buffer().clone()
}

fn buffer_to_text(buf: &Buffer) -> String {
    let area = buf.area;
    let mut out = String::new();
    for y in area.y..area.bottom() {
        let mut line = String::new();
        for x in area.x..area.right() {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        if y + 1 < area.bottom() {
            out.push('\n');
        }
    }
    out
}

fn press_key(state: &mut TuiState, code: KeyCode, mods: KeyModifiers) {
    let _ = handle_key_event(state, KeyEvent::new(code, mods));
}

#[test]
fn onboarding_screen_renders_sign_in_and_never_launches_demo() {
    let mut state = unauth_state();
    let buf = draw_to_buffer(&mut state, 120, 36);
    let screen = buffer_to_text(&buf);

    assert!(screen.contains("Sign in to Linear"));
    assert!(screen.contains("[ Open Security & access (^O) ]"));
    assert!(screen.contains("[ Sign In ]"));
    assert!(screen.contains("linear login --api-key lin_api_..."));
    assert!(screen.contains("[ Sign in with Linear (Browser) ]"));
    assert!(screen.contains("linear login --oauth"));
    assert!(screen.contains("export LINEAR_API_KEY=lin_api_..."));
    assert!(
        !screen.contains("Launch Offline Demo"),
        "onboarding screen must not advertise demo mode"
    );

    // Pressing `d` types into the API key input instead of launching demo mode.
    press_key(&mut state, KeyCode::Char('d'), KeyModifiers::NONE);
    assert!(!state.demo_mode);
    assert!(!state.authenticated);
    assert_eq!(state.onboarding_api_key, "d");

    // Ctrl+U clears the input and error.
    press_key(&mut state, KeyCode::Char('u'), KeyModifiers::CONTROL);
    assert!(state.onboarding_api_key.is_empty());

    // Pressing Enter with empty input starts the browser sign-in and never launches demo mode.
    press_key(&mut state, KeyCode::Enter, KeyModifiers::NONE);
    assert!(!state.demo_mode);
    assert!(state.onboarding_browser_pending);
    assert!(matches!(
        state.take_effects().as_slice(),
        [UiEffect::StartBrowserLogin]
    ));
    let pending_buf = draw_to_buffer(&mut state, 120, 36);
    assert!(buffer_to_text(&pending_buf).contains("Waiting for approval in your browser..."));

    // Esc cancels the wait instead of quitting, so the user can retry or paste an API key.
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.should_quit);
    assert!(!state.onboarding_submitting);
    assert!(!state.onboarding_browser_pending);

    // Clicking the browser button starts it again; a failure shows inline and re-enables input.
    let browser_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::Button(ButtonId::SignInWithBrowser))
        .expect("SignInWithBrowser button hit target");
    let _ = handle_mouse_event(
        &mut state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: browser_rect.x + 1,
            row: browser_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(matches!(
        state.take_effects().as_slice(),
        [UiEffect::StartBrowserLogin]
    ));
    let mut no_service: Option<Arc<LinearService>> = None;
    apply_async_result(
        &mut state,
        &mut no_service,
        AsyncResult::LoginCompleted(Err("Authorization was denied.".to_string())),
    );
    assert!(!state.onboarding_submitting);
    assert!(!state.onboarding_browser_pending);
    assert_eq!(
        state.onboarding_error.as_deref(),
        Some("Authorization was denied.")
    );

    // Clicking the API key settings button emits OpenUrl("https://linear.app/settings/account/security").
    let settings_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::Button(ButtonId::OpenApiKeySettings))
        .expect("OpenApiKeySettings button hit target");
    let _ = handle_mouse_event(
        &mut state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: settings_rect.x + 1,
            row: settings_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    let effects = state.take_effects();
    assert!(effects.iter().any(
        |e| matches!(e, UiEffect::OpenUrl(u) if u == "https://linear.app/settings/account/security")
    ));
}

#[test]
fn onboarding_masks_api_key_handles_paste_and_completes_async_login() {
    let mut state = unauth_state();
    let pacer = FramePacer::default();
    let now = Instant::now();

    // Idle unauthenticated state guarantees 0.0% idle CPU.
    assert!(!state.has_active_spinner());
    assert_eq!(compute_loop_deadline(&state, false, &pacer, now), None);

    // Type prefix via keyboard and paste secret tail with whitespace + CRLF via Event::Paste.
    for ch in "lin_api_".chars() {
        press_key(&mut state, KeyCode::Char(ch), KeyModifiers::NONE);
    }
    let mut backlog = TermEventBacklog::new();
    backlog.push(Event::Paste("  super_secret_token_98765 \r\n".to_string()));
    let mut dirty = false;
    process_event_batch(&mut state, &mut backlog, &mut dirty);
    assert!(dirty);
    assert_eq!(state.onboarding_api_key, "lin_api_super_secret_token_98765");

    // Rendered buffer must mask the key and NEVER leak raw secret characters.
    let buf = draw_to_buffer(&mut state, 120, 36);
    let screen = buffer_to_text(&buf);
    assert!(
        !screen.contains("lin_api_super_secret_token_98765"),
        "raw API key must never appear on screen"
    );
    assert!(
        !screen.contains("super_secret_token"),
        "secret substring must never appear on screen"
    );
    assert!(screen.contains("••••"), "masked bullets must be displayed");

    // Submitting via Enter transitions into verifying state and queues SubmitApiKeyLogin.
    press_key(&mut state, KeyCode::Enter, KeyModifiers::NONE);
    assert!(state.onboarding_submitting);
    assert!(state.onboarding_error.is_none());
    assert!(state.has_active_spinner());
    assert!(compute_loop_deadline(&state, false, &pacer, now).is_some());

    let effects = state.take_effects();
    assert!(effects.iter().any(
        |e| matches!(e, UiEffect::SubmitApiKeyLogin(k) if k == "lin_api_super_secret_token_98765")
    ));

    let submitting_buf = draw_to_buffer(&mut state, 120, 36);
    assert!(buffer_to_text(&submitting_buf).contains("Verifying API key..."));

    // Failed verification clears submitting, shows error, and returns to 0.0% idle CPU.
    let mut service: Option<Arc<LinearService>> = None;
    apply_async_result(
        &mut state,
        &mut service,
        AsyncResult::LoginCompleted(Err("HTTP 401 Unauthorized".to_string())),
    );
    assert!(service.is_none());
    assert!(!state.onboarding_submitting);
    assert_eq!(
        state.onboarding_error.as_deref(),
        Some("HTTP 401 Unauthorized")
    );
    assert!(!state.has_active_spinner());
    assert_eq!(compute_loop_deadline(&state, false, &pacer, now), None);

    // Clicking [ Sign In ] retries submission.
    let err_buf = draw_to_buffer(&mut state, 120, 36);
    assert!(buffer_to_text(&err_buf).contains("HTTP 401 Unauthorized"));
    let sign_in_rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::Button(ButtonId::SubmitSignIn))
        .expect("SubmitSignIn button hit target");
    let _ = handle_mouse_event(
        &mut state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: sign_in_rect.x + 1,
            row: sign_in_rect.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(state.onboarding_submitting);
    assert_eq!(state.take_effects().len(), 1);

    // Successful verification installs service, wipes secret from memory, and queues sync.
    let svc = Arc::new(LinearService::demo().expect("demo service fixture"));
    let viewer = demo_viewer_context();
    apply_async_result(
        &mut state,
        &mut service,
        AsyncResult::LoginCompleted(Ok((Arc::clone(&svc), viewer))),
    );
    assert!(service.is_some());
    assert!(state.authenticated);
    assert!(state.onboarding_api_key.is_empty());
    assert!(!state.onboarding_submitting);
    assert!(state.onboarding_error.is_none());
    assert!(state.syncing);
    assert!(state
        .take_effects()
        .iter()
        .any(|e| matches!(e, UiEffect::SyncWorkspace { open_branch: true })));
}

#[test]
fn onboarding_keyboard_shortcuts_respect_empty_vs_typing_state() {
    let mut state = unauth_state();

    // Ctrl+O opens settings URL even when empty.
    press_key(&mut state, KeyCode::Char('o'), KeyModifiers::CONTROL);
    assert!(state.take_effects().iter().any(
        |e| matches!(e, UiEffect::OpenUrl(u) if u == "https://linear.app/settings/account/security")
    ));

    // `?` opens Help when empty; Esc closes it.
    press_key(&mut state, KeyCode::Char('?'), KeyModifiers::NONE);
    assert!(matches!(state.overlay, OverlayState::Help { .. }));
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.overlay.is_open());

    // Ctrl+T opens Theme Picker; Esc closes it.
    press_key(&mut state, KeyCode::Char('t'), KeyModifiers::CONTROL);
    assert!(matches!(state.overlay, OverlayState::ThemePicker { .. }));
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(!state.overlay.is_open());

    // Once typing, bare `q` appends to input instead of quitting.
    press_key(&mut state, KeyCode::Char('a'), KeyModifiers::NONE);
    press_key(&mut state, KeyCode::Char('q'), KeyModifiers::NONE);
    assert!(!state.should_quit);
    assert_eq!(state.onboarding_api_key, "aq");

    // Backspace removes the last character.
    press_key(&mut state, KeyCode::Backspace, KeyModifiers::NONE);
    assert_eq!(state.onboarding_api_key, "a");

    // Esc quits even when input is non-empty.
    press_key(&mut state, KeyCode::Esc, KeyModifiers::NONE);
    assert!(state.should_quit);

    // Bare `q` quits when input is empty.
    let mut empty = unauth_state();
    press_key(&mut empty, KeyCode::Char('q'), KeyModifiers::NONE);
    assert!(empty.should_quit);
}

#[test]
fn signed_out_chrome_shows_only_available_actions() {
    let mut state = unauth_state();
    let screen = buffer_to_text(&draw_to_buffer(&mut state, 120, 36));
    let header = screen.lines().next().unwrap();
    let status = screen.lines().nth(34).unwrap();
    assert!(header.contains("[? Help]"));
    assert!(!header.contains("[c New]"));
    assert!(!header.contains("[^K Cmd]"));
    assert!(status.contains("Enter Sign in · ^O API key · Esc Quit"));
    assert!(!status.contains("s Status"));
    assert!(screen.contains(
        "Enter Sign in (browser, or the pasted key) · ^O Get API Key · ^T Theme · Esc Quit"
    ));
    assert!(!screen.contains("^L Browser"));

    press_key(&mut state, KeyCode::Char('l'), KeyModifiers::CONTROL);
    assert!(matches!(
        state.take_effects().as_slice(),
        [UiEffect::StartBrowserLogin]
    ));
}

#[test]
fn signed_out_quitting_status_takes_priority_over_toast_and_hints() {
    let mut state = unauth_state();
    state.toast_info("Last notification");
    state.quitting = true;
    state.pending_writes = 1;
    let screen = buffer_to_text(&draw_to_buffer(&mut state, 120, 36));
    let status = screen.lines().nth(34).unwrap();
    assert!(status.contains("Saving 1 change(s)"));
    assert!(!status.contains("Last notification"));
    assert!(!status.contains("Enter Sign in"));
}

#[test]
fn onboarding_footer_hints_and_theme_key_are_clickable() {
    let mut state = unauth_state();
    let buf = draw_to_buffer(&mut state, 120, 36);
    let status_y = 34;
    let footer: Vec<_> = (0..120)
        .filter_map(|x| state.hitmap.hit(x, status_y))
        .collect();
    for button in [
        ButtonId::SignInWithBrowser,
        ButtonId::OpenApiKeySettings,
        ButtonId::Quit,
    ] {
        assert!(footer.contains(&HitTarget::Button(button)), "{button:?}");
    }

    let theme = HitTarget::Button(ButtonId::ThemePicker);
    let rect = state.hitmap.find_rect(|t| *t == theme).expect("^T Theme");
    let label: String = (rect.x..rect.right())
        .map(|x| buf[(x, rect.y)].symbol())
        .collect();
    assert_eq!(label, "^T Theme");
    let _ = handle_mouse_event(
        &mut state,
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x + 3,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        },
    );
    assert!(matches!(state.overlay, OverlayState::ThemePicker { .. }));
}
