use linear_cli::{
    models::{Favorite, FavoriteKind},
    service::LinearService,
    tui::effects::{apply_async_result, AsyncResult},
    ui::{
        action::handle_mouse_event,
        filter_bar::FilterDim,
        hitmap::HitTarget,
        state::{FocusPane, NavItem, OverlayState, PromptKind, TuiState, UiEffect},
        state_catalog::Catalog,
        state_favorites::{ViewAction, ViewChange},
    },
};
use ratatui::crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use serde_json::json;

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

fn click(state: &mut TuiState, target: HitTarget) {
    let rect = state.hitmap.find_rect(|hit| *hit == target).unwrap();
    let event = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    };
    handle_mouse_event(state, event, None);
}

fn shows_team(item: &NavItem, team: &str) -> bool {
    matches!(item, NavItem::Team { key, .. } if key == team)
}

#[test]
fn my_issues_tabs_switch_by_key_and_mouse_and_show_distinct_totals() {
    let mut state = demo_state();
    state.jump_to_nav(|n| *n == NavItem::MyIssues);
    assert!(state
        .visible_issues()
        .iter()
        .all(|i| i.assignee_id.as_deref() == Some("usr-alex")));
    type_keys(&mut state, "]");
    let created = state.visible_issues();
    assert!(created
        .iter()
        .all(|i| i.creator_id.as_deref() == Some("usr-alex")));
    assert!(created
        .iter()
        .any(|i| i.assignee_id.as_deref() != Some("usr-alex")));
    draw(&mut state, 120, 30);
    click(&mut state, HitTarget::MyIssuesTab(2));
    let subscribed = state.visible_issues();
    assert!(
        !subscribed.is_empty()
            && subscribed
                .iter()
                .all(|i| i.subscriber_ids.contains(&"usr-alex".into()))
    );
    let compact = buffer_to_text(&draw(&mut state, 120, 30));
    assert!(compact.contains("Assigned (5) | Created (13) | Subscribed (6)"));
    assert!(!compact.contains("[ ] switch"));
    let text = buffer_to_text(&draw(&mut state, 140, 30));
    assert!(text.contains("Assigned (5) | Created (13) | Subscribed (6)  [ ] switch"));
    insta::assert_snapshot!("my_issues_tabs_and_favorites", text);
    type_keys(&mut state, "[");
    assert_eq!(state.my_issues_tab, 1);
    type_keys(&mut state, "?");
    for width in [80, 120] {
        let help = buffer_to_text(&draw(&mut state, width, 24));
        assert!(help.contains("Prev tab (My Issues) / cycle"));
        assert!(help.contains("Next tab (My Issues) / cycle"));
    }
}

#[tokio::test]
async fn selects_favorites_and_toggles_star_for_issues_and_views() {
    let mut state = demo_state();
    draw(&mut state, 120, 30);
    let favorite = state
        .nav_items
        .iter()
        .position(|item| matches!(item, NavItem::Favorite { id, .. } if id == "fav-proj-kanban"))
        .unwrap();
    click(&mut state, HitTarget::NavRow(favorite));
    assert_eq!(state.active_catalog(), Some(Catalog::Projects));
    assert_eq!(state.selected_project().unwrap().id, "proj-kanban");
    assert_eq!(state.focus, FocusPane::Detail);
    type_keys(&mut state, "*");
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::ManageView(ViewAction::Unfavorite(id))] if id == "fav-proj-kanban"));

    state.jump_to_nav(|item| matches!(item, NavItem::Favorite { id, .. } if id == "fav-view-bugs"));
    state.focus = FocusPane::Nav;
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.active_nav(), NavItem::SavedView { id, .. } if id == "view-bugs"));
    state.focus = FocusPane::Nav;
    type_keys(&mut state, "*");
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::ManageView(ViewAction::Unfavorite(id))] if id == "fav-view-bugs"));

    state.jump_to_nav(|n| *n == NavItem::AllIssues);
    state.focus = FocusPane::Main;
    let expected = state.selected_issue().unwrap().id;
    type_keys(&mut state, "*");
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::ManageView(ViewAction::Favorite(FavoriteKind::Issue, id))] if *id == expected));
    let service = LinearService::demo().unwrap();
    let added = service
        .add_favorite(FavoriteKind::Issue, &expected)
        .await
        .unwrap();
    let favorite_id = added.id.clone();
    commit_change(&mut state, ViewChange::AddedFavorite(added));
    state.jump_to_nav(|item| matches!(item, NavItem::Favorite { id, .. } if *id == favorite_id));
    state.focus = FocusPane::Nav;
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::ManageView(ViewAction::OpenIssue(id))] if *id == expected));
    let issue = service.get_issue(&expected).await.unwrap().issue;
    commit_change(&mut state, ViewChange::OpenIssue(Box::new(issue)));
    assert_eq!(state.selected_issue().unwrap().id, expected);
    assert_eq!(state.focus, FocusPane::Detail);
}

