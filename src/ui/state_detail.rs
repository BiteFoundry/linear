//! Inspector state on [`TuiState`]: cached issue details, the property prompt, and the
//! relation, attachment, comment, and reaction pickers.

use std::collections::{HashMap, HashSet};

use bitefoundry_tui_chrome::{truncate_width, ConfirmSpec, ListModalItem, ListModalState};

use crate::{
    models::{
        IssueDetail, IssueRelationKind, LinearComment, LinearDocument, LinearInitiative,
        LinearIssue,
    },
    service::{resolve::parse_due_date, CreateIssueRequest, UpdateIssueRequest},
    storage::Storage,
    ui::state::{
        CommentModal, CommentTarget, DetailRequest, FocusPane, IssueExtras, NavItem, OverlayState,
        PickerKind, PromptKind, PromptModal, TuiState, UiEffect, ViewMode,
    },
    ui::state_catalog::ProjectExtras,
    ui::state_knowledge::load_documents,
    ui::state_views::SavedViews,
};

/// Reactions offered by the picker: the emoji sent to Linear and the shortcode it stores.
const REACTIONS: &[(&str, &str)] = &[
    ("👍", "+1"),
    ("🎉", "tada"),
    ("❤️", "heart"),
    ("👀", "eyes"),
    ("🚀", "rocket"),
    ("😄", "smile"),
];

/// Relation kinds offered by the picker, read from the open issue's side.
const RELATION_KINDS: [IssueRelationKind; 4] = [
    IssueRelationKind::Blocks,
    IssueRelationKind::BlockedBy,
    IssueRelationKind::Related,
    IssueRelationKind::DuplicateOf,
];

/// What the cache holds beside the issues themselves: their comments and extras, keyed by
/// issue id, the saved views, the milestones and updates of projects, by project id, and
/// the documents and initiatives.
#[derive(Debug, Default)]
pub struct CachedDetails {
    pub comments: HashMap<String, Vec<LinearComment>>,
    pub extras: HashMap<String, IssueExtras>,
    pub views: SavedViews,
    pub favorites: Vec<crate::models::Favorite>,
    pub projects: HashMap<String, ProjectExtras>,
    pub documents: Vec<LinearDocument>,
    pub initiatives: Vec<LinearInitiative>,
}

impl CachedDetails {
    /// Reads what the cache holds for `issues`; issues it holds nothing for are left out.
    #[must_use]
    pub fn load(storage: &Storage, issues: &[LinearIssue]) -> Self {
        let mut out = Self {
            views: SavedViews::load(storage),
            favorites: storage.list_favorites().unwrap_or_default(),
            projects: ProjectExtras::load_all(storage),
            documents: load_documents(storage),
            initiatives: storage.list_initiatives().unwrap_or_default(),
            ..Self::default()
        };
        let Ok((mut comments, (mut relations, mut attachments, mut reactions, mut truncated))) =
            storage.all_comments_and_extras()
        else {
            return out;
        };
        for issue in issues {
            if let Some(comments) = comments.remove(&issue.id) {
                out.comments.insert(issue.id.clone(), comments);
            }
            let extras = IssueExtras {
                truncated_collections: truncated.remove(&issue.id).unwrap_or_default(),
                relations: relations.remove(&issue.id).unwrap_or_default(),
                attachments: attachments.remove(&issue.id).unwrap_or_default(),
                reactions: reactions.remove(&issue.id).unwrap_or_default(),
            };
            if extras != IssueExtras::default() {
                out.extras.insert(issue.id.clone(), extras);
            }
        }
        out
    }
}

