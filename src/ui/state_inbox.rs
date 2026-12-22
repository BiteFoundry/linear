//! Inbox state on [`TuiState`]: the visible notifications, their selection, and optimistic
//! read, snooze, and archive.

use bitefoundry_tui_chrome::{ListModalItem, ListModalState};

use crate::{
    models::LinearNotification,
    ui::{
        state::{
            DetailRequest, FocusPane, InboxWrite, NavItem, OverlayState, PickerKind, TuiState,
            UiEffect,
        },
        state_catalog::Catalog,
        state_knowledge::DocumentRequest,
    },
};

/// Snooze lengths offered by the picker: label and hours.
const SNOOZE_OPTIONS: &[(&str, i64)] = &[
    ("1 hour", 1),
    ("4 hours", 4),
    ("1 day", 24),
    ("1 week", 168),
];

/// Title, rows, option ids (hours), and preselected row of the snooze picker.
pub(super) fn snooze_picker_options() -> (String, Vec<ListModalItem>, Vec<String>, usize) {
    let items = SNOOZE_OPTIONS
        .iter()
        .map(|(label, _)| ListModalItem::new(*label, ""))
        .collect();
    let ids = SNOOZE_OPTIONS
        .iter()
        .map(|(_, hours)| hours.to_string())
        .collect();
    ("Snooze notification".to_string(), items, ids, 0)
}

impl TuiState {
    /// `true` while the Left Rail selection is the Inbox, which replaces the issue list.
    #[must_use]
    pub fn inbox_active(&self) -> bool {
        matches!(self.active_nav(), NavItem::Inbox)
    }

    /// Notifications matching the live `/` search, newest first.
    #[must_use]
    pub fn visible_notifications(&self) -> Vec<&LinearNotification> {
        let q = self.search_query.trim().to_lowercase();
        self.notifications
            .iter()
            .filter(|n| {
                q.is_empty()
                    || n.kind_label().to_lowercase().contains(&q)
                    || [
                        &n.issue_identifier,
                        &n.issue_title,
                        &n.project_name,
                        &n.subject_title,
                        &n.subject_kind,
                        &n.actor_name,
                    ]
                    .into_iter()
                    .flatten()
                    .any(|text| text.to_lowercase().contains(&q))
            })
            .collect()
    }

    /// The notification under the Inbox cursor.
    #[must_use]
    pub fn selected_notification(&self) -> Option<&LinearNotification> {
        let visible = self.visible_notifications();
        let idx = self
            .selected_notification
            .min(visible.len().saturating_sub(1));
        visible.get(idx).copied()
    }

    #[must_use]
    pub fn unread_notification_count(&self) -> usize {
        self.notifications.iter().filter(|n| n.is_unread()).count()
    }

    /// Replaces the Inbox, as after a sync or a failed write.
    pub fn set_notifications(&mut self, notifications: Vec<LinearNotification>) {
        self.notifications = notifications;
        self.clamp_notification_selection();
    }

    /// Moves the Inbox cursor by `delta` rows, stopping at either end.
    pub fn move_notification_selection(&mut self, delta: isize) {
        let last = self.visible_notifications().len().saturating_sub(1);
        let next = self
            .selected_notification
            .saturating_add_signed(delta)
            .min(last);
        if next != self.selected_notification {
            self.selected_notification = next;
            self.detail_scroll = 0;
        }
    }

    /// Marks the selected notification read, or unread if it already was.
    pub fn toggle_notification_read(&mut self) {
        if let Some(target) = self.inbox_target() {
            self.mark_notification_read(&target.id, target.is_unread());
        }
    }

    /// Opens the selected notification: marks it read and moves focus to the inspector.
    pub fn open_selected_notification(&mut self) {
        let Some(target) = self.inbox_target() else {
            return;
        };
        if target.is_unread() {
            self.mark_notification_read(&target.id, true);
        }
        match target.subject_kind() {
            "Issue" => {
                self.focus = FocusPane::Detail;
                if !self.demo_mode {
                    if let Some(id) = target.subject_id.or(target.issue_id) {
                        self.push_effect(UiEffect::Detail {
                            draft: None,
                            issue_id: id,
                            request: DetailRequest::Refresh,
                        });
                    }
                }
            }
            "Project" | "Project update" => {
                self.open_notification_catalog(Catalog::Projects, &target)
            }
            "Doc" => self.open_notification_catalog(Catalog::Documents, &target),
            "Init" | "Init update" => self.open_notification_catalog(Catalog::Initiatives, &target),
            _ => self.open_notification_url(target.subject_url),
        }
    }