#[test]
fn document_cycle_and_team_favorites_open_their_targets() {
    let mut state = demo_state();
    state.favorites.extend([
        Favorite {
            id: "fav-doc".into(),
            label: "Sync design".into(),
            document_id: Some("doc-sync-design".into()),
            ..Default::default()
        },
        Favorite {
            id: "fav-cycle".into(),
            label: "Old cycle".into(),
            cycle_id: Some("cyc-eng-13".into()),
            ..Default::default()
        },
        Favorite {
            id: "fav-team".into(),
            label: "Engineering".into(),
            team_id: Some("team-eng".into()),
            ..Default::default()
        },
    ]);
    state.rebuild_nav_items();
    let open = |state: &mut TuiState, favorite: &str| {
        state.jump_to_nav(|item| matches!(item, NavItem::Favorite { id, .. } if id == favorite));
        state.focus = FocusPane::Nav;
        press(state, KeyCode::Enter);
    };
    open(&mut state, "fav-doc");
    assert_eq!(state.active_catalog(), Some(Catalog::Documents));
    assert_eq!(state.selected_document().unwrap().id, "doc-sync-design");
    open(&mut state, "fav-cycle");
    assert_eq!(state.viewed_cycle().unwrap().id, "cyc-eng-13");
    assert_eq!(state.active_nav(), &NavItem::ActiveCycle);
    open(&mut state, "fav-team");
    assert!(shows_team(state.active_nav(), "ENG"));
}

fn commit_change(state: &mut TuiState, change: ViewChange) {
    apply_async_result(
        state,
        &mut None,
        AsyncResult::ViewChanged(Ok(Box::new(change))),
    );
}