impl DetailRequest {
    /// Toast shown once the request landed; a plain refresh stays quiet.
    #[must_use]
    pub const fn done_message(&self) -> Option<&'static str> {
        match self {
            Self::Refresh => None,
            Self::Link { .. } => Some("Relation added"),
            Self::Unlink { .. } => Some("Relation removed"),
            Self::Reply { .. } => Some("Reply posted"),
            Self::EditComment { .. } => Some("Comment updated"),
            Self::DeleteComment { .. } => Some("Comment deleted"),
            Self::SetCommentResolved { resolved: true, .. } => Some("Thread resolved"),
            Self::SetCommentResolved {
                resolved: false, ..
            } => Some("Thread reopened"),
            Self::AttachFile(_) => Some("File attached"),
            Self::AttachmentTitle(..) => Some("Attachment renamed"),
            Self::AttachUrl(_) => Some("URL attached"),
            Self::React { .. } => Some("Reaction added"),
            Self::Unreact { .. } => Some("Reaction removed"),
        }
    }
}

/// `Author · YYYY-MM-DD` heading of a comment.
#[must_use]
pub fn comment_heading(comment: &LinearComment) -> String {
    let author = comment.user_name.as_deref().unwrap_or("Unknown");
    let date = comment.created_at.get(..10).unwrap_or(&comment.created_at);
    format!("{author} · {date}")
}

fn first_line(body: &str) -> String {
    truncate_width(body.lines().next().unwrap_or_default(), 48)
}

impl TuiState {
    /// Replaces everything known about one issue with a detail read from the cache.
    pub fn apply_issue_detail(&mut self, detail: IssueDetail) {
        let id = detail.issue.id.clone();
        let selected = self.selected_issue().map(|i| i.id);
        let complete = !detail.truncated_collections.iter().any(|c| c == "children");
        let children: HashSet<_> = detail.sub_issues.iter().map(|i| &i.id).collect();
        self.issues.retain_mut(|issue| {
            if children.contains(&issue.id) {
                return false;
            }
            if complete && !issue.archived && issue.parent_id.as_ref() == Some(&id) {
                issue.parent_id = None;
                issue.parent_identifier = None;
                issue.sub_issue_sort_order = None;
            }
            true
        });
        self.issues.extend(detail.sub_issues);
        self.comments_by_issue.insert(id.clone(), detail.comments);
        self.extras_by_issue.insert(
            id,
            IssueExtras {
                truncated_collections: detail.truncated_collections,
                relations: detail.relations,
                attachments: detail.attachments,
                reactions: detail.reactions,
            },
        );
        self.upsert_issue_in_memory(detail.issue);
        self.reselect(selected);
    }

    /// Moves focus to the inspector and, when signed in, re-reads the selected issue from
    /// Linear: relations, attachments, and reactions are only fetched for opened issues.
    pub fn open_selected_issue(&mut self) {
        self.focus = FocusPane::Detail;
        if self.demo_mode {
            return;
        }
        if let Some(issue) = self.selected_issue() {
            self.push_detail(&issue.id, DetailRequest::Refresh);
        }
    }

    /// Selects `issue_id` in the main pane, switching to All Issues when the current
    /// filter hides it.
    pub fn select_issue(&mut self, issue_id: &str) {
        let visible = |st: &Self| st.visible_issues().iter().any(|i| i.id == issue_id);
        if !self.issue_list_active() || !visible(self) {
            self.search_query.clear();
            self.jump_to_nav(|n| matches!(n, NavItem::AllIssues));
        }
        self.select_visible_issue(issue_id);
        self.detail_scroll = 0;
    }

    /// Moves the issue cursor within the active view without leaving its filters.
    pub(crate) fn select_visible_issue(&mut self, issue_id: &str) {
        match self.view_mode {
            ViewMode::List => {
                if let Some(idx) = self.visible_issues().iter().position(|i| i.id == issue_id) {
                    self.selected_issue_idx = idx;
                    self.list_follow_selection = true;
                }
            }
            ViewMode::Board => {
                for (col_idx, col) in self.board_columns().iter().enumerate() {
                    if let Some(row) = col.issues.iter().position(|i| i.id == issue_id) {
                        self.board_col = col_idx;
                        self.board_row = row;
                        break;
                    }
                }
            }
        }
    }

