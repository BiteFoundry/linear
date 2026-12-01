//! Full `linear` CLI argument parsing, command dispatching, and output formatting.

pub mod account;
pub mod args;
pub mod args_extra;
pub mod dispatch;
mod favorites;
pub mod format;
pub mod format_extra;
pub mod inbox;
pub mod issue_extras;
mod issue_ops;
mod issue_stage3;
pub mod issues;
pub mod knowledge;
pub mod projects;
pub mod triage;
mod v04;
pub mod workspace;

pub use args::{wants_json_from_args, Cli, Command, DaemonAction, IssuesAction};
pub use dispatch::run_cli;
