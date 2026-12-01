use std::collections::HashMap;

use bitefoundry_tui_chrome::{wrap_plain_text, ListModalItem};
use ratatui::text::{Line, Span};

use super::{
    state::{
        DetailRequest, FocusPane, NavItem, PromptKind, PromptModal, TuiState, UiEffect, ViewMode,
    },
    theme::LinearPalette,
};
use crate::models::{IssueHistoryEntry, LinearIssue};

#[derive(Default)]
pub(crate) struct Activity {
    pub open: Option<String>,
    pub jump: bool,
    pub entries: HashMap<String, Vec<IssueHistoryEntry>>,
}

impl TuiState {
    pub(crate) fn toggle_issue_history(&mut self) {
        let Some(issue) = self.selected_issue() else {
            return;
        };
        if self.activity.open.as_ref() == Some(&issue.id) {
            self.activity.open = None;
            self.activity.jump = false;
            self.detail_scroll = 0;
        } else {
            self.focus = FocusPane::Detail;
            if self.zoomed_pane.is_some() {
                self.zoomed_pane = Some(FocusPane::Detail);
            }
            self.activity.open = Some(issue.id.clone());
            self.activity.jump = true;
            self.push_effect(UiEffect::LoadIssueHistory(issue.id));
        }
        self.detail_cache.clear();
    }

    pub(crate) fn complete_issue_history(
        &mut self,
        id: String,
        result: Result<Vec<IssueHistoryEntry>, String>,
    ) {
        match result {
            Ok(entries) => {
                self.activity.jump |= self.activity.open.as_ref() == Some(&id);
                self.activity.entries.insert(id, entries);
            }
            Err(err) => {
                if self.activity.open.as_ref() == Some(&id) {
                    self.activity.open = None;
                    self.activity.jump = false;
                }
                self.toast_error(format!("Activity failed to load: {err}"));
            }
        }
        self.detail_cache.clear();
    }

    pub(crate) fn open_found_issue(&mut self, issue: LinearIssue) {
        let id = issue.id.clone();
        self.close_search();
        self.search_query.clear();
        self.zoomed_pane = None;
        self.view_mode = ViewMode::List;
        self.upsert_issue_in_memory(issue);
        self.jump_to_nav(|n| matches!(n, NavItem::AllIssues));
        if !self.visible_issues().iter().any(|issue| issue.id == id) {
            self.revealed_issue = Some(id.clone());
        }
        self.select_issue(&id);
        self.open_selected_issue();
    }

    pub(super) fn attachment_rows(&self, issue_id: &str) -> Vec<(ListModalItem, String)> {
        let mut rows = vec![
            (
                ListModalItem::new("+ Attach file from disk", ""),
                "attach-file".into(),
            ),
            (ListModalItem::new("+ Link URL", ""), "attach-url".into()),
        ];
        if let Some(extras) = self.extras_by_issue.get(issue_id) {
            rows.extend(extras.attachments.iter().map(|att| {
                let source = att.source_type.as_deref().unwrap_or("link");
                (ListModalItem::new(&att.title, source), att.url.clone())
            }));
            rows.extend(
                extras
                    .attachments
                    .iter()
                    .map(super::action::overlays_v04::attachment_title_row),
            );
        }
        rows
    }

    pub(super) fn submit_attachment(&mut self, modal: &PromptModal) -> bool {
        let value = modal.value.trim();
        if value.is_empty() {
            self.toast_warn(if modal.kind == PromptKind::AttachFile {
                "Enter a file path"
            } else {
                "Enter a URL"
            });
            return false;
        }
        let request = if modal.kind == PromptKind::AttachFile {
            let path = value
                .strip_prefix('"')
                .and_then(|path| path.strip_suffix('"'))
                .unwrap_or(value);
            DetailRequest::AttachFile(path.into())
        } else {
            DetailRequest::AttachUrl(value.into())
        };
        self.push_detail(&modal.issue_id, request);
        true
    }
}

pub(super) fn activity_lines(
    history: Option<&[IssueHistoryEntry]>,
    width: usize,
    palette: &LinearPalette,
) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(""),
        Line::from(Span::styled("Activity  [I: hide]", palette.sub_accent())),
    ];
    match history {
        None => lines.push(Line::from(Span::styled(
            "  Loading activity…",
            palette.muted(),
        ))),
        Some([]) => lines.push(Line::from(Span::styled(
            "  No activity yet.",
            palette.muted(),
        ))),
        Some(entries) => {
            for entry in entries {
                let time = chrono::DateTime::parse_from_rfc3339(&entry.created_at).map_or_else(
                    |_| entry.created_at.clone(),
                    |time| {
                        time.with_timezone(&chrono::Utc)
                            .format("%Y-%m-%d %H:%M UTC")
                            .to_string()
                    },
                );
                let change = if entry.changes.is_empty() {
                    "Updated issue".into()
                } else {
                    entry.changes.join(" · ")
                };
                let summary = format!("{} · {change} · {time}", entry.actor);
                lines.extend(
                    wrap_plain_text(&summary, width.saturating_sub(2).max(6))
                        .into_iter()
                        .map(|line| Line::from(format!("  {line}"))),
                );
            }
        }
    }
    lines
}
