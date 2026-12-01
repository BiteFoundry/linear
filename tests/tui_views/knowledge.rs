//! The Documents and Initiatives catalogs and the cycle switcher (Wave L2-2g).

use ratatui::crossterm::event::KeyCode;

use linear_cli::ui::{
    state::{FocusPane, NavItem, OverlayState, PickerKind, TuiState, UiEffect},
    state_catalog::Catalog,
    state_knowledge::DocumentRequest,
};

use crate::support::{buffer_to_text, demo_state, draw, press, type_keys};

fn documents_state() -> TuiState {
    let mut state = demo_state();
    type_keys(&mut state, "gd");
    assert_eq!(state.active_catalog(), Some(Catalog::Documents));
    assert_eq!(state.focus, FocusPane::Main);
    state
}

fn screen(state: &mut TuiState) -> String {
    buffer_to_text(&draw(state, 120, 36))
}

fn selected_title(state: &TuiState) -> String {
    state.selected_document().expect("a document").title.clone()
}

#[test]
fn snapshot_documents_view_120x36() {
    let mut state = documents_state();
    let buf = draw(&mut state, 120, 36);
    insta::assert_snapshot!("documents_view_120x36", buffer_to_text(&buf));
    assert!(!state.has_active_spinner());
    assert!(state.take_effects().is_empty());
}

#[test]
fn snapshot_initiatives_view_ascii_100x30() {
    let mut state = TuiState::new_demo("linear-dark", true, true);
    type_keys(&mut state, "gn");
    assert_eq!(state.active_catalog(), Some(Catalog::Initiatives));
    let buf = draw(&mut state, 100, 30);
    insta::assert_snapshot!("initiatives_view_ascii_100x30", buffer_to_text(&buf));
    assert!(!state.has_active_spinner());
}

#[test]
fn the_document_cursor_drives_the_inspector_and_search_reads_the_content() {
    let mut state = documents_state();
    assert_eq!(selected_title(&state), "Delta sync design");
    let text = screen(&mut state);
    assert!(text.contains("Project   Offline SQLite Sync"), "{text}");
    assert!(text.contains("Updated   2026-11-28"), "{text}");

    type_keys(&mut state, "G");
    assert_eq!(selected_title(&state), "팀 온보딩 가이드");
    let text = screen(&mut state);
    assert!(text.contains("Initiative"), "{text}");
    assert!(text.contains("linear login"), "{text}");

    // "칸반" is only in the body of the onboarding guide.
    type_keys(&mut state, "gg/");
    type_keys(&mut state, "칸반");
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.visible_documents().len(), 1);
    assert_eq!(selected_title(&state), "팀 온보딩 가이드");
}

#[test]
fn e_sends_the_document_to_the_editor_and_an_issue_description_elsewhere() {
    let mut state = documents_state();
    type_keys(&mut state, "je");
    let effects = state.take_effects();
    let [UiEffect::EditDocument {
        document_id,
        content,
    }] = effects.as_slice()
    else {
        panic!("one editor effect, got {effects:?}");
    };
    assert_eq!(document_id, "doc-kanban-spec");
    assert!(!content.trim().is_empty());

    let mut state = demo_state();
    type_keys(&mut state, "e");
    let effects = state.take_effects();
    assert!(
        matches!(effects.as_slice(), [UiEffect::EditExternal { .. }]),
        "{effects:?}"
    );
}

#[test]
fn a_document_without_its_body_is_not_opened_in_the_editor() {
    let mut state = documents_state();
    state.documents[0].content = None;
    type_keys(&mut state, "e");
    assert!(state.take_effects().is_empty());
    let text = screen(&mut state);
    assert!(
        text.contains("Press Enter to load the document first"),
        "{text}"
    );
}

