use bitefoundry_tui_chrome::{ConfirmSpec, ListModalItem};

use super::overlays_projects::{CatalogDelete, CatalogForm, FormKind};
use crate::{
    models::{IssueAttachment, ProjectLink},
    service::documents::DocumentTarget,
    ui::{
        state::{DetailRequest, NavItem, OverlayState, PickerKind, TuiState, UiEffect, ViewMode},
        state_catalog::ProjectRequest,
    },
};

#[derive(Debug)]
pub(super) enum FormAction {
    AttachmentTitle { issue: String, id: String },
    ProjectLink { project: String, id: String },
    ProjectLabel(String),
}

impl FormAction {
    pub(super) fn submit(&self, state: &mut TuiState, name: String, extra: Option<String>) -> bool {
        match self {
            Self::AttachmentTitle { issue, id } => {
                state.push_detail(issue, DetailRequest::AttachmentTitle(id.clone(), name));
            }
            Self::ProjectLink { project, id } => {
                let Some(url) = extra else {
                    state.toast_warn("Enter a URL");
                    return false;
                };
                let link = ProjectLink {
                    id: id.clone(),
                    label: name,
                    url,
                };
                state.project_request(project.clone(), ProjectRequest::SaveLink(link));
            }
            Self::ProjectLabel(project) => {
                let request = ProjectRequest::CreateLabel(name, extra);
                state.project_request(project.clone(), request);
            }
        }
        true
    }
}

pub(crate) fn attachment_title_row(attachment: &IssueAttachment) -> (ListModalItem, String) {
    let item = ListModalItem::new(format!("Edit title: {}", attachment.title), "");
    (item, format!("edit:{}", attachment.id))
}

pub(super) fn project_link_rows(links: &[ProjectLink]) -> Vec<(String, ListModalItem)> {
    let mut rows = Vec::new();
    for link in links {
        rows.push((link.url.clone(), ListModalItem::new(&link.label, &link.url)));
        for (verb, title) in [("edit", "Edit"), ("delete", "Delete")] {
            let item = ListModalItem::new(format!("{title} {}", link.label), "");
            rows.push((format!("{verb}:{}", link.id), item));
        }
    }
    rows.push((String::new(), ListModalItem::new("+ Add external link", "")));
    rows
}

impl TuiState {
    fn v04_form(
        &mut self,
        action: FormAction,
        title: &'static str,
        fields: Vec<(&'static str, String)>,
    ) {
        let form = CatalogForm::new(FormKind::V04(action), title, fields);
        self.open_overlay(OverlayState::CatalogForm(form));
    }

    pub(crate) fn open_attachment_title(&mut self, issue: &str, id: &str) {
        let Some(extras) = self.extras_by_issue.get(issue) else {
            return;
        };
        if let Some(attachment) = extras.attachments.iter().find(|att| att.id == id) {
            let (issue, id) = (issue.into(), id.into());
            let fields = vec![("Title", attachment.title.clone())];
            let action = FormAction::AttachmentTitle { issue, id };
            self.v04_form(action, "Edit attachment title", fields);
        }
    }
    pub(super) fn open_issue_document(&mut self) {
        if let Some(issue) = self.detail_target() {
            let target = FormKind::Document(Some(DocumentTarget::Issue(issue.id)));
            let fields = vec![("Title", String::new())];
            let form = CatalogForm::new(target, "Create issue document", fields);
            self.open_overlay(OverlayState::CatalogForm(form));
        }
    }
    pub(super) fn open_project_label_form(&mut self, project: &str) {
        let action = FormAction::ProjectLabel(project.into());
        let fields = vec![("Name", String::new()), ("Color (hex)", String::new())];
        self.v04_form(action, "Create workspace project label", fields);
    }

    pub(super) fn pick_project_link_action(&mut self, project: &str, option: &str) {
        let (verb, value) = option.split_once(':').unwrap_or(("", option));
        if verb == "delete" {
            let target = CatalogDelete::Link(project.into(), value.into());
            let spec = ConfirmSpec::standard("Delete project link", "Remove this external link?");
            self.open_overlay(OverlayState::ConfirmCatalogDelete {
                target,
                spec,
                layout: Default::default(),
            });
            return;
        }
        let (id, label, url) = if verb == "edit" {
            let links = &self.project_extras[project].overview.external_links;
            let Some(link) = links.iter().find(|link| link.id == value).cloned() else {
                return;
            };
            (link.id, link.label, link.url)
        } else if option.is_empty() {
            Default::default()
        } else {
            self.push_effect(UiEffect::OpenUrl(option.into()));
            return;
        };
        let action = FormAction::ProjectLink {
            project: project.into(),
            id,
        };
        self.v04_form(
            action,
            "Project external link",
            vec![("Label", label), ("URL", url)],
        );
    }

    pub(super) fn apply_catalog_delete(&mut self, target: &CatalogDelete) {
        match target {
            CatalogDelete::Entry(catalog, id) => {
                self.catalog_archive_action(*catalog, id.clone(), false)
            }
            CatalogDelete::Link(project, id) => {
                let request = ProjectRequest::DeleteLink(id.clone());
                self.project_request(project.clone(), request);
            }
        }
    }

    pub(super) fn open_members_workload(&mut self) {
        let members = self
            .view_pref_storage
            .as_ref()
            .and_then(|storage| storage.cached_members_workload().ok())
            .unwrap_or_default();
        let rows = members
            .into_iter()
            .map(|member| {
                let status = if member.active { "active" } else { "inactive" };
                let count = member.cached_open_issues;
                let details = format!("{status} | cached_open_issues={count}");
                (ListModalItem::new(member.display_name, details), member.id)
            })
            .collect();
        self.open_picker(PickerKind::Members, "", "Members workload".into(), rows);
    }
    pub(super) fn show_member_issues(&mut self, id: &str) {
        self.jump_to_nav(|nav| matches!(nav, NavItem::AllIssues));
        self.view.set_assignee(id);
        self.set_view_layout(ViewMode::List);
    }
}
