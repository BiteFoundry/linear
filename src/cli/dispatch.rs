//! Top-level CLI command dispatcher wiring `AppConfig`, `--demo`, `LinearService`, HTTP, and MCP.

use anyhow::Result;

use super::{
    account,
    args::{Cli, Command},
    favorites,
    format::OutputOptions,
    inbox, issues, knowledge, projects, v04, workspace,
};
use crate::{
    config::{self, AppConfig},
    mcp::{self, McpRunOptions},
    serve::{self, ServeRunArgs},
    service::LinearService,
    tui,
};

/// Executes a parsed [`Cli`] command.
pub async fn run_cli(mut cli: Cli) -> Result<()> {
    let out = OutputOptions {
        json: cli.json,
        print: cli.print,
        no_color: cli.no_color,
    };
    let config_dir_override = cli.config_dir.clone();
    let cfg_dir = config::resolve_config_dir(config_dir_override.as_deref());
    let data_dir = config::resolve_data_dir(config_dir_override.as_deref());
    let cfg = AppConfig::load_from_dir(&cfg_dir)?;

    let Some(command) = cli.command.take() else {
        return tui::run_tui(tui::TuiLaunchOptions {
            config: cfg,
            config_dir_override,
            demo: cli.demo,
            json_mode: out.json,
            no_color: out.no_color,
            no_nerd_fonts: cli.no_nerd_fonts,
            theme_override: cli.theme,
        })
        .await;
    };

    run_command(command, cfg, &cfg_dir, &data_dir, cli, out).await
}

async fn run_command(
    command: Command,
    cfg: AppConfig,
    cfg_dir: &std::path::Path,
    data_dir: &std::path::Path,
    cli: Cli,
    out: OutputOptions,
) -> Result<()> {
    let config_dir_override = cli.config_dir;
    match command {
        Command::Login(args) => account::handle_login(&cfg, cfg_dir, args, out).await,
        Command::Logout => account::handle_logout(&cfg, cfg_dir, data_dir, out).await,
        Command::Doctor => account::handle_doctor(&cfg, cfg_dir, data_dir, cli.demo, out).await,
        Command::Daemon { action } => {
            account::handle_daemon(cfg, action, config_dir_override.as_deref(), out).await
        }
        Command::Update { check, force } => account::handle_update(&cfg, check, force, out).await,
        Command::Mcp {
            read_only,
            max_output_chars,
        } => {
            mcp::run_stdio_lazy(
                cfg,
                config_dir_override,
                McpRunOptions {
                    demo: cli.demo,
                    read_only,
                    max_output_chars,
                },
            )
            .await
        }
        Command::Serve(args) => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            let run_args = ServeRunArgs {
                host: args.host,
                port: args.port,
                token: args.token,
                allow_keyless: args.allow_keyless,
                allow_origins: args.allow_origin,
                allowed_hosts: args.allowed_host,
                mcp_allow_write: args.mcp_allow_write,
                mcp_max_output_chars: args.mcp_max_output_chars,
            };
            serve::run_http_server(service, run_args).await
        }
        Command::Whoami => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            account::handle_whoami(&service, out).await
        }
        Command::Issues { action } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            issues::handle_issues(&service, action, out).await
        }
        Command::Search {
            query,
            team,
            remote,
            scope,
            semantic,
            types,
            include_archived,
            filter_prompt,
            project,
            limit,
        } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            let query = query.as_deref().unwrap_or_default();
            let limit = limit.unwrap_or(if semantic { 20 } else { 25 });
            if let Some(prompt) = filter_prompt {
                issues::handle_filter_prompt(&service, &prompt, team, project, limit, out).await
            } else if semantic {
                issues::handle_semantic_search(
                    &service,
                    query,
                    &types,
                    limit,
                    include_archived,
                    out,
                )
                .await
            } else if remote {
                issues::handle_remote_search(&service, query, scope, limit, out).await
            } else {
                workspace::handle_search(&service, query, team.as_deref(), limit, out).await
            }
        }
        Command::Templates { team } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            super::issue_stage3::cmd_templates(&service, team.as_deref(), out).await
        }
        Command::Members { user } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            workspace::handle_members(&service, user.as_deref(), out).await
        }
        Command::Teams => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            workspace::handle_teams(&service, out).await
        }
        Command::States { team } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            workspace::handle_states(&service, team.as_deref(), out).await
        }
        Command::Cycles { team } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            workspace::handle_cycles(&service, team.as_deref(), out).await
        }
        Command::Projects { action } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            projects::handle_projects_action(&service, action, out).await
        }
        Command::Inbox(cmd) => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            inbox::handle_inbox(&service, cmd, out).await
        }
        Command::Documents(cmd) => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            knowledge::handle_documents(&service, cmd, out).await
        }
        Command::Agent(action) => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            v04::handle_agent(&service, action, out).await
        }
        Command::Releases(action) => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            v04::handle_releases(&service, action, out).await
        }
        Command::Initiatives { action } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            knowledge::handle_initiatives(&service, action, out).await
        }
        Command::Favorites { action } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            favorites::handle_favorites(&service, action, out).await
        }
        Command::Views { action } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            knowledge::handle_views(&service, action, out).await
        }
        Command::Labels { team, action } => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            match action {
                Some(action) => super::issue_ops::handle_labels(&service, action, out).await,
                None => workspace::handle_labels(&service, team.as_deref(), out).await,
            }
        }
        Command::Sync => {
            let service = open_service(&cfg, config_dir_override.as_deref(), cli.demo)?;
            workspace::handle_sync(&service, out).await
        }
    }
}

fn open_service(
    cfg: &AppConfig,
    config_dir_override: Option<&std::path::Path>,
    demo: bool,
) -> Result<LinearService> {
    if demo {
        LinearService::demo()
    } else {
        LinearService::live(cfg.clone(), config_dir_override)
    }
}
