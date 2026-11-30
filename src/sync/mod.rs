//! 2-lane background sync engine (workspace metadata bootstrap + incremental `updatedAt` delta
//! issue sync) backed by `bitefoundry-runtime::sync`.

pub mod engine;

pub use engine::{
    bootstrap_workspace, delta_sync_issues, spawn_sync_engine, DeltaSyncReport, FocusTarget,
    SyncCommand, SyncController, SyncEvent, ISSUES_UPDATED_AT_CURSOR_KEY,
};
