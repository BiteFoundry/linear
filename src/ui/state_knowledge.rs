//! Documents, initiatives, and the cycle switcher on [`TuiState`].

use bitefoundry_tui_chrome::{ListModalItem, ListModalState};

use crate::{
    models::{LinearCycle, LinearDocument, LinearInitiative},
    storage::Storage,
    ui::state::{FocusPane, NavItem, OverlayState, PickerKind, TuiState, UiEffect},
};

/// A request about one document. Each answers with the document as the cache then holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentRequest {
    /// Re-read the document from Linear.
    Refresh,
    /// Replace the Markdown body.
    SetContent(String),
    Create(crate::service::documents::DocumentTarget, String, String),
    Delete,
    Restore,
}

impl DocumentRequest {
    /// Toast shown once the request landed; a plain refresh stays quiet.
    #[must_use]
    pub const fn done_message(&self) -> Option<&'static str> {
        match self {
            Self::Refresh => None,
            Self::SetContent(_) => Some("Document saved"),
            Self::Create(..) => Some("Document created"),
            Self::Delete => Some("Document deleted"),
            Self::Restore => Some("Document restored"),
        }
    }
}

/// Reads every cached document with its content, most recently updated first.
#[must_use]
pub fn load_documents(storage: &Storage) -> Vec<LinearDocument> {
    let listed = storage.list_documents(None).unwrap_or_default();
    let with_content = |doc: LinearDocument| {
        let full = storage.get_document(&doc.id).ok().flatten();
        full.unwrap_or(doc)
    };
    listed.into_iter().map(with_content).collect()
}

impl TuiState {
    /// Documents matching the live `/` search, by title, home, or content.
    #[must_use]
    pub fn visible_documents(&self) -> Vec<&LinearDocument> {
        let q = self.search_query.trim().to_lowercase();
        let has = |text: &Option<String>| {
            text.as_deref()
                .is_some_and(|t| t.to_lowercase().contains(&q))
        };
        self.documents
            .iter()
            .filter(|d| {
                q.is_empty()
                    || d.title.to_lowercase().contains(&q)
                    || has(&d.project_name)
                    || has(&d.initiative_name)
                    || has(&d.content)
            })
            .collect()
    }

    /// Initiatives matching the live `/` search.
    #[must_use]
    pub fn visible_initiatives(&self) -> Vec<&LinearInitiative> {
        let q = self.search_query.trim().to_lowercase();
        self.initiatives
            .iter()
            .filter(|i| {
                q.is_empty()
                    || i.name.to_lowercase().contains(&q)
                    || i.status.to_lowercase().contains(&q)
                    || i.owner_name
                        .as_deref()
                        .is_some_and(|o| o.to_lowercase().contains(&q))
            })
            .collect()
    }

    /// Replaces a document with what Linear answered; a new one goes first.
    pub fn apply_document(&mut self, document: LinearDocument) {
        if document.archived {
            self.documents.retain(|d| d.id != document.id);
            self.clamp_selections();
            self.detail_cache.clear();
            return;
        }
        match self.documents.iter_mut().find(|d| d.id == document.id) {
            Some(slot) => *slot = document,
            None => self.documents.insert(0, document),
        }
        self.detail_cache.clear();
    }

    /// `e`: opens the selected document's Markdown in `$EDITOR`.
    pub fn edit_selected_document(&mut self) {
        let Some(document) = self.selected_document() else {
            self.toast_warn("No document selected");
            return;
        };
        // Saving an unloaded body would replace the real one with what was typed over nothing.
        let Some(content) = document.content.clone() else {
            self.toast_warn("Press Enter to load the document first");
            return;
        };
        let document_id = document.id.clone();
        self.push_effect(UiEffect::EditDocument {
            document_id,
            content,
        });
    }

    /// The cycle the Left Rail's cycle entry was switched to, in place of the active ones.
    #[must_use]
    pub fn viewed_cycle(&self) -> Option<&LinearCycle> {
        let id = self.cycle_view.as_deref()?;
        self.cycles.iter().find(|c| c.id == id)
    }

    /// The cycle an issue of `team_id` dropped on the cycle entry moves to: the cycle shown
    /// there when it belongs to that team, or else the team's active one.
    #[must_use]
    pub fn drop_cycle_for_team(&self, team_id: &str) -> Option<LinearCycle> {
        let viewed = self.viewed_cycle().filter(|c| c.team_id == team_id);
        viewed
            .cloned()
            .or_else(|| self.active_cycle_for_team(team_id))
    }

