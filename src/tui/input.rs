//! Batched terminal event processing with Windows ConPTY [`PasteBurstDetector`] coalescing
//! and hitmap-invalidation tracking.

use bitefoundry_tui_chrome::{
    event_invalidates_hitmap, PasteBurstDetector, TermEventBacklog, BATCH_EVENT_CAP, BATCH_TIME_CAP,
};
use ratatui::{buffer::Buffer, crossterm::event::Event};

use crate::ui::{
    action::{handle_key_event, handle_mouse_event, handle_paste_event},
    TuiState,
};

/// Drains one dual-bounded batch from `backlog`, coalescing Windows ConPTY multi-line paste
/// bursts via [`PasteBurstDetector`], and routes events into [`TuiState`].
pub fn process_event_batch(
    state: &mut TuiState,
    backlog: &mut TermEventBacklog,
    last_buffer: Option<&Buffer>,
    dirty: &mut bool,
) {
    let raw_events = backlog.drain_batch(BATCH_EVENT_CAP, BATCH_TIME_CAP);
    let coalesced = coalesce_paste_bursts(raw_events);

    for ev in coalesced {
        if event_invalidates_hitmap(&ev) {
            *dirty = true;
        }
        let changed = match ev {
            Event::Key(key) => handle_key_event(state, key),
            Event::Paste(text) => handle_paste_event(state, &text),
            Event::Mouse(mouse) => handle_mouse_event(state, mouse, last_buffer),
            Event::Resize(_, _) => true,
            _ => false,
        };
        if changed {
            *dirty = true;
        }
        if state.should_quit {
            break;
        }
    }
}

/// Runs [`PasteBurstDetector`] across a drained event batch so rapid multi-line text bursts
/// arrive as a single [`Event::Paste`] instead of triggering accidental Enter submits.
pub fn coalesce_paste_bursts(events: Vec<Event>) -> Vec<Event> {
    let mut out = Vec::with_capacity(events.len());
    let mut detector = PasteBurstDetector::new();

    for ev in events {
        if let Event::Key(key) = ev {
            if PasteBurstDetector::is_candidate_key(&key) {
                detector.push(key);
                continue;
            }
        }
        flush_detector(&mut detector, &mut out);
        out.push(ev);
    }
    flush_detector(&mut detector, &mut out);
    out
}

fn flush_detector(detector: &mut PasteBurstDetector, out: &mut Vec<Event>) {
    if detector.is_empty() {
        return;
    }
    let taken = std::mem::take(detector);
    match taken.into_paste_or_keys() {
        Ok(pasted) => out.push(Event::Paste(pasted)),
        Err(keys) => {
            for k in keys {
                out.push(Event::Key(k));
            }
        }
    }
}
