//! Saved (custom) views in the Left Rail (Wave L2-2e).

use linear_cli::{
    demo,
    models::{CustomView, RateLimitSnapshot},
    ui::{
        state::{NavItem, TuiState, UiEffect},
        state_detail::CachedDetails,
    },
};

use crate::support::{buffer_to_text, demo_state, draw, type_keys};

fn go_to_view(state: &mut TuiState, view: &str) {
    state.jump_to_nav(|nav| matches!(nav, NavItem::SavedView { name, .. } if name == view));
    assert_eq!(state.active_nav().label(), view);
}

fn visible_ids(state: &TuiState) -> Vec<String> {
    state.visible_issues().into_iter().map(|i| i.id).collect()
}

/// Loads the demo cache into `state` as a finished sync does.
fn sync_from(state: &mut TuiState, storage: &linear_cli::storage::Storage) {
    let issues = demo::demo_issues();
    let details = CachedDetails::load(storage, &issues);
    state.apply_workspace_snapshot(
        demo::demo_workspace_metadata(),
        issues,
        details,
        RateLimitSnapshot::default(),
    );
}

#[test]
fn snapshot_saved_view_in_the_rail_100x30() {
    let mut state = demo_state();
    go_to_view(&mut state, "Urgent");
    let urgent = state.visible_issues();
    assert!(!urgent.is_empty() && urgent.iter().all(|i| i.priority == 1));

    let buf = draw(&mut state, 100, 30);
    insta::assert_snapshot!("saved_view_in_the_rail_100x30", buffer_to_text(&buf));
    // The demo has no Linear to ask, and nothing keeps the loop awake.
    assert!(state.take_effects().is_empty());
    assert!(!state.has_active_spinner());
}

#[test]
fn rail_keys_walk_through_the_saved_views() {
    let mut state = demo_state();
    // Focus the rail and move through Favorites to the three views.
    type_keys(&mut state, "hjj");
    let mut names = Vec::new();
    for _ in 0..3 {
        type_keys(&mut state, "j");
        names.push(state.active_nav().label());
    }
    assert_eq!(names, ["Bugs", "My issues", "Urgent"]);
    let mine = state.count_for_nav(&NavItem::MyIssues);
    go_to_view(&mut state, "My issues");
    assert_eq!(state.visible_issues().len(), mine);
}

#[test]
fn a_selected_view_is_asked_of_linear_once_until_the_next_sync() {
    let mut state = demo_state();
    state.demo_mode = false;
    assert!(state.take_effects().is_empty(), "All Issues asks nothing");

    go_to_view(&mut state, "Bugs");
    let effects = state.take_effects();
    assert!(
        matches!(effects.as_slice(), [UiEffect::LoadView { view_id }] if view_id == "view-bugs"),
        "{effects:?}"
    );
    assert!(state.take_effects().is_empty(), "asked once");

    // Linear's answer replaces the list and brings an issue that was not loaded.
    let mut fresh = state.issues[0].clone();
    fresh.id = "iss-eng-99".into();
    fresh.identifier = "ENG-99".into();
    let kept = state.issues[3].clone();
    state.apply_view_issues("view-bugs", vec![fresh, kept.clone()]);
    let mut ids = visible_ids(&state);
    ids.sort();
    let mut expected = vec!["iss-eng-99".to_string(), kept.id];
    expected.sort();
    assert_eq!(ids, expected);

    // A sync keeps the rail on the view and asks for it again.
    let storage = demo::load_demo_storage().expect("demo storage");
    sync_from(&mut state, &storage);
    assert_eq!(state.active_nav().label(), "Bugs");
    assert!(!visible_ids(&state).contains(&"iss-eng-99".to_string()));
    assert_eq!(state.take_effects().len(), 1);
}

#[test]
fn only_views_that_list_issues_reach_the_rail() {
    let storage = demo::load_demo_storage().expect("demo storage");
    let mut views = storage.list_custom_views().expect("views");
    views.push(CustomView {
        id: "view-roadmap".into(),
        name: "Roadmap".into(),
        model_name: "Project".into(),
        ..views[0].clone()
    });
    storage.replace_custom_views(&views).expect("replace views");

    let mut state = demo_state();
    go_to_view(&mut state, "Urgent");
    sync_from(&mut state, &storage);
    let names: Vec<String> = state
        .nav_items
        .iter()
        .filter(|nav| matches!(nav, NavItem::SavedView { .. }))
        .map(NavItem::label)
        .collect();
    assert_eq!(names, ["Bugs", "My issues", "Urgent"]);
    assert_eq!(state.active_nav().label(), "Urgent");
}
