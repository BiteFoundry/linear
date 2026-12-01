use linear_cli::{
    linear::documents::DocumentTarget,
    ui::{
        action::execute_action_id,
        filter_bar::FilterDim,
        registry::LinearActionId,
        state::{DetailRequest, OverlayState, UiEffect},
        state_catalog::ProjectRequest,
    },
};
use ratatui::crossterm::event::KeyCode;

use super::support::{buffer_to_text, demo_state, draw, press, type_keys};

#[test]
fn members_chord_opens_workload_and_filters_the_issue_list() {
    let mut state = demo_state();
    type_keys(&mut state, "gm");
    assert!(matches!(
        state.active_nav(),
        linear_cli::ui::state::NavItem::MyIssues
    ));
    type_keys(&mut state, "gu");
    let screen = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(screen.contains("Members workload"));
    assert!(screen.contains("cached_open_issues="));
    let OverlayState::ListPicker { option_ids, .. } = &state.overlay else {
        panic!("members picker")
    };
    let id = option_ids[0].clone();
    press(&mut state, KeyCode::Enter);
    assert_eq!(state.view.values(FilterDim::Assignee), [id.as_str()]);
    assert!(state
        .visible_issues()
        .iter()
        .all(|issue| issue.assignee_id.as_deref() == Some(&id)));
}

#[test]
fn deleting_project_link_requires_confirmation() {
    let mut state = demo_state();
    execute_action_id(&mut state, LinearActionId::GoProjects);
    type_keys(&mut state, "L");
    let OverlayState::ListPicker { option_ids, .. } = &state.overlay else {
        panic!("project link picker")
    };
    let row = option_ids
        .iter()
        .position(|option| option.starts_with("delete:"))
        .unwrap();
    for _ in 0..row {
        press(&mut state, KeyCode::Down);
    }
    state.take_effects();
    press(&mut state, KeyCode::Enter);
    assert!(matches!(
        state.overlay,
        OverlayState::ConfirmCatalogDelete { .. }
    ));
    assert!(state.take_effects().is_empty());
    let screen = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(screen.contains("Delete project link"));
    press(&mut state, KeyCode::Enter);
    assert!(matches!(
        state.take_effects().as_slice(),
        [UiEffect::Project {
            request: ProjectRequest::DeleteLink(_),
            ..
        }]
    ));
}

#[test]
fn attachment_title_form_uses_existing_attachment_picker() {
    let mut state = demo_state();
    state.select_issue("iss-eng-1");
    execute_action_id(&mut state, LinearActionId::OpenAttachments);
    let OverlayState::ListPicker { option_ids, .. } = &state.overlay else {
        panic!("attachment picker")
    };
    let row = option_ids
        .iter()
        .position(|option| option == "edit:att-1")
        .unwrap();
    for _ in 0..row {
        press(&mut state, KeyCode::Down);
    }
    press(&mut state, KeyCode::Enter);
    let screen = buffer_to_text(&draw(&mut state, 120, 36));
    assert!(screen.contains("Edit attachment title"));
    type_keys(&mut state, " (reviewed)");
    press(&mut state, KeyCode::Enter);
    assert!(
        matches!(state.take_effects().last(), Some(UiEffect::Detail {
        request: DetailRequest::AttachmentTitle(id, title), ..
    }) if id == "att-1" && title.ends_with(" (reviewed)"))
    );
}

#[test]
fn issue_document_links_appear_in_inspector_and_title_opens_editor() {
    let mut state = demo_state();
    state.select_issue("iss-eng-1");
    let mut document = state.documents[0].clone();
    document.title = "Linked implementation notes".into();
    document.url = "https://example.test/issue-doc".into();
    document.issue_id = Some("iss-eng-1".into());
    state.apply_document(document);
    let screen = buffer_to_text(&draw(&mut state, 120, 70));
    assert!(screen.contains("Issue documents"));
    assert!(screen.contains("Linked implementation notes"));
    assert!(screen.contains("example.test/issue-doc"));
    execute_action_id(&mut state, LinearActionId::CreateIssueDocument);
    type_keys(&mut state, "Followup");
    press(&mut state, KeyCode::Enter);
    assert!(
        matches!(state.take_effects().last(), Some(UiEffect::CreateDocumentInEditor(DocumentTarget::Issue(id), title))
        if id == "iss-eng-1" && title == "Followup")
    );
}
