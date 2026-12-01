//! Full `linear` CLI argument parsing, command dispatching, and output formatting.

pub mod account;
pub mod args;
pub mod args_extra;
pub mod dispatch;
pub mod format;
pub mod format_extra;
pub mod inbox;
pub mod issue_extras;
pub mod issues;
pub mod knowledge;
pub mod projects;
pub mod workspace;

pub use args::{wants_json_from_args, Cli, Command, DaemonAction, IssuesAction};
pub use dispatch::run_cli;
