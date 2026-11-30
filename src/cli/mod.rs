//! Full `linear` CLI argument parsing, command dispatching, and output formatting.

pub mod account;
pub mod args;
pub mod dispatch;
pub mod format;
pub mod issues;
pub mod workspace;

pub use args::{wants_json_from_args, Cli, Command, DaemonAction, IssuesAction};
pub use dispatch::run_cli;