    pub(super) fn push_detail(&mut self, issue_id: &str, request: DetailRequest) {
        self.push_effect(UiEffect::Detail {
            draft: None,
            issue_id: issue_id.to_string(),
            request,
        });
    }

    pub(super) fn open_picker(
        &mut self,
        kind: PickerKind,
        issue_id: &str,
        title: String,
        rows: Vec<(ListModalItem, String)>,
    ) {
        let (items, option_ids) = rows.into_iter().unzip();
        self.open_overlay(OverlayState::ListPicker {
            kind,
            issue_id: issue_id.to_string(),
            state: ListModalState::new(title, items).with_numbered(true),
            option_ids,
        });
    }

    /// The selected issue, or a toast saying there is none.
    pub(super) fn detail_target(&mut self) -> Option<LinearIssue> {
        let issue = self.selected_issue();
        if issue.is_none() {
            self.toast_warn("No issue selected");
        }
        issue
    }

    /// Opens the one-line prompt for a property of the selected issue.
    pub fn open_prompt(&mut self, kind: PromptKind) {
        // Due date reaches every marked issue; the other prompts are about one.
        let batch = kind == PromptKind::DueDate;
        let marked = self.action_issue().filter(|_| batch);
        let Some(issue) = marked.or_else(|| self.detail_target()) else {
            return;
        };
        let identifier = if batch {
            self.batch_label(&issue)
        } else {
            issue.identifier.clone()
        };
        let value = match kind {
            PromptKind::DueDate => issue.due_date.unwrap_or_default(),
            PromptKind::SubIssue
            | PromptKind::Relate(_)
            | PromptKind::Reminder
            | PromptKind::RestoreIssue
            | PromptKind::RestoreCatalog(_)
            | PromptKind::AttachFile
            | PromptKind::AttachUrl
            | PromptKind::ViewName => String::new(),
        };
        self.open_overlay(OverlayState::Prompt(PromptModal {
            kind,
            issue_id: issue.id,
            identifier,
            value,
        }));
    }

    /// Applies a submitted prompt. Returns `false` when the value was rejected, so the
    /// prompt stays open.
    pub fn submit_prompt(&mut self, modal: &PromptModal) -> bool {
        let value = modal.value.trim();
        match modal.kind {
            PromptKind::DueDate => {
                if let Err(err) = parse_due_date(Some(value)) {
                    self.toast_warn(err.to_string());
                    return false;
                }
                let summary = if value.is_empty() {
                    "Cleared due date".to_string()
                } else {
                    format!("Due {value}")
                };
                let patch = UpdateIssueRequest {
                    due_date: Some(value.to_string()),
                    ..Default::default()
                };
                self.update_issues(&modal.issue_id, summary, |_, _| Some(patch.clone()));
            }
            PromptKind::ViewName => {
                if value.is_empty() {
                    return false;
                }
                self.save_new_view(value);
            }
            PromptKind::RestoreCatalog(catalog) => {
                if value.is_empty() {
                    return false;
                }
                self.catalog_archive_action(catalog, value.to_string(), true);
            }
            PromptKind::Reminder | PromptKind::RestoreIssue => {
                return self.submit_issue_op_prompt(modal)
            }
            PromptKind::AttachFile | PromptKind::AttachUrl => {
                return self.submit_attachment(modal);
            }
            PromptKind::SubIssue => {
                let Some(parent) = self.issues.iter().find(|i| i.id == modal.issue_id) else {
                    return true;
                };
                if value.is_empty() {
                    self.toast_warn("Sub-issue title is required");
                    return false;
                }
                let request = CreateIssueRequest {
                    team: parent.team_key.clone(),
                    title: value.to_string(),
                    parent: Some(parent.id.clone()),
                    ..Default::default()
                };
                self.push_effect(UiEffect::CreateIssue(request, None));
                self.toast_info(format!("Creating sub-issue of {}", modal.identifier));
            }
            PromptKind::Relate(kind) => {
                if value.is_empty() {
                    self.toast_warn("Enter an issue identifier, e.g. ENG-12");
                    return false;
                }
                let other = value.to_string();
                self.push_detail(&modal.issue_id, DetailRequest::Link { kind, other });
            }
        }
        true
    }

