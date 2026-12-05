//! Resilient 60fps, 0.0% idle CPU event loop powered by `bitefoundry-tui-chrome v0.4.1`
//! (`open_resilient_terminal` / `SafeCursorBackend`, `TerminalGuard`, `EventReader`,
//! `FramePacer`, `TermEventBacklog`, `next_loop_deadline`, `draw_synchronized`,
//! `install_panic_hook`, `register_panic_cleanup`) and `bitefoundry-media::pixel_layer`.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use bitefoundry_media::pixel_layer::{flush_kitty_cleanup_if_used, PixelLayerTracker};
use bitefoundry_tui_chrome::{
    draw_synchronized, install_panic_hook, next_loop_deadline, open_resilient_stdout,
    register_panic_cleanup, EventReader, FramePacer, SafeCursorBackend, TermEventBacklog,
    TerminalGuard, TerminalOptions, BATCH_EVENT_CAP, BATCH_TIME_CAP,
};
use ratatui::{backend::CrosstermBackend, crossterm::event::Event, Terminal};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::{
    config::AppConfig,
    service::LinearService,
    tui::{
        effects::{apply_async_result, dispatch_effects, AsyncResult, TerminalHandles},
        effects_v03::start_realtime,
        input::process_event_batch,
    },
    ui::{render, TuiState},
};

#[cfg(test)]
#[path = "quit_tests.rs"]
mod quit_tests;
#[cfg(test)]
#[path = "realtime_tests.rs"]
mod realtime_tests;

/// Resilient Ratatui terminal type immune to DSR cursor-query timeouts (QA #4).
pub type TuiTerminal = Terminal<SafeCursorBackend<CrosstermBackend<io::BufWriter<io::Stdout>>>>;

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
    let mut terminal = open_resilient_stdout()?;
    terminal.clear()?;
    let (term_ev_tx, mut term_ev_rx) = unbounded_channel();
    let event_reader = EventReader::spawn(move |ev| term_ev_tx.send(ev).is_ok())?;

    let (async_tx, mut async_rx) = unbounded_channel::<AsyncResult>();
    let (write_tx, mut write_rx) = unbounded_channel::<AsyncResult>();
    let mut realtime_task = start_realtime(service.as_ref(), &cfg, &async_tx);
    let mut pacer = FramePacer::default();
    let mut backlog = TermEventBacklog::new();
    let mut pixel_tracker = PixelLayerTracker::new();
    let mut dirty = true;

    while !state.should_quit {
        if let Some(msg) = poll_write(&mut state, &write_tx, &mut write_rx) {
            apply_async_result(&mut state, &mut service, msg);
            dirty = true;
            continue;
        }
        if state.should_quit {
            break;
        }

        // Render synchronized frame when dirty and the pacer window allows.
        render_frame_pass(&mut terminal, &mut state, &mut pacer, &mut dirty)?;

        // Dispatch pending side effects before waiting.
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
            (&async_tx, &write_tx),
        ) {
            dirty = true;
            continue;
        }

        let deadline = compute_loop_deadline(&state, dirty, &pacer, Instant::now());
        match wait_into_backlog(
            &mut term_ev_rx,
            &mut async_rx,
            &mut write_rx,
            deadline,
            &mut backlog,
        )
        .await
        {
            WaitOutcome::Events => {
                process_event_batch(&mut state, &mut backlog, &mut dirty);
            }
            WaitOutcome::Async(msg) => {
                let signed_in = matches!(&*msg, AsyncResult::LoginCompleted(Ok(_)));
                apply_async_result(&mut state, &mut service, *msg);
                if signed_in {
                    if let Some(task) = realtime_task.take() {
                        task.abort();
                    }
                    realtime_task = start_realtime(service.as_ref(), &cfg, &async_tx);
                }
                dirty = true;
            }
            WaitOutcome::Timeout => {
                let now = Instant::now();
                state.expire_leader(now);
                state.toasts.tick(now);
                dirty = true;
            }
            WaitOutcome::Disconnected => break,
        }
    }

    pixel_tracker.reset();
    let _ = flush_kitty_cleanup_if_used(&mut io::stdout(), false);
    let pending = state.pending_writes + state.queued_writes();
    if pending > 0 {
        anyhow::bail!("Quit before {pending} change(s) reached Linear");
    }
    Ok(())
}

