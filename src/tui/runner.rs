//! Resilient 60fps, 0.0% idle CPU event loop powered by `bitefoundry-tui-chrome v0.4.1`
//! (`open_resilient_terminal` / `SafeCursorBackend`, `TerminalGuard`, `EventReader`,
//! `FramePacer`, `TermEventBacklog`, `next_loop_deadline`, `draw_synchronized`,
//! `install_panic_hook`, `register_panic_cleanup`) and `bitefoundry-media::pixel_layer`.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use bitefoundry_media::pixel_layer::{flush_kitty_cleanup_if_used, PixelLayerTracker};
use bitefoundry_tui_chrome::{
    draw_synchronized, install_panic_hook, next_loop_deadline, open_resilient_terminal,
    register_panic_cleanup, EventReader, FramePacer, SafeCursorBackend, TermEventBacklog,
    TerminalGuard, TerminalOptions, BATCH_EVENT_CAP, BATCH_TIME_CAP,
};
use ratatui::{backend::CrosstermBackend, buffer::Buffer, crossterm::event::Event, Terminal};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

use crate::{
    config::AppConfig,
    service::LinearService,
    tui::{
        effects::{apply_async_result, dispatch_effects, AsyncResult, TerminalHandles},
        input::process_event_batch,
    },
    ui::{render, TuiState},
};

/// Resilient Ratatui terminal type immune to DSR cursor-query timeouts (QA #4).
pub type TuiTerminal = Terminal<SafeCursorBackend<CrosstermBackend<io::Stdout>>>;

const SPINNER_TICK_INTERVAL: Duration = Duration::from_millis(80);

/// Runs the resilient 60fps TUI loop with 0.0% idle CPU when no background sync is active.
pub async fn run_event_loop(
    mut state: TuiState,
    mut service: Option<Arc<LinearService>>,
    mut cfg: AppConfig,
    cfg_dir: PathBuf,
    config_dir_override: Option<PathBuf>,
) -> Result<()> {
    install_panic_hook();
    register_panic_cleanup(|| {
        let _ = flush_kitty_cleanup_if_used(&mut io::stdout(), false);
    });

    let mut guard = TerminalGuard::enter_with_options(TerminalOptions::default())?;
    let mut terminal = open_resilient_terminal(io::stdout())?;
    terminal.clear()?;
    let (event_reader, event_rx) = EventReader::spawn_channel()?;

    let (async_tx, mut async_rx) = unbounded_channel::<AsyncResult>();
    let mut pacer = FramePacer::default();
    let mut backlog = TermEventBacklog::new();
    let mut pixel_tracker = PixelLayerTracker::new();
    let mut last_buffer: Option<Buffer> = None;
    let mut dirty = true;

    while !state.should_quit {
        // 1. Drain completed background GraphQL/SQLite tasks
        drain_async_results(&mut state, &mut service, &mut async_rx, &mut dirty);

        // 2. Render synchronized frame when dirty and pacer window allows
        render_frame_pass(
            &mut terminal,
            &mut state,
            &mut pacer,
            &mut dirty,
            &mut last_buffer,
        )?;

        // 3. Dispatch any pending side effects (async writes, $EDITOR, clipboard, theme save)
        let mut handles = TerminalHandles {
            terminal: &mut terminal,
            guard: &mut guard,
            event_reader: &event_reader,
        };
        if dispatch_effects(
            &mut state,
            service.as_ref(),
            &mut cfg,
            &cfg_dir,
            config_dir_override.as_deref(),
            &mut handles,
            &async_tx,
        ) {
            dirty = true;
            continue;
        }

        // 4. Wait cleanly for next event (infinite OS block -> 0.0% idle CPU when idle!)
        let deadline = compute_loop_deadline(&state, dirty, &pacer, Instant::now());
        match wait_into_backlog(
            &event_rx,
            deadline,
            &mut backlog,
            BATCH_TIME_CAP,
            BATCH_EVENT_CAP,
        ) {
            WaitOutcome::Events => {
                process_event_batch(&mut state, &mut backlog, last_buffer.as_ref(), &mut dirty);
            }
            WaitOutcome::Timeout => {
                let now = Instant::now();
                if state.expire_leader(now) || state.toasts.tick(now) || state.has_active_spinner()
                {
                    dirty = true;
                }
            }
            WaitOutcome::Disconnected => break,
        }
    }

    pixel_tracker.reset();
    let _ = flush_kitty_cleanup_if_used(&mut io::stdout(), false);
    Ok(())
}