    /// Opens the picker that adds a relation to the selected issue or removes one.
    pub fn open_relation_picker(&mut self) {
        let Some(issue) = self.detail_target() else {
            return;
        };
        let mut rows: Vec<(ListModalItem, String)> = RELATION_KINDS
            .iter()
            .map(|kind| {
                let label = format!("{}…", kind.label());
                (ListModalItem::new(label, "add"), kind.as_str().to_string())
            })
            .collect();
        if let Some(extras) = self.extras_by_issue.get(&issue.id) {
            for rel in &extras.relations {
                let label = format!("{} {}", rel.kind.label(), rel.other_identifier);
                rows.push((
                    ListModalItem::new(label, "remove"),
                    format!("unlink:{}", rel.id),
                ));
            }
        }
        let title = format!("Relations · {}", issue.identifier);
        self.open_picker(PickerKind::Relation, &issue.id, title, rows);
    }

    /// Opens the picker listing the selected issue's attachments.
    pub fn open_attachment_picker(&mut self) {
        let Some(issue) = self.detail_target() else {
            return;
        };
        let rows = self.attachment_rows(&issue.id);
        let title = format!("Attachments · {}", issue.identifier);
        self.open_picker(PickerKind::Attachment, &issue.id, title, rows);
    }

    /// Opens the comments of the selected issue to reply to, react to, edit, or delete
    /// one; a lone comment skips straight to those actions.
    pub fn open_comment_picker(&mut self) {
        let Some(issue) = self.detail_target() else {
            return;
        };
        let comments = self.comments_by_issue.get(&issue.id);
        let rows: Vec<_> = comments
            .into_iter()
            .flatten()
            .map(|c| {
                let item = ListModalItem::new(comment_heading(c), first_line(&c.body));
                (item, c.id.clone())
            })
            .collect();
        match rows.as_slice() {
            [] => self.toast_info("No comments yet. Press m to add one"),
            [(_, only)] => self.open_comment_actions(&issue.id, &only.clone()),
            _ => {
                let title = format!("Comments · {}", issue.identifier);
                self.open_picker(PickerKind::Comment, &issue.id, title, rows);
            }
        }
    }

    fn comment(&self, issue_id: &str, comment_id: &str) -> Option<&LinearComment> {
        let comments = self.comments_by_issue.get(issue_id)?;
        comments.iter().find(|c| c.id == comment_id)
    }

    fn open_comment_actions(&mut self, issue_id: &str, comment_id: &str) {
        let Some(comment) = self.comment(issue_id, comment_id) else {
            return;
        };
        let title = format!("Comment · {}", comment_heading(comment));
        let viewer_id = self.viewer.as_ref().map(|v| v.viewer.id.as_str());
        // Linear only lets the author edit or delete a comment.
        let mine = viewer_id.is_some() && comment.user_id.as_deref() == viewer_id;
        let mut verbs = vec![("Reply", "reply"), ("React", "react")];
        if mine {
            verbs.extend([("Edit", "edit"), ("Delete", "delete")]);
        }
        if comment.parent_id.is_none() {
            verbs.push(if comment.resolved_at.is_some() {
                ("Unresolve thread", "unresolve")
            } else {
                ("Resolve thread", "resolve")
            });
        }
        let rows = verbs
            .into_iter()
            .map(|(label, verb)| {
                (
                    ListModalItem::new(label, ""),
                    format!("{verb}:{comment_id}"),
                )
            })
            .collect();
        self.open_picker(PickerKind::CommentAction, issue_id, title, rows);
    }