fn poll_write(
    state: &mut TuiState,
    write_tx: &UnboundedSender<AsyncResult>,
    write_rx: &mut UnboundedReceiver<AsyncResult>,
) -> Option<AsyncResult> {
    state.pending_writes = write_tx.strong_count().saturating_sub(1);
    // A completed write can still have a result waiting to be applied.
    if let Ok(msg) = write_rx.try_recv() {
        return Some(msg);
    }
    state.settle_quit();
    None
}

/// Computes the next wakeup deadline for the TUI event loop.
///
/// Returns `None` (infinite OS-blocking sleep, 0.0% CPU) when `!dirty`,
/// `!state.has_active_spinner()`, and no UI or issue deadline is pending.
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
        state.next_triage_wake(now),
        now,
    )
    .into_iter()
    .chain(next_sla_wake(state, dirty, now))
    .min()
}

/// When the next SLA badge the last frame drew changes; a pending frame recomputes it.
fn next_sla_wake(state: &TuiState, dirty: bool, now: Instant) -> Option<Instant> {
    let next = state.sla_wake.filter(|_| !dirty)?;
    let delay = (next - chrono::Utc::now()).to_std().unwrap_or_default();
    now.checked_add(delay)
}

fn render_frame_pass(
    terminal: &mut TuiTerminal,
    state: &mut TuiState,
    pacer: &mut FramePacer,
    dirty: &mut bool,
) -> Result<()> {
    let now = Instant::now();
    if state.expire_leader(now) || state.toasts.tick(now) {
        *dirty = true;
    }
    if *dirty && pacer.next_render_delay(now).is_none() {
        draw_synchronized(terminal, |f| render(f, state))?;
        pacer.mark_rendered(Instant::now());
        *dirty = false;
    }
    Ok(())
}

enum WaitOutcome {
    Events,
    Async(Box<AsyncResult>),
    Timeout,
    Disconnected,
}

async fn wait_into_backlog(
    term_ev_rx: &mut UnboundedReceiver<Event>,
    async_rx: &mut UnboundedReceiver<AsyncResult>,
    write_rx: &mut UnboundedReceiver<AsyncResult>,
    deadline: Option<Instant>,
    backlog: &mut TermEventBacklog,
) -> WaitOutcome {
    if !backlog.is_empty() {
        return WaitOutcome::Events;
    }
    let first = tokio::select! {
        event = term_ev_rx.recv() => match event {
            Some(event) => event,
            None => return WaitOutcome::Disconnected,
        },
        Some(msg) = async_rx.recv() => return WaitOutcome::Async(Box::new(msg)),
        Some(msg) = write_rx.recv() => return WaitOutcome::Async(Box::new(msg)),
        () = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
                None => std::future::pending::<()>().await,
            }
        } => return WaitOutcome::Timeout,
    };

    let start = Instant::now();
    backlog.push(first);
    let mut drained = 1usize;
    while drained < BATCH_EVENT_CAP && start.elapsed() < BATCH_TIME_CAP {
        match term_ev_rx.try_recv() {
            Ok(ev) => {
                backlog.push(ev);
                drained += 1;
            }
            Err(_) => break,
        }
    }
    WaitOutcome::Events
}

#[cfg(test)]
mod sla_wake_tests {
    use super::*;

    #[test]
    fn a_pending_frame_waits_for_the_pacer_instead_of_a_passed_sla_wake() {
        let mut state = TuiState::new_demo("linear-dark", false, false);
        let now = Instant::now();
        let mut pacer = FramePacer::default();
        pacer.mark_rendered(now);
        state.sla_wake = Some(chrono::Utc::now() - chrono::Duration::seconds(1));

        assert_eq!(compute_loop_deadline(&state, false, &pacer, now), Some(now));
        assert_eq!(
            compute_loop_deadline(&state, true, &pacer, now),
            pacer.next_render_deadline(now)
        );
    }
}
