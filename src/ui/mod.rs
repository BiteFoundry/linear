//! 60fps S-Tier Linear Terminal UI built on all BiteFoundry TUI Starter Pack crates.
//!
//! Layout:
//! - Left Rail (`nav_pane.rs`): Inbox, My Issues, Triage, Active Cycle (or the cycle it was
//!   switched to), All Issues, Saved Views, Workspace catalogs, Teams, Projects
//! - Center Main: instant toggle between `1` List (`list_view.rs`) and `2` Kanban Board (`board_view.rs`);
//!   the Inbox (`inbox_view.rs`) and the catalogs (`catalog_view.rs`: Projects, Documents,
//!   Initiatives) take this pane while they are selected
//! - Right Inspector (`detail_view.rs`, `detail_extras.rs`): Markdown rich-AST description, metadata,
//!   sub-issues, relations, attachments, comment threads, reactions
//! - Day-1 Native Drag-and-Drop (`action/drag_drop.rs`): Kanban cards across columns, issues onto Cycles/Projects/Triage/My Issues

pub mod action;
pub mod board_view;
pub mod catalog_view;
pub mod chart;
pub mod detail_extras;
pub mod detail_view;
pub mod docs_view;
pub mod filter_bar;
pub mod hitmap;
pub mod inbox_view;
pub mod initiatives_view;
pub mod list_view;
pub mod nav_pane;
pub mod overlays;
pub mod overlays_extra;
pub mod projects_view;
pub mod registry;
pub mod render;
pub mod selection;
pub mod state;
pub mod state_catalog;
pub mod state_detail;
pub(crate) mod state_detail_v03;
pub mod state_favorites;
pub mod state_inbox;
pub mod state_knowledge;
pub mod state_load;
pub mod state_modals;
pub mod state_ops;
pub mod state_optimistic;
pub mod state_search;
pub mod state_types;
mod state_view_prefs;
pub mod state_views;
pub mod theme;

pub use render::render;
pub use state::{FocusPane, NavItem, OverlayState, TuiState, UiEffect, ViewMode};
