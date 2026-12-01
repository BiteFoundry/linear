//! The Projects catalog (Wave L2-2f).

use ratatui::crossterm::event::{KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use linear_cli::{
    models::{ProjectDetail, ProjectHealth, ProjectUpdate},
    ui::{
        action::handle_mouse_event,
        hitmap::HitTarget,
        projects_view::progress_bar,
        state::{FocusPane, OverlayState, TuiState, UiEffect},
        state_catalog::{Catalog, ProjectRequest},
    },
};

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

fn projects_state() -> TuiState {
    let mut state = demo_state();
    type_keys(&mut state, "gp");
    assert_eq!(state.active_catalog(), Some(Catalog::Projects));
    assert_eq!(state.focus, FocusPane::Main);
    state
}

fn selected_name(state: &TuiState) -> String {
    state.selected_project().expect("a project").name.clone()
}

#[test]
fn snapshot_projects_view_120x36() {
    let mut state = projects_state();
    let buf = draw(&mut state, 120, 36);
    insta::assert_snapshot!("projects_view_120x36", buffer_to_text(&buf));
    assert!(!state.has_active_spinner());
    assert!(state.take_effects().is_empty());
}

#[test]
fn snapshot_projects_view_ascii_80x24() {
    let mut state = TuiState::new_demo("linear-dark", true, true);
    type_keys(&mut state, "gpj");
    let buf = draw(&mut state, 80, 24);
    insta::assert_snapshot!("projects_view_ascii_80x24", buffer_to_text(&buf));
}

#[test]
fn cursor_moves_through_projects_and_the_inspector_follows() {
    let mut state = projects_state();
    assert_eq!(selected_name(&state), "Offline SQLite Sync");
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("Milestones (3)"), "{text}");
    assert!(text.contains("Updates (2)  [u: post]"), "{text}");

    type_keys(&mut state, "j");
    assert_eq!(selected_name(&state), "Kanban Board & Drag-Drop");
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("Health    At risk"), "{text}");
    assert!(text.contains("Drag and drop"), "{text}");

    type_keys(&mut state, "G");
    assert_eq!(selected_name(&state), "AI Agent MCP Suite");
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("No milestones or updates loaded."), "{text}");
    type_keys(&mut state, "jgg");
    assert_eq!(selected_name(&state), "Offline SQLite Sync");

    // The search narrows the list; the cursor stays inside it.
    type_keys(&mut state, "G/");
    type_keys(&mut state, "kanban");
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.visible_projects().len(), 1);
    assert_eq!(selected_name(&state), "Kanban Board & Drag-Drop");
}

#[test]
fn issue_keys_find_no_issue_in_the_projects_view() {
    let mut state = projects_state();
    assert!(state.selected_issue().is_none());
    for key in ["s", "p", "a", "m", "x", "f", "o", " "] {
        type_keys(&mut state, key);
        assert!(!state.overlay.is_open(), "{key} opened an overlay");
    }
    assert!(state.take_effects().is_empty());
    assert!(state.marked_issues().is_empty());
}

#[test]
fn u_posts_a_status_update_with_the_chosen_health() {
    let mut state = projects_state();
    type_keys(&mut state, "u");
    let OverlayState::ListPicker { state: picker, .. } = &state.overlay else {
        panic!("u opens the health picker");
    };
    // The picker opens on the health the project reports now.
    assert_eq!(picker.selected, 0);

    type_keys(&mut state, "j");
    press(&mut state, KeyCode::Enter);
    let text = buffer_to_text(&draw(&mut state, 100, 30));
    assert!(text.contains("Update on Offline SQLite Sync"), "{text}");
    assert!(text.contains("Health: At risk"), "{text}");

    // An empty update is not posted.
    press(&mut state, KeyCode::Enter);
    assert!(state.overlay.is_open());
    type_keys(&mut state, "FTS5 review slipped a week");
    press(&mut state, KeyCode::Enter);
    assert!(!state.overlay.is_open());
    let effects = state.take_effects();
    let [UiEffect::Project {
        project_id,
        request,
    }] = effects.as_slice()
    else {
        panic!("one project effect, got {effects:?}");
    };
    assert_eq!(project_id, "proj-sqlite");
    assert_eq!(
        *request,
        ProjectRequest::PostUpdate {
            body: "FTS5 review slipped a week".into(),
            health: Some(ProjectHealth::AtRisk),
        }
    );
}

#[test]
fn u_outside_the_projects_view_only_explains() {
    let mut state = demo_state();
    type_keys(&mut state, "u");
    assert!(!state.overlay.is_open());
    assert!(state.take_effects().is_empty());
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("Open Projects first (g p)"), "{text}");
}

#[test]
fn a_project_answer_replaces_what_the_inspector_shows() {
    let mut state = projects_state();
    let mut project = state.selected_project().expect("project").clone();
    project.health = Some(ProjectHealth::OffTrack);
    project.progress = 0.8;
    let update = ProjectUpdate {
        id: "pupd-new".into(),
        project_id: project.id.clone(),
        body: "Blocked on the **schema migration**.".into(),
        health: Some(ProjectHealth::OffTrack),
        user_name: Some("Sam Taylor".into()),
        created_at: "2026-12-01T09:00:00Z".into(),
        url: None,
    };
    state.apply_project_detail(ProjectDetail {
        project,
        milestones: Vec::new(),
        updates: vec![update],
    });

    assert_eq!(selected_name(&state), "Offline SQLite Sync");
    let text = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(text.contains("Health    Off track"), "{text}");
    assert!(
        text.contains("Off track · Sam Taylor · 2026-12-01"),
        "{text}"
    );
    assert!(text.contains("Blocked on the schema migration."), "{text}");
    assert!(!text.contains("Milestones ("), "{text}");
    assert!(text.contains(&progress_bar(0.8, 8, false)), "{text}");
}

#[test]
fn opening_a_project_refreshes_it_from_linear_when_signed_in() {
    let mut state = projects_state();
    type_keys(&mut state, "j");
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.focus, FocusPane::Detail);
    assert!(
        state.take_effects().is_empty(),
        "the demo has nothing to ask"
    );

    let mut state = projects_state();
    state.demo_mode = false;
    type_keys(&mut state, "j");
    press(&mut state, KeyCode::Enter);
    let effects = state.take_effects();
    assert!(
        matches!(
            effects.as_slice(),
            [UiEffect::Project { project_id, request: ProjectRequest::Refresh }]
                if project_id == "proj-kanban"
        ),
        "{effects:?}"
    );
}

#[test]
fn clicking_a_project_row_selects_it() {
    let mut state = projects_state();
    let _ = draw(&mut state, 120, 36);
    let rect = state
        .hitmap
        .find_rect(|t| *t == HitTarget::CatalogRow(2))
        .expect("third project row");
    let event = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x + 4,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    };
    let _ = handle_mouse_event(&mut state, event, None);
    assert_eq!(selected_name(&state), "AI Agent MCP Suite");
}

#[test]
fn progress_bar_fills_by_share() {
    assert_eq!(progress_bar(0.0, 4, true), "----   0%");
    assert_eq!(progress_bar(0.5, 4, true), "##--  50%");
    assert_eq!(progress_bar(1.7, 4, false), "████ 100%");
}
