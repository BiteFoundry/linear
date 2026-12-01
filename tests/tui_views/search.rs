use std::{sync::Arc, time::Instant};

use bitefoundry_tui_chrome::FramePacer;
use linear_cli::{
    service::search::RemoteSearchResults,
    tui::{
        effects::{apply_async_result, AsyncResult},
        runner::compute_loop_deadline,
    },
    ui::{
        state::{FocusPane, TuiState, UiEffect},
        state_catalog::Catalog,
    },
};
use ratatui::crossterm::event::KeyCode;

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

fn results(state: &TuiState) -> RemoteSearchResults {
    let mut issue = state.issues[0].clone();
    issue.id = "remote-issue".into();
    issue.identifier = "ENG-90".into();
    issue.title = "Archived rollout".into();
    issue.archived = true;
    let mut project = state.projects[0].clone();
    project.id = "remote-project".into();
    project.name = "Rollout project".into();
    let mut document = state.documents[0].clone();
    document.id = "remote-document".into();
    document.title = "Rollout plan".into();
    RemoteSearchResults {
        issues: vec![issue],
        projects: vec![project],
        documents: vec![document],
    }
}

fn submit(state: &mut TuiState) -> Arc<str> {
    press(state, KeyCode::Enter);
    let effects = state.take_effects();
    let [UiEffect::SearchRemote(term)] = effects.as_slice() else {
        panic!("expected server search");
    };
    Arc::clone(term)
}

fn finish(state: &mut TuiState, term: Arc<str>) {
    let result = Ok(results(state));
    apply_async_result(
        state,
        &mut None,
        AsyncResult::RemoteSearchLoaded { term, result },
    );
}

fn search_results() -> TuiState {
    let mut state = demo_state();
    type_keys(&mut state, "/rollout");
    press(&mut state, KeyCode::Tab);
    let term = submit(&mut state);
    assert_eq!(&*term, "rollout");
    finish(&mut state, term);
    state
}

#[test]
fn snapshot_server_search() {
    let mut state = search_results();
    let buf = draw(&mut state, 120, 24);
    insta::assert_snapshot!("server_search_120x24", buffer_to_text(&buf));
    assert_eq!(
        compute_loop_deadline(&state, false, &FramePacer::default(), Instant::now()),
        None
    );
}

#[test]
fn toggling_modes_preserves_input_and_opens_each_kind_of_server_result() {
    let mut state = demo_state();
    type_keys(&mut state, "/rollout");
    let text = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(text.contains("[Local] rollout"));
    press(&mut state, KeyCode::Tab);
    let text = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(text.contains("[Server] rollout"));
    press(&mut state, KeyCode::Tab);
    assert_eq!(state.search_query, "rollout");
    press(&mut state, KeyCode::Enter);
    assert!(state.take_effects().is_empty());

    for row in 0..3 {
        let mut state = search_results();
        press(&mut state, KeyCode::Down);
        press(&mut state, KeyCode::Up);
        for _ in 0..row {
            press(&mut state, KeyCode::Down);
        }
        press(&mut state, KeyCode::Enter);
        assert_eq!(state.focus, FocusPane::Detail);
        assert!(!state.search_active);
        match row {
            0 => {
                let issue = state.selected_issue().unwrap();
                assert_eq!(issue.id, "remote-issue");
                assert!(issue.archived);
            }
            1 => {
                assert_eq!(state.active_catalog(), Some(Catalog::Projects));
                assert_eq!(state.selected_project().unwrap().id, "remote-project");
            }
            _ => {
                assert_eq!(state.active_catalog(), Some(Catalog::Documents));
                assert_eq!(state.selected_document().unwrap().id, "remote-document");
            }
        }
    }
}

#[test]
fn switching_modes_ignores_the_previous_response_for_the_same_query() {
    let mut state = demo_state();
    type_keys(&mut state, "/rollout");
    press(&mut state, KeyCode::Tab);
    let old_term = submit(&mut state);
    press(&mut state, KeyCode::Tab);
    press(&mut state, KeyCode::Tab);
    let new_term = submit(&mut state);

    finish(&mut state, old_term);
    let text = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(text.contains("Searching Linear"));
    finish(&mut state, new_term);
    let text = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(text.contains("ENG-90 [archived]  Archived rollout"));
}