#[tokio::test]
async fn saves_overwrites_and_confirms_deleting_saved_filter() {
    let mut state = demo_state();
    let service = LinearService::demo().unwrap();
    state.toggle_filter(FilterDim::Priority, "1");
    state.toggle_filter(FilterDim::Status, "started");
    type_keys(&mut state, "V");
    assert!(matches!(&state.overlay, OverlayState::Prompt(p) if p.kind == PromptKind::ViewName));
    insta::assert_snapshot!(
        "save_view_prompt",
        buffer_to_text(&draw(&mut state, 100, 25))
    );
    type_keys(&mut state, "Urgent work");
    press(&mut state, KeyCode::Enter);
    let [UiEffect::ManageView(ViewAction::Save(name, team, filter))] =
        <Vec<UiEffect> as TryInto<[UiEffect; 1]>>::try_into(state.take_effects()).unwrap()
    else {
        panic!("save action missing");
    };
    assert_eq!(
        filter,
        json!({"priority":{"in":[1]},"state":{"type":{"in":["started"]}}})
    );
    let saved = service
        .create_custom_view(&name, team.as_deref(), filter, false)
        .await
        .unwrap();
    let id = saved.id.clone();
    commit_change(&mut state, ViewChange::Saved(saved));
    assert!(matches!(state.active_nav(), NavItem::SavedView { id: target, .. } if *target == id));
    assert!(
        matches!(state.take_effects().as_slice(), [UiEffect::LoadView { view_id }] if *view_id == id)
    );

    type_keys(&mut state, "V");
    press(&mut state, KeyCode::Down);
    press(&mut state, KeyCode::Enter);
    assert!(matches!(&state.overlay, OverlayState::Prompt(p) if p.kind == PromptKind::ViewName));
    press(&mut state, KeyCode::Esc);

    state.toggle_filter(FilterDim::Priority, "2");
    type_keys(&mut state, "V");
    let OverlayState::ListPicker { state: picker, .. } = &state.overlay else {
        panic!("view picker missing")
    };
    assert_eq!(picker.items.len(), 2);
    press(&mut state, KeyCode::Enter);
    let effects = state.take_effects();
    let [UiEffect::ManageView(ViewAction::Overwrite(target, filter))] = effects.as_slice() else {
        panic!("overwrite action missing");
    };
    let updated = service
        .update_custom_view(target, None, Some(filter.clone()))
        .await
        .unwrap();
    assert!(service
        .get_view_issues(target)
        .await
        .unwrap()
        .iter()
        .all(|i| i.priority == 2));
    commit_change(&mut state, ViewChange::Saved(updated));
    state.take_effects();

    state.focus = FocusPane::Nav;
    type_keys(&mut state, "X");
    assert!(
        matches!(&state.overlay, OverlayState::ConfirmDeleteView { view_id, .. } if *view_id == id)
    );
    press(&mut state, KeyCode::Esc);
    assert!(state.take_effects().is_empty());
    type_keys(&mut state, "Xy");
    assert!(
        matches!(state.take_effects().as_slice(), [UiEffect::ManageView(ViewAction::Delete(view_id))] if *view_id == id)
    );
    service.delete_custom_view(&id).await.unwrap();
    commit_change(&mut state, ViewChange::Deleted(id.clone()));
    assert!(!state
        .nav_items
        .iter()
        .any(|item| matches!(item, NavItem::SavedView { id: target, .. } if *target == id)));
}

#[test]
fn team_scope_hides_disabled_entries_and_cycle_scope_renders() {
    let mut state = demo_state();
    for team in &mut state.teams {
        if team.key == "DES" {
            team.cycles_enabled = false;
            team.triage_enabled = false;
        }
    }
    state.jump_to_nav(|n| shows_team(n, "DES"));
    let text = buffer_to_text(&draw(&mut state, 120, 30));
    assert!(!state.nav_items.contains(&NavItem::ActiveCycle));
    assert!(!state.nav_items.contains(&NavItem::Triage));
    type_keys(&mut state, "C");
    assert!(matches!(state.overlay, OverlayState::None));
    let toast = buffer_to_text(&draw(&mut state, 120, 30));
    assert!(toast.contains("Cycles are disabled for this team selection"));
    insta::assert_snapshot!("team_activities_disabled", text);

    state.jump_to_nav(|n| shows_team(n, "ENG"));
    assert!(state.nav_items.contains(&NavItem::ActiveCycle));
    assert!(state.nav_items.contains(&NavItem::Triage));
    state.view_cycle("cyc-eng-14");
    let text = buffer_to_text(&draw(&mut state, 120, 30));
    assert!(text.contains(" Scope  "));
    assert!(text.contains(" Done   "));
    assert!(text.contains("65%"));
    assert!(text.contains('\u{2588}'));
    insta::assert_snapshot!("cycle_scope_graph", text);

    let mut state = TuiState::new_demo("linear-dark", false, true);
    state.view_cycle("cyc-eng-14");
    let text = buffer_to_text(&draw(&mut state, 120, 24));
    assert!(text
        .lines()
        .any(|line| line.contains(" Scope  ") && line.contains('#')));
    assert!(!text.contains('\u{2588}'));
}