    /// Label of a Left Rail entry; the cycle entry names the cycle it was switched to.
    #[must_use]
    pub fn nav_label(&self, nav: &NavItem) -> String {
        match (nav, self.viewed_cycle()) {
            (NavItem::ActiveCycle, Some(cycle)) => self.cycle_label(cycle),
            (NavItem::Team { key, name, .. }, _) if self.icons.is_ascii() => {
                format!("{key} | {name}")
            }
            _ => nav.label(),
        }
    }

    /// `ENG · Cycle 14 — Core Sync`; the team key is left out of a one-team workspace.
    fn cycle_label(&self, cycle: &LinearCycle) -> String {
        let team = self.teams.iter().find(|t| t.id == cycle.team_id);
        match team {
            Some(team) if self.teams.len() > 1 => {
                let sep = if self.icons.is_ascii() { "|" } else { "·" };
                format!("{} {sep} {}", team.key, cycle.display_label())
            }
            _ => cycle.display_label(),
        }
    }

    /// `active · 11-23 → 12-07`: where a cycle stands next to its team's active one, and
    /// its dates.
    fn cycle_span(&self, cycle: &LinearCycle) -> String {
        let active = self
            .cycles
            .iter()
            .find(|c| c.is_active && c.team_id == cycle.team_id);
        let tag = match active {
            _ if cycle.is_active => "active",
            Some(active) if cycle.number > active.number => "upcoming",
            _ => "past",
        };
        let day = |date: &Option<String>| {
            let date = date.as_deref().unwrap_or_default();
            date.get(5..10).unwrap_or("?").to_string()
        };
        format!(
            "{tag} · {} → {}",
            day(&cycle.starts_at),
            day(&cycle.ends_at)
        )
    }

    /// `g v`: lists every cycle, by team and newest first, to show in the cycle entry.
    pub fn open_cycle_switcher(&mut self) {
        if !self.team_feature_enabled(|team| team.cycles_enabled) {
            self.toast_info("Cycles are disabled for this team selection");
            return;
        }
        if self.cycles.is_empty() {
            self.toast_warn("No cycles in this workspace");
            return;
        }
        let team_pos = |c: &LinearCycle| self.teams.iter().position(|t| t.id == c.team_id);
        let mut cycles: Vec<&LinearCycle> = self
            .cycles
            .iter()
            .filter(|cycle| {
                self.teams
                    .iter()
                    .any(|t| t.id == cycle.team_id && t.cycles_enabled)
            })
            .collect();
        cycles.sort_by_key(|c| (team_pos(c), std::cmp::Reverse(c.number)));

        let mut items = vec![ListModalItem::new("Active cycles", "every team")];
        let mut option_ids = vec![String::new()];
        for cycle in cycles {
            items.push(ListModalItem::new(
                self.cycle_label(cycle),
                self.cycle_span(cycle),
            ));
            option_ids.push(cycle.id.clone());
        }
        let current = self.cycle_view.as_ref();
        let selected = current.and_then(|id| option_ids.iter().position(|o| o == id));
        let mut list_state = ListModalState::new("Switch cycle", items).with_numbered(true);
        list_state.select(selected.unwrap_or(0));
        self.open_overlay(OverlayState::ListPicker {
            kind: PickerKind::CycleView,
            issue_id: String::new(),
            state: list_state,
            option_ids,
        });
    }

    /// Shows `cycle_id` in the cycle entry (the active cycles when empty) and goes there.
    pub fn view_cycle(&mut self, cycle_id: &str) {
        let next = (!cycle_id.is_empty()).then(|| cycle_id.to_string());
        if self.cycle_view != next {
            self.cycle_view = next;
            if matches!(self.active_nav(), NavItem::ActiveCycle) {
                self.restore_view_pref();
            }
        }
        self.jump_to_nav(|n| matches!(n, NavItem::ActiveCycle));
        self.focus = FocusPane::Main;
    }

    /// `[` / `]`: switches the cycle entry to the cycle before or after the one it shows,
    /// within the same team.
    pub fn step_cycle(&mut self, delta: isize) {
        let shown = self.viewed_cycle();
        let Some(base) = shown.or_else(|| self.cycles.iter().find(|c| c.is_active)) else {
            self.toast_warn("No active cycle to step from");
            return;
        };
        let mut team: Vec<&LinearCycle> = self.cycles.iter().collect();
        team.retain(|c| c.team_id == base.team_id);
        team.sort_by_key(|c| c.number);
        let pos = team.iter().position(|c| c.id == base.id).unwrap_or(0);
        let next = pos.checked_add_signed(delta).and_then(|i| team.get(i));
        match next.map(|c| c.id.clone()) {
            Some(id) => self.view_cycle(&id),
            None if delta < 0 => self.toast_info("No earlier cycle"),
            None => self.toast_info("No later cycle"),
        }
    }
}