/// Computes the next wakeup deadline for the TUI event loop.
///
/// Returns `None` (infinite OS-blocking sleep, 0.0% CPU) when `!dirty`,
/// `!state.has_active_spinner()`, and no leader/toast expiry is pending.
#[must_use]
pub fn compute_loop_deadline(
    state: &TuiState,
    dirty: bool,
    pacer: &FramePacer,
    now: Instant,
) -> Option<Instant> {
    let pacer_deadline = dirty.then(|| pacer.next_render_deadline(now).unwrap_or(now));
    let ui_deadline = state.next_ui_deadline();
    next_loop_deadline(
        state.has_active_spinner(),
        SPINNER_TICK_INTERVAL,
        None,
        ui_deadline,
        pacer_deadline,
        None,
        now,
    )
}

fn drain_async_results(
    state: &mut TuiState,
    service: &mut Option<Arc<LinearService>>,
    rx: &mut UnboundedReceiver<AsyncResult>,
    dirty: &mut bool,
) {
    while let Ok(msg) = rx.try_recv() {
        apply_async_result(state, service, msg);
        *dirty = true;
    }
}

fn render_frame_pass(
    terminal: &mut TuiTerminal,
    state: &mut TuiState,
    pacer: &mut FramePacer,
    dirty: &mut bool,
    last_buffer: &mut Option<Buffer>,
) -> Result<()> {
    let now = Instant::now();
    if state.expire_leader(now) || state.toasts.tick(now) {
        *dirty = true;
    }
    if *dirty && pacer.next_render_delay(now).is_none() {
        if draw_synchronized(terminal, |f| render(f, state))? {
            *last_buffer = Some(terminal.current_buffer_mut().clone());
        }
        pacer.mark_rendered(Instant::now());
        *dirty = false;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitOutcome {
    Events,
    Timeout,
    Disconnected,
}

fn wait_into_backlog(
    event_rx: &Receiver<Event>,
    deadline: Option<Instant>,
    backlog: &mut TermEventBacklog,
    time_cap: Duration,
    event_cap: usize,
) -> WaitOutcome {
    if !backlog.is_empty() {
        return WaitOutcome::Events;
    }
    let first = match deadline {
        None => match event_rx.recv() {
            Ok(ev) => ev,
            Err(mpsc::RecvError) => return WaitOutcome::Disconnected,
        },
        Some(dl) => {
            let wait = dl.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                match event_rx.try_recv() {
                    Ok(ev) => ev,
                    Err(TryRecvError::Empty) => return WaitOutcome::Timeout,
                    Err(TryRecvError::Disconnected) => return WaitOutcome::Disconnected,
                }
            } else {
                match event_rx.recv_timeout(wait) {
                    Ok(ev) => ev,
                    Err(RecvTimeoutError::Timeout) => return WaitOutcome::Timeout,
                    Err(RecvTimeoutError::Disconnected) => return WaitOutcome::Disconnected,
                }
            }
        }
    };

    let start = Instant::now();
    backlog.push(first);
    let mut drained = 1usize;
    while drained < event_cap && start.elapsed() < time_cap {
        match event_rx.try_recv() {
            Ok(ev) => {
                backlog.push(ev);
                drained += 1;
            }
            Err(_) => break,
        }
    }
    WaitOutcome::Events
}
