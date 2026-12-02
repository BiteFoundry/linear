use std::{sync::Arc, time::Instant};

use bitefoundry_tui_chrome::FramePacer;
use linear_cli::{
    linear::SemanticSearchHit,
    service::search::RemoteSearchResults,
    tui::{
        effects::{apply_async_result, AsyncResult},
        runner::compute_loop_deadline,
    },
    ui::{
        hitmap::HitTarget,
        state::{FocusPane, RankedSearch, TuiState, UiEffect},
        state_catalog::Catalog,
    },
};
use ratatui::crossterm::event::KeyCode;

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

#[test]
fn slash_unzooms_the_detail_and_nav_to_show_the_search_bar() {
    for pane in [FocusPane::Detail, FocusPane::Nav] {
        let mut state = demo_state();
        state.focus = pane;
        type_keys(&mut state, "z");
        assert_eq!(state.zoomed_pane, Some(pane));

        type_keys(&mut state, "/");
        assert_eq!(state.zoomed_pane, None);
        assert!(state.search_active);
        draw(&mut state, 120, 24);
        let search = state
            .hitmap
            .find_rect(|t| *t == HitTarget::SearchBar)
            .unwrap();
        assert_eq!(
            state.hitmap.hit(search.x, search.y),
            Some(HitTarget::SearchBar)
        );
    }
}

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
    let text = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(text.contains("[Semantic] rollout"));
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
    press(&mut state, KeyCode::Tab);
    let new_term = submit(&mut state);

    finish(&mut state, old_term);
    let text = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(text.contains("Searching Linear"));
    finish(&mut state, new_term);
    let text = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(text.contains("ENG-90 [archived]  Archived rollout"));
}

fn semantic_results() -> TuiState {
    let mut state = demo_state();
    type_keys(&mut state, "/rollout");
    press(&mut state, KeyCode::Tab);
    let stale = submit(&mut state);
    press(&mut state, KeyCode::Tab);
    press(&mut state, KeyCode::Enter);
    let effects = state.take_effects();
    let [UiEffect::SearchRanked {
        term,
        kind: RankedSearch::Semantic,
    }] = effects.as_slice()
    else {
        panic!("expected semantic search");
    };
    assert_eq!(&**term, "rollout");
    finish(&mut state, stale);
    assert!(buffer_to_text(&draw(&mut state, 120, 24)).contains("Searching Linear"));

    let RemoteSearchResults {
        mut issues,
        mut projects,
        mut documents,
    } = results(&state);
    let mut initiative = state.initiatives[0].clone();
    initiative.id = "remote-initiative".into();
    initiative.name = "Rollout initiative".into();
    let hits = vec![
        SemanticSearchHit::Document(documents.remove(0)),
        SemanticSearchHit::Issue(Box::new(issues.remove(0))),
        SemanticSearchHit::Initiative(initiative),
        SemanticSearchHit::Project(projects.remove(0)),
    ];
    apply_async_result(
        &mut state,
        &mut None,
        AsyncResult::RankedSearchLoaded(Arc::clone(term), Ok(hits)),
    );
    state
}

#[test]
fn snapshot_semantic_rank_and_open_each_kind() {
    let mut state = semantic_results();
    insta::assert_snapshot!(
        "semantic_search_120x24",
        buffer_to_text(&draw(&mut state, 120, 24))
    );
    for row in 0..4 {
        let mut state = semantic_results();
        for _ in 0..row {
            press(&mut state, KeyCode::Down);
        }
        press(&mut state, KeyCode::Enter);
        assert_eq!(state.focus, FocusPane::Detail);
        assert!(!state.search_active);
        match row {
            0 => assert_eq!(state.selected_document().unwrap().id, "remote-document"),
            1 => assert_eq!(state.selected_issue().unwrap().id, "remote-issue"),
            2 => assert_eq!(state.selected_initiative().unwrap().id, "remote-initiative"),
            _ => assert_eq!(state.selected_project().unwrap().id, "remote-project"),
        }
    }
}

#[test]
fn natural_language_picker_uses_team_scope_and_leaves_local_filters_in_place() {
    use linear_cli::ui::{filter_bar::FilterDim, state::NavItem};

    let mut state = demo_state();
    state.jump_to_nav(|nav| matches!(nav, NavItem::Team { key, .. } if key == "ENG"));
    let NavItem::Team { id, .. } = state.active_nav() else {
        panic!("expected team");
    };
    let team = id.clone();
    state.toggle_filter(FilterDim::Priority, "2");
    press(&mut state, KeyCode::Char('f'));
    assert!(buffer_to_text(&draw(&mut state, 120, 24)).contains("Filter with natural language..."));
    for _ in 0..5 {
        press(&mut state, KeyCode::Down);
    }
    press(&mut state, KeyCode::Enter);
    type_keys(&mut state, "urgent issues");
    press(&mut state, KeyCode::Enter);
    let effects = state.take_effects();
    let [UiEffect::SearchRanked {
        term,
        kind: RankedSearch::Filter {
            team_id,
            project_id,
        },
    }] = effects.as_slice()
    else {
        panic!("expected filter prompt");
    };
    assert_eq!(&**term, "urgent issues");
    assert_eq!(team_id.as_ref(), Some(&team));
    assert!(project_id.is_none());
    let issue = results(&state).issues.remove(0);
    apply_async_result(
        &mut state,
        &mut None,
        AsyncResult::RankedSearchLoaded(Arc::clone(term), Ok(vec![issue.into()])),
    );
    let screen = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(screen.contains("[Filter] urgent issues"));
    assert!(screen.contains("ENG-90"));
    assert_eq!(state.view.values(FilterDim::Priority), ["2"]);
}