    fn run_comment_action(&mut self, issue_id: &str, verb: &str, comment_id: &str) {
        let Some(comment) = self.comment(issue_id, comment_id).cloned() else {
            return;
        };
        let Some(issue) = self.issues.iter().find(|i| i.id == issue_id) else {
            return;
        };
        match verb {
            "reply" | "edit" => {
                let editing = verb == "edit";
                let title = comment_heading(&comment);
                let initial_body = if editing { comment.body } else { String::new() };
                let modal = CommentModal {
                    issue_id: issue.id.clone(),
                    identifier: issue.identifier.clone(),
                    title,
                    body: initial_body.clone(),
                    initial_body,
                    mention_selection: None,
                    target: if editing {
                        CommentTarget::Edit(comment.id)
                    } else {
                        CommentTarget::Reply(comment.id)
                    },
                };
                self.open_comment_composer(modal);
            }
            "react" => self.open_reaction_picker(issue_id, Some(comment_id)),
            "resolve" | "unresolve" => self.push_detail(
                issue_id,
                DetailRequest::SetCommentResolved {
                    comment_id: comment.id,
                    resolved: verb == "resolve",
                },
            ),
            "delete" => {
                let spec = ConfirmSpec::destructive(
                    "Delete Comment",
                    "Delete this comment and its replies from Linear. This cannot be undone.",
                )
                .with_blast_radius("Comment", first_line(&comment.body))
                .with_blast_radius("Author", comment_heading(&comment));
                self.open_overlay(OverlayState::ConfirmDeleteComment {
                    issue_id: issue_id.to_string(),
                    comment_id: comment.id,
                    spec,
                    layout: Default::default(),
                });
            }
            _ => {}
        }
    }

    /// Queues the deletion confirmed in [`OverlayState::ConfirmDeleteComment`].
    pub fn delete_comment_confirmed(&mut self, issue_id: &str, comment_id: &str) {
        let comment_id = comment_id.to_string();
        self.push_detail(issue_id, DetailRequest::DeleteComment { comment_id });
    }

    /// Opens the emoji picker for the selected issue itself.
    pub fn open_issue_reaction_picker(&mut self) {
        if let Some(issue) = self.detail_target() {
            self.open_reaction_picker(&issue.id, None);
        }
    }

    fn open_reaction_picker(&mut self, issue_id: &str, comment_id: Option<&str>) {
        let rows = REACTIONS
            .iter()
            .map(|(emoji, code)| {
                let mine = self.own_reaction(issue_id, comment_id, emoji).is_some();
                let item = ListModalItem::new(format!(":{code}:"), *emoji).with_checked(mine);
                (item, format!("{}|{emoji}", comment_id.unwrap_or_default()))
            })
            .collect();
        self.open_picker(PickerKind::Reaction, issue_id, "React".to_string(), rows);
    }

    /// Id of the viewer's own reaction with `emoji` on the issue or on one of its comments.
    fn own_reaction(
        &self,
        issue_id: &str,
        comment_id: Option<&str>,
        emoji: &str,
    ) -> Option<String> {
        let viewer_id = self.viewer.as_ref()?.viewer.id.as_str();
        let code = REACTIONS.iter().find(|(e, _)| *e == emoji).map(|(_, c)| *c);
        let reactions = &self.extras_by_issue.get(issue_id)?.reactions;
        reactions
            .iter()
            .find(|r| {
                r.comment_id.as_deref() == comment_id
                    && r.user_id.as_deref() == Some(viewer_id)
                    && (r.emoji == emoji || Some(r.emoji.as_str()) == code)
            })
            .map(|r| r.id.clone())
    }