#[test]
fn opening_a_document_refreshes_it_from_linear_when_signed_in() {
    let mut state = documents_state();
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.focus, FocusPane::Detail);
    assert!(
        state.take_effects().is_empty(),
        "the demo has nothing to ask"
    );

    let mut state = documents_state();
    state.demo_mode = false;
    type_keys(&mut state, "j");
    press(&mut state, KeyCode::Enter);
    let effects = state.take_effects();
    assert!(
        matches!(
            effects.as_slice(),
            [UiEffect::Document { document_id, request: DocumentRequest::Refresh }]
                if document_id == "doc-kanban-spec"
        ),
        "{effects:?}"
    );

    // Initiatives arrive with the sync; opening one asks for nothing.
    type_keys(&mut state, "gn");
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.focus, FocusPane::Detail);
    assert!(state.take_effects().is_empty());
}

#[test]
fn a_saved_document_replaces_what_the_inspector_shows() {
    let mut state = documents_state();
    let mut document = state.selected_document().expect("document").clone();
    document.content = Some("# Rewritten\n\nOnly **this** remains.".into());
    document.updated_at = "2026-12-01T09:00:00.000Z".into();
    state.apply_document(document);

    assert_eq!(state.documents.len(), 3);
    let text = screen(&mut state);
    assert!(text.contains("Only this remains."), "{text}");
    assert!(text.contains("Updated   2026-12-01"), "{text}");
}

#[test]
fn y_chords_copy_the_title_and_url_of_a_catalog_row() {
    let mut state = documents_state();
    type_keys(&mut state, "yu");
    let effects = state.take_effects();
    assert!(
        matches!(
            effects.first(),
            Some(UiEffect::CopyClipboard(url)) if url.ends_with("/document/doc-sync-design")
        ),
        "{effects:?}"
    );
    type_keys(&mut state, "gpyt");
    let effects = state.take_effects();
    assert!(
        matches!(
            effects.first(),
            Some(UiEffect::CopyClipboard(title)) if title == "Offline SQLite Sync"
        ),
        "{effects:?}"
    );
    // A catalog row has no identifier or branch to copy.
    type_keys(&mut state, "yi");
    assert!(state.take_effects().is_empty());
}

#[test]
fn an_initiative_lists_the_projects_it_groups() {
    let mut state = demo_state();
    type_keys(&mut state, "gn");
    let text = screen(&mut state);
    assert!(text.contains("Initiatives (2)"), "{text}");
    assert!(text.contains("Status    Planned"), "{text}");
    assert!(text.contains("Health    Not reported"), "{text}");
    assert!(text.contains("Projects (1)"), "{text}");
    assert!(text.contains("AI Agent MCP Suite"), "{text}");

    type_keys(&mut state, "j");
    assert_eq!(
        state.selected_initiative().expect("initiative").name,
        "Offline-first terminal"
    );
    let text = screen(&mut state);
    assert!(text.contains("Status    Active"), "{text}");
    assert!(text.contains("Health    On track"), "{text}");
    assert!(text.contains("Projects (2)"), "{text}");
    assert!(text.contains("Kanban Board & Drag"), "{text}");
}

fn cycle_ids(state: &TuiState) -> Vec<Option<String>> {
    let issues = state.visible_issues();
    issues.into_iter().map(|i| i.cycle_id).collect()
}

#[test]
fn the_cycle_switcher_shows_another_cycle_in_the_cycle_entry() {
    let mut state = demo_state();
    let moved = state.issues[0].id.clone();
    state.issues[0].cycle_id = Some("cyc-eng-13".into());

    type_keys(&mut state, "gv");
    let OverlayState::ListPicker {
        kind,
        state: picker,
        option_ids,
        ..
    } = &state.overlay
    else {
        panic!("g v opens the cycle switcher");
    };
    assert_eq!(*kind, PickerKind::CycleView);
    assert_eq!(picker.selected, 0, "the active cycles are shown first");
    assert_eq!(
        option_ids.as_slice(),
        ["", "cyc-eng-14", "cyc-eng-13", "cyc-des-14"]
    );
    let text = screen(&mut state);
    assert!(text.contains("ENG · Cycle 13 — Auth Hardening"), "{text}");
    assert!(text.contains("past · 11-09 → 11-23"), "{text}");
    assert!(text.contains("active · 11-23 → 12-07"), "{text}");

    type_keys(&mut state, "jj");
    press(&mut state, KeyCode::Enter);
    assert!(!state.overlay.is_open());
    assert_eq!(*state.active_nav(), NavItem::ActiveCycle);
    assert_eq!(state.cycle_view.as_deref(), Some("cyc-eng-13"));
    assert_eq!(cycle_ids(&state), [Some("cyc-eng-13".to_string())]);
    assert_eq!(state.selected_issue().expect("issue").id, moved);
    let text = screen(&mut state);
    assert!(
        text.contains("ENG · Cycle 13 — Auth Hardening (1)"),
        "{text}"
    );

    // The switcher reopens on the cycle shown; its first row goes back to the active ones.
    type_keys(&mut state, "gv");
    let OverlayState::ListPicker { state: picker, .. } = &state.overlay else {
        panic!("g v opens the cycle switcher");
    };
    assert_eq!(picker.selected, 2);
    type_keys(&mut state, "kk");
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.cycle_view, None);
    assert!(screen(&mut state).contains("Active Cycle ("));
    assert!(cycle_ids(&state)
        .iter()
        .all(|id| id.as_deref() != Some("cyc-eng-13")));
}