    fn open_notification_catalog(&mut self, catalog: Catalog, target: &LinearNotification) {
        self.search_query.clear();
        self.zoomed_pane = None;
        self.jump_to_nav(|nav| *nav == NavItem::Catalog(catalog));
        let id = target.subject_id.as_ref().or(target.project_id.as_ref());
        let row = match catalog {
            Catalog::Projects => self
                .visible_projects()
                .iter()
                .position(|p| Some(&p.id) == id),
            Catalog::Documents => self
                .visible_documents()
                .iter()
                .position(|d| Some(&d.id) == id),
            Catalog::Initiatives => self
                .visible_initiatives()
                .iter()
                .position(|i| Some(&i.id) == id),
        };
        if let Some(row) = row {
            self.select_catalog_row(row);
            self.open_selected_catalog_row();
        } else if let (Catalog::Documents, Some(id)) = (catalog, id) {
            // A newly fetched document is inserted at row zero.
            self.select_catalog_row(0);
            self.focus = FocusPane::Detail;
            self.push_effect(UiEffect::Document {
                document_id: id.clone(),
                request: DocumentRequest::Refresh,
            });
        } else {
            self.open_notification_url(target.subject_url.clone());
        }
    }

    fn open_notification_url(&mut self, url: Option<String>) {
        let url = url.unwrap_or_else(|| {
            self.viewer.as_ref().map_or_else(
                || "https://linear.app/inbox".into(),
                |viewer| format!("https://linear.app/{}/inbox", viewer.organization.url_key),
            )
        });
        self.push_effect(UiEffect::OpenUrl(url));
    }

    pub(crate) fn undo_notification_archive(&mut self) {
        if let Some(id) = self.last_archived_notification.clone() {
            self.push_effect(UiEffect::InboxWrite(InboxWrite::Unarchive { id }));
        }
    }

    /// Opens the picker that asks how long to snooze the selected notification.
    pub fn open_snooze_picker(&mut self) {
        let Some(target) = self.inbox_target() else {
            return;
        };
        let (title, items, option_ids, _) = snooze_picker_options();
        self.open_overlay(OverlayState::ListPicker {
            kind: PickerKind::Snooze,
            issue_id: target.id,
            state: ListModalState::new(title, items).with_numbered(true),
            option_ids,
        });
    }

    /// Hides a notification for `hours`; it returns with the first sync after that.
    pub fn snooze_notification(&mut self, id: &str, hours: i64) {
        let length = SNOOZE_OPTIONS
            .iter()
            .find(|(_, h)| *h == hours)
            .map_or_else(
                || format!("{hours} hours"),
                |(label, _)| (*label).to_string(),
            );
        self.remove_notification(id);
        self.toast_info(format!("Snoozed for {length}"));
        self.push_effect(UiEffect::InboxWrite(InboxWrite::Snooze {
            id: id.to_string(),
            hours,
        }));
    }

    /// Archives the selected notification, removing it from the Inbox.
    pub fn archive_selected_notification(&mut self) {
        let Some(target) = self.inbox_target() else {
            return;
        };
        self.remove_notification(&target.id);
        self.push_effect(UiEffect::InboxWrite(InboxWrite::Archive { id: target.id }));
    }

    /// The notification Inbox actions apply to, or a toast saying why there is none.
    fn inbox_target(&mut self) -> Option<LinearNotification> {
        if !self.inbox_active() {
            self.toast_warn("Open the Inbox first (g i)");
            return None;
        }
        let target = self.selected_notification().cloned();
        if target.is_none() {
            self.toast_warn("No notification selected");
        }
        target
    }

    fn mark_notification_read(&mut self, id: &str, read: bool) {
        if let Some(n) = self.notifications.iter_mut().find(|n| n.id == id) {
            // Only presence matters here; the service records the real timestamp.
            n.read_at = read.then(|| n.updated_at.clone());
        }
        self.push_effect(UiEffect::InboxWrite(InboxWrite::SetRead {
            id: id.to_string(),
            read,
        }));
    }

    fn remove_notification(&mut self, id: &str) {
        self.notifications.retain(|n| n.id != id);
        self.clamp_notification_selection();
        self.detail_scroll = 0;
    }

    fn clamp_notification_selection(&mut self) {
        let last = self.visible_notifications().len().saturating_sub(1);
        self.selected_notification = self.selected_notification.min(last);
    }
}
