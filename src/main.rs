//! `linear` CLI entrypoint (CLI, TUI stub, hardened HTTP API `:8794`, 38 safe MCP tools).

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

use std::process::ExitCode;

use bitefoundry_runtime::cli::{
    has_help_or_version_flag, needs_multi_thread_runtime, run_with_adaptive_runtime,
    try_fast_help_or_version, DEFAULT_MULTI_THREAD_CMDS,
};
use clap::{error::ErrorKind, Parser};
use tracing_subscriber::EnvFilter;

use linear_cli::{
    cli::{run_cli, wants_json_from_args, Cli},
    models::{classify_anyhow, CodedError},
};

fn init_tracing() {
    if std::env::var("RUST_LOG").is_ok() {
        // Tungstenite's handshake trace includes the serialized Authorization header.
        let handshake = "tungstenite::handshake::client=debug"
            .parse()
            .expect("valid tracing directive");
        let _ = tracing_subscriber::fmt()
            .with_env_filter(EnvFilter::from_default_env().add_directive(handshake))
            .with_writer(std::io::stderr)
            .try_init();
    }
}

/// Parses the command line on a thread with an 8 MiB stack: in debug builds clap's generated
/// parser for this many arguments outgrows the 1 MiB main-thread stack on Windows.
fn parse_cli() -> Result<Cli, clap::Error> {
    std::thread::Builder::new()
        .name("linear-cli-parse".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(Cli::try_parse)
        .map_or_else(
            |_| Cli::try_parse(),
            |parser| {
                parser
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            },
        )
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = std::env::args().collect();
    if let Some(version_line) =
        try_fast_help_or_version(&raw_args, "linear", env!("CARGO_PKG_VERSION"))
    {
        println!("{version_line}");
        return ExitCode::SUCCESS;
    }

    if has_help_or_version_flag(&raw_args) {
        if let Err(err) = parse_cli() {
            err.exit();
        }
        return ExitCode::SUCCESS;
    }

    let wants_json = wants_json_from_args(&raw_args);
    let cli = match parse_cli() {
        Ok(parsed) => parsed,
        Err(err) => {
            if matches!(
                err.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) {
                err.exit();
            }
            if wants_json {
                let envelope =
                    CodedError::invalid_argument(err.to_string().trim()).to_json_envelope();
                println!("{}", envelope.to_json_string());
                return ExitCode::from(1);
            }
            err.exit();
        }
    };

    init_tracing();

    let multi_thread = needs_multi_thread_runtime(
        &raw_args,
        &[
            "--config-dir",
            "--theme",
            "--team",
            "--state",
            "--assignee",
            "--priority",
            "--cycle",
            "--project",
            "--host",
            "--port",
            "--token",
            "--allow-origin",
            "--allowed-host",
            "--max-output-chars",
        ],
        DEFAULT_MULTI_THREAD_CMDS,
    );
    let json_mode = cli.json;

    match run_with_adaptive_runtime(multi_thread, move || run_cli(cli)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if json_mode {
                let envelope = classify_anyhow(&err);
                println!("{}", envelope.to_json_string());
            } else {
                eprintln!("error: {err:#}");
            }
            ExitCode::from(1)
        }
    }
}