    /// Applies the row chosen in one of the inspector pickers.
    pub fn apply_detail_picker(&mut self, kind: PickerKind, issue_id: &str, option: &str) {
        match kind {
            PickerKind::Relation => match option.strip_prefix("unlink:") {
                Some(relation_id) => {
                    let relation_id = relation_id.to_string();
                    self.push_detail(issue_id, DetailRequest::Unlink { relation_id });
                }
                None => {
                    if let Some(kind) = IssueRelationKind::parse(option) {
                        self.open_prompt(PromptKind::Relate(kind));
                    }
                }
            },
            PickerKind::Attachment => match option {
                "attach-file" => self.open_prompt(PromptKind::AttachFile),
                "attach-url" => self.open_prompt(PromptKind::AttachUrl),
                edit if edit.starts_with("edit:") => {
                    self.open_attachment_title(issue_id, &edit[5..])
                }
                url => self.push_effect(UiEffect::OpenUrl(url.to_string())),
            },
            PickerKind::Comment => self.open_comment_actions(issue_id, option),
            PickerKind::CommentAction => {
                if let Some((verb, comment_id)) = option.split_once(':') {
                    self.run_comment_action(issue_id, verb, comment_id);
                }
            }
            PickerKind::Reaction => {
                let Some((comment_id, emoji)) = option.split_once('|') else {
                    return;
                };
                let comment_id = Some(comment_id).filter(|id| !id.is_empty());
                let request = match self.own_reaction(issue_id, comment_id, emoji) {
                    Some(reaction_id) => DetailRequest::Unreact { reaction_id },
                    None => DetailRequest::React {
                        comment_id: comment_id.map(str::to_string),
                        emoji: emoji.to_string(),
                    },
                };
                self.push_detail(issue_id, request);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The batched load holds exactly what per-item reads of the same cache return, and
    /// only for the issues it was given.
    #[test]
    fn load_matches_per_item_reads() {
        let storage = crate::demo::load_demo_storage().unwrap();
        let all = crate::demo::demo_issues();
        let issues: Vec<LinearIssue> = all.iter().step_by(2).cloned().collect();
        let details = CachedDetails::load(&storage, &issues);

        let mut comments = HashMap::new();
        let mut extras = HashMap::new();
        for issue in &issues {
            let detail = storage.get_issue_detail(&issue.id).unwrap().unwrap();
            if !detail.comments.is_empty() {
                comments.insert(issue.id.clone(), detail.comments);
            }
            let e = IssueExtras {
                truncated_collections: detail.truncated_collections,
                relations: detail.relations,
                attachments: detail.attachments,
                reactions: detail.reactions,
            };
            if e != IssueExtras::default() {
                extras.insert(issue.id.clone(), e);
            }
        }
        let skipped_has_comments = all.iter().skip(1).step_by(2).any(|issue| {
            let detail = storage.get_issue_detail(&issue.id).unwrap().unwrap();
            !detail.comments.is_empty()
        });
        assert!(skipped_has_comments && !comments.is_empty() && !extras.is_empty());
        assert_eq!(details.comments, comments);
        assert_eq!(details.extras, extras);

        let projects: HashMap<String, ProjectExtras> = storage
            .list_projects()
            .unwrap()
            .iter()
            .filter_map(|p| storage.get_project_detail(&p.id).unwrap())
            .map(|d| {
                let e = ProjectExtras {
                    overview: d.overview,
                    milestones: d.milestones,
                    updates: d.updates,
                };
                (d.project.id, e)
            })
            .filter(|(_, e)| *e != ProjectExtras::default())
            .collect();
        assert!(projects.values().any(|e| !e.milestones.is_empty()));
        assert!(projects.values().any(|e| !e.updates.is_empty()));
        assert_eq!(details.projects, projects);

        let documents: Vec<LinearDocument> = storage
            .list_documents(None, None)
            .unwrap()
            .iter()
            .map(|d| storage.get_document(&d.id).unwrap().unwrap())
            .collect();
        assert!(documents
            .iter()
            .any(|d| d.content.as_deref().is_some_and(|c| !c.is_empty())));
        assert_eq!(details.documents, documents);
    }
}
