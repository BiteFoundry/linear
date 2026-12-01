//! Background sync engine (workspace metadata bootstrap, incremental `updatedAt` delta issue
//! sync, inbox mirror, and documents, initiatives, and custom views) backed by
//! `bitefoundry-runtime::sync`.

pub mod engine;
pub mod inbox;
pub mod knowledge;
pub mod realtime;

pub use engine::{
    bootstrap_workspace, delta_sync_issues, spawn_sync_engine, DeltaSyncReport, FocusTarget,
    SyncCommand, SyncController, SyncEvent, ISSUES_UPDATED_AT_CURSOR_KEY,
};
pub use inbox::{now_rfc3339, sync_inbox, INBOX_SYNCED_AT_CURSOR_KEY};
pub use knowledge::{sync_knowledge, KnowledgeSyncReport, KNOWLEDGE_SYNCED_AT_CURSOR_KEY};
