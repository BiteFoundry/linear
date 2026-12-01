//! Background sync engine (workspace metadata bootstrap, incremental `updatedAt` delta issue
//! sync, and inbox mirror) backed by `bitefoundry-runtime::sync`.

pub mod engine;
pub mod inbox;

pub use engine::{
    bootstrap_workspace, delta_sync_issues, spawn_sync_engine, DeltaSyncReport, FocusTarget,
    SyncCommand, SyncController, SyncEvent, ISSUES_UPDATED_AT_CURSOR_KEY,
};
pub use inbox::{now_rfc3339, sync_inbox, INBOX_SYNCED_AT_CURSOR_KEY};