#[test]
fn brackets_step_through_the_cycles_of_one_team() {
    let mut state = demo_state();
    type_keys(&mut state, "[");
    assert_eq!(*state.active_nav(), NavItem::ActiveCycle);
    assert_eq!(state.cycle_view.as_deref(), Some("cyc-eng-13"));
    type_keys(&mut state, "[");
    assert_eq!(state.cycle_view.as_deref(), Some("cyc-eng-13"));
    assert!(screen(&mut state).contains("No earlier cycle"));

    type_keys(&mut state, "]");
    assert_eq!(state.cycle_view.as_deref(), Some("cyc-eng-14"));
    type_keys(&mut state, "]");
    assert_eq!(state.cycle_view.as_deref(), Some("cyc-eng-14"));
    assert!(screen(&mut state).contains("No later cycle"));
    assert!(cycle_ids(&state)
        .iter()
        .all(|id| id.as_deref() == Some("cyc-eng-14")));
}

#[test]
fn a_drop_on_the_cycle_entry_goes_to_the_cycle_it_shows() {
    let mut state = demo_state();
    let active = |state: &TuiState, team: &str| state.drop_cycle_for_team(team).map(|c| c.id);
    assert_eq!(active(&state, "team-eng").as_deref(), Some("cyc-eng-14"));

    state.view_cycle("cyc-eng-13");
    assert_eq!(active(&state, "team-eng").as_deref(), Some("cyc-eng-13"));
    // A cycle belongs to one team: an issue of another team keeps going to its active one.
    assert_eq!(active(&state, "team-des").as_deref(), Some("cyc-des-14"));
}

#[test]
fn new_document_selects_a_project_and_opens_the_editor() {
    let mut state = documents_state();
    type_keys(&mut state, "cLaunch plan");
    press(&mut state, KeyCode::Tab);
    press(&mut state, KeyCode::Right);
    let screen = screen(&mut state);
    assert!(screen.contains("Create document"));
    assert!(screen.contains("Kanban Board"));
    insta::assert_snapshot!("create_document_120x36", screen);
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::CreateDocumentInEditor(linear_cli::linear::documents::DocumentTarget::Project(id), title)] if title == "Launch plan" && id == "proj-kanban"));
}

#[test]
fn document_delete_shows_one_confirmation_and_restore_uses_the_palette() {
    let mut state = documents_state();
    type_keys(&mut state, "X");
    let text = screen(&mut state);
    assert!(text.contains("Delete document Delta sync design?"));
    insta::assert_snapshot!("delete_document_120x36", text);
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::Document { document_id, request: DocumentRequest::Delete }] if document_id == "doc-sync-design"));

    state.open_command_palette();
    type_keys(&mut state, "Restore document");
    press(&mut state, KeyCode::Enter);
    type_keys(&mut state, "Delta sync design");
    press(&mut state, KeyCode::Enter);
    assert!(matches!(state.take_effects().as_slice(),
        [UiEffect::Document { document_id, request: DocumentRequest::Restore }] if document_id == "Delta sync design"));
}
