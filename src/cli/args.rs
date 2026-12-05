//! Clap CLI argument definitions for `linear`.

use std::path::PathBuf;

use bitefoundry_mcp::DEFAULT_MAX_OUTPUT_CHARS;
use clap::{Args, Parser, Subcommand};

use super::args_extra::{AgentAction, ReleasesAction};
pub use super::args_extra::{
    DocumentBodyArgs, DocumentsAction, DocumentsCmd, FavoritesAction, InboxAction, InboxCmd,
    InboxListArgs, InitiativesAction, ProjectCreateArgs, ProjectUpdateArgs, ProjectsAction,
    ViewsAction,
};
use crate::{config::DEFAULT_HTTP_PORT, linear::SemanticSearchType, service::search::SearchScope};

/// Fast Linear terminal client & AI agent toolkit (CLI, TUI, HTTP API, MCP).
#[derive(Debug, Parser)]
#[command(
    name = "linear",
    version,
    about = "Fast Linear terminal client & AI agent toolkit — Issues, Cycles, Projects, Triage, Offline SQLite FTS5, HTTP API (:8794) & MCP"
)]
pub struct Cli {
    /// Emit machine-readable JSON output (errors emit JsonErrorEnvelope on stdout + exit 1).
    #[arg(short = 'j', long, global = true)]
    pub json: bool,

    /// Emit clean print-friendly formatted output (no interactive chrome).
    #[arg(short = 'p', long, global = true)]
    pub print: bool,

    /// Run offline against the built-in 20-issue deterministic demo workspace (zero login).
    #[arg(long, global = true, hide = true)]
    pub demo: bool,

    /// Disable ANSI color sequences in terminal output.
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Force 7-bit ASCII icon fallback instead of Unicode/Nerd Font glyphs in the TUI.
    #[arg(long, global = true)]
    pub no_nerd_fonts: bool,

    /// Override TUI color theme preset (e.g. `linear-dark`, `linear-light`, `tokyo-night`).
    #[arg(long, global = true, value_name = "THEME")]
    pub theme: Option<String>,

    /// Override configuration directory (also isolates credentials and local SQLite cache).
    #[arg(long, global = true, value_name = "PATH")]
    pub config_dir: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Top-level `linear` subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// List workspace members and their cached open issue counts.
    Members { user: Option<String> },
    /// Manage Linear issues (list, get, create, update, batch, move, comment, link, attach, ...).
    Issues {
        #[command(subcommand)]
        action: IssuesAction,
    },
    /// Search cached issues or search the workspace on Linear's servers.
    Search {
        /// Search query (identifier like ENG-12, title, description, comment, or label).
        #[arg(
            required_unless_present = "filter_prompt",
            conflicts_with = "filter_prompt"
        )]
        query: Option<String>,
        /// Restrict local or prompt search by team key (e.g. ENG) or ID.
        #[arg(long, conflicts_with_all = ["remote", "semantic"])]
        team: Option<String>,
        /// Search Linear for issues, projects, and documents.
        #[arg(long)]
        remote: bool,
        /// Restrict server search to one kind of result.
        #[arg(long, value_enum, default_value = "all", requires = "remote")]
        scope: SearchScope,
        /// Rank issues, projects, initiatives, and documents together.
        #[arg(long, conflicts_with_all = ["remote", "filter_prompt"])]
        semantic: bool,
        /// Comma-separated kinds to include in semantic search.
        #[arg(long, value_enum, value_delimiter = ',', requires = "semantic")]
        types: Vec<SemanticSearchType>,
        /// Include archived semantic matches.
        #[arg(long, requires = "semantic")]
        include_archived: bool,
        /// Describe the issues to match with a one-shot Linear filter.
        #[arg(long, conflicts_with = "remote")]
        filter_prompt: Option<String>,
        /// Scope a filter prompt to a project name or ID.
        #[arg(long, requires = "filter_prompt")]
        project: Option<String>,
        /// Result limit (20 for semantic search, 25 otherwise).
        #[arg(long)]
        limit: Option<usize>,
    },
    /// List available issue templates.
    Templates {
        /// Include templates available to this team key or ID.
        #[arg(long)]
        team: Option<String>,
    },
    /// List teams in the workspace.
    Teams,
    /// List workflow states (optionally filtered by team key).
    States {
        /// Filter states by team key (e.g. ENG).
        #[arg(long)]
        team: Option<String>,
    },
    /// List sprint cycles (optionally filtered by team key).
    Cycles {
        /// Filter cycles by team key (e.g. ENG).
        #[arg(long)]
        team: Option<String>,
    },
    /// List projects, or show, create, update, and post status updates to one.
    Projects {
        #[command(subcommand)]
        action: Option<ProjectsAction>,
    },
    /// List inbox notifications, or mark one read, snoozed, or archived.
    Inbox(InboxCmd),
    /// List, read, search, create, and update project documents.
    Documents(DocumentsCmd),
    /// Read agent sessions and their activities.
    #[command(subcommand)]
    Agent(AgentAction),
    /// Read releases, pipelines, and release notes.
    #[command(subcommand)]
    Releases(ReleasesAction),
    /// List initiatives, or show one with its projects.
    Initiatives {
        #[command(subcommand)]
        action: Option<InitiativesAction>,
    },
    /// List and manage sidebar favorites.
    Favorites {
        #[command(subcommand)]
        action: Option<FavoritesAction>,
    },
    /// List or manage saved views, or show the issues one selects.
    Views {
        #[command(subcommand)]
        action: Option<ViewsAction>,
    },
    /// List or create workspace or team issue labels.
    Labels {
        #[command(subcommand)]
        action: Option<super::issue_ops::LabelsAction>,
        /// Filter labels by team key (e.g. ENG).
        #[arg(long)]
        team: Option<String>,
    },
    /// Run workspace metadata bootstrap + incremental delta issue sync into local SQLite.
    Sync,
    /// Authenticate with Linear via Personal API key (`lin_api_...`) or OAuth 2.0 PKCE.
    Login(LoginArgs),
    /// Sign out: remove saved credentials (OS keyring / credentials file) and local SQLite cache.
    Logout,
    /// Show the authenticated Linear viewer, workspace organization, and rate-limit status.
    Whoami,
    /// Inspect local config, TLS extra CAs, credentials, SQLite cache, and daemon status.
    Doctor,
    /// Start the hardened local HTTP JSON API server (default 127.0.0.1:8794).
    Serve(ServeCmdArgs),
    /// Start the stdio JSON-RPC 2.0 MCP server (61 tools).
    Mcp {
        /// Restrict MCP server to the 31 read-only tools (hides and blocks all 30 write tools).
        #[arg(long)]
        read_only: bool,
        /// Maximum character budget for MCP tool responses before UTF-8 safe truncation.
        #[arg(long, default_value_t = DEFAULT_MAX_OUTPUT_CHARS)]
        max_output_chars: usize,
    },
    /// Manage the background Linear sync daemon.
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// Check for or apply a SHA-256 verified release update from GitHub Releases.
    Update {
        /// Check for updates without modifying the installed binary.
        #[arg(long)]
        check: bool,
        /// Reinstall even when already on the latest release.
        #[arg(long)]
        force: bool,
    },
}

/// Issue management subcommands under `linear issues`.
#[derive(Debug, Subcommand)]
pub enum IssuesAction {
    /// Find issues attached to a URL.
    FromUrl {
        url: String,
        #[arg(long)]
        include_archived: bool,
    },
    /// Rename an attachment.
    AttachmentTitle {
        attachment_id: String,
        #[arg(long)]
        title: String,
    },
    /// Accept, decline, duplicate, or snooze a triage issue.
    Triage {
        #[command(subcommand)]
        action: super::triage::TriageCommand,
    },
    /// List issues with optional team, state, assignee, priority, cycle, and project filters.
    List(IssueListArgs),
    /// Show full issue detail including description, sub-issues, relations, and comments.
    Get {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
        /// Re-read the issue from Linear first (comments, relations, attachments, reactions).
        #[arg(long)]
        refresh: bool,
    },
    /// Create a new Linear issue.
    #[command(
        override_usage = "linear issues create --team <TEAM> --title <TITLE> [OPTIONS]\n       linear issues create --template <TEMPLATE> [--team <TEAM>] [OPTIONS]"
    )]
    Create(IssueCreateArgs),
    /// Create 1–50 issues atomically from an ordered JSON array of IssueCreateInput objects.
    BatchCreate {
        /// JSON file containing the issues, or - to read stdin.
        #[arg(long, value_name = "FILE")]
        from_json: PathBuf,
    },
    /// Update fields on an existing Linear issue.
    Update(IssueUpdateArgs),
    /// Place an issue immediately before or after another issue in manual order.
    #[command(group(clap::ArgGroup::new("placement").args(["before", "after"]).required(true)))]
    Reorder {
        #[arg(value_name = "ISSUE")]
        id_or_key: String,
        #[arg(long, value_name = "ANCHOR")]
        before: Option<String>,
        #[arg(long, value_name = "ANCHOR")]
        after: Option<String>,
    },
    /// Apply the same change to several issues at once.
    Batch(IssueBatchArgs),
    /// Move an issue across teams, workflow states, cycles, projects, or parent issues.
    Move(IssueMoveArgs),
    /// Add a Markdown comment to an issue.
    Comment {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
        /// Markdown comment body.
        #[arg(required_unless_present = "body_file")]
        body: Option<String>,
        /// Read the body from a file (`-` reads stdin).
        #[arg(long, value_name = "PATH")]
        body_file: Option<PathBuf>,
    },
    /// Archive an issue (requires `--confirm` safety flag).
    Archive {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
        /// Required confirmation flag to execute destructive archive.
        #[arg(long)]
        confirm: bool,
    },
    /// Subscribe to updates on an issue.
    Subscribe { id_or_key: String },
    /// Stop receiving updates on an issue.
    Unsubscribe { id_or_key: String },
    /// Move an issue to trash (requires --confirm).
    Delete {
        id_or_key: String,
        #[arg(long)]
        confirm: bool,
    },
    /// Schedule a reminder for an issue.
    Remind {
        id_or_key: String,
        #[arg(long, value_name = "ISO8601|1h|tomorrow-9am")]
        at: String,
    },
    /// Add one issue label by name or ID.
    AddLabel { id_or_key: String, label: String },
    /// Remove one issue label by name or ID.
    RemoveLabel { id_or_key: String, label: String },
    /// Restore an archived or trashed issue.
    #[command(visible_alias = "restore")]
    Unarchive {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
    },
    /// Show issue activity history.
    History {
        id_or_key: String,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Show the issue associated with the current Git branch.
    Current {
        #[arg(long)]
        branch: Option<String>,
    },
    /// Resolve or reopen a comment thread.
    Comments {
        #[command(subcommand)]
        action: super::issue_stage3::CommentsAction,
    },
    /// Print the Git branch name Linear suggests for an issue.
    Branch {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
    },
    /// List an issue's sub-issues.
    SubIssues {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
    },
    /// Link an issue to another one.
    Link {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
        /// The other issue's identifier or UUID.
        other: String,
        /// How the first issue relates to the other: blocks, blocked-by, duplicate-of,
        /// duplicated-by, or related.
        #[arg(long, default_value = "related")]
        kind: String,
    },
    /// Remove a relation by its ID (see `linear issues get --json`).
    Unlink {
        /// Relation ID.
        relation_id: String,
    },
    /// Attach a web link or a local file to an issue.
    Attach {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
        /// Link to attach (http:// or https://).
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        url: Option<String>,
        /// Path to the file to upload.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Attachment title. Defaults to the filename or Linear's URL title.
        #[arg(long)]
        title: Option<String>,
    },
    /// Add an emoji reaction to an issue.
    React {
        /// Issue identifier (e.g. ENG-12) or UUID.
        id_or_key: String,
        /// Emoji character or shortcode (e.g. 👍 or +1).
        emoji: String,
    },
}

#[derive(Debug, Args)]
pub struct IssueListArgs {
    /// Filter by team key or ID (e.g. ENG).
    #[arg(long)]
    pub team: Option<String>,
    /// Filter by workflow state name or type (e.g. "In Progress", started, done).
    #[arg(long)]
    pub state: Option<String>,
    /// Filter by assignee name, email, or user ID.
    #[arg(long)]
    pub assignee: Option<String>,
    /// Filter by Linear priority (0=None, 1=Urgent, 2=High, 3=Medium, 4=Low).
    #[arg(long)]
    pub priority: Option<i32>,
    /// Filter by cycle ID, number (e.g. 14), or "active".
    #[arg(long)]
    pub cycle: Option<String>,
    /// Filter by project name or ID.
    #[arg(long)]
    pub project: Option<String>,
    /// Show only issues assigned to the authenticated viewer.
    #[arg(long)]
    pub mine: bool,
    /// Show only issues created by the authenticated viewer.
    #[arg(long)]
    pub created_by_me: bool,
    /// Show only issues the authenticated viewer subscribes to.
    #[arg(long)]
    pub subscribed: bool,
    /// Show only issues in Triage state.
    #[arg(long)]
    pub triage: bool,
    /// Maximum number of issues to return.
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
}

#[derive(Debug, Args)]
pub struct IssueCreateArgs {
    /// Target team key or ID (e.g. ENG). Required unless --template supplies a team.
    #[arg(long, required_unless_present = "template", help_heading = "Required")]
    pub team: Option<String>,
    /// Issue title. Required unless --template supplies one; overrides a template title.
    #[arg(long, required_unless_present = "template", help_heading = "Required")]
    pub title: Option<String>,
    /// Issue template name or ID.
    #[arg(long)]
    pub template: Option<String>,
    /// Optional Markdown description.
    #[arg(long)]
    pub description: Option<String>,
    /// Read the description from a file (`-` reads stdin).
    #[arg(long, value_name = "PATH")]
    pub description_file: Option<PathBuf>,
    /// Optional Linear priority (0..=4).
    #[arg(long)]
    pub priority: Option<i32>,
    /// Optional workflow state name or ID.
    #[arg(long)]
    pub state: Option<String>,
    /// Optional assignee name, email, or user ID.
    #[arg(long)]
    pub assignee: Option<String>,
    /// Optional cycle ID, number, or "active".
    #[arg(long)]
    pub cycle: Option<String>,
    /// Optional project name or ID.
    #[arg(long)]
    pub project: Option<String>,
    /// Optional comma-separated label names or IDs (e.g. bug,perf).
    #[arg(long, value_delimiter = ',')]
    pub labels: Option<Vec<String>>,
    /// Optional numeric story-point estimate.
    #[arg(long)]
    pub estimate: Option<f64>,
    /// Optional parent issue identifier or UUID; creates a sub-issue.
    #[arg(long)]
    pub parent: Option<String>,
    /// Optional due date as YYYY-MM-DD.
    #[arg(long)]
    pub due: Option<String>,
}

#[derive(Debug, Args)]
pub struct IssueBatchArgs {
    /// Issue identifiers (e.g. ENG-12 ENG-13) or UUIDs.
    #[arg(required = true, num_args = 1..)]
    pub ids: Vec<String>,
    #[arg(long)]
    pub state: Option<String>,
    #[arg(long)]
    pub priority: Option<i32>,
    #[arg(long)]
    pub assignee: Option<String>,
    #[arg(long)]
    pub cycle: Option<String>,
    #[arg(long)]
    pub project: Option<String>,
    /// Comma-separated label names or IDs, replacing each issue's labels.
    #[arg(long, value_delimiter = ',')]
    pub labels: Option<Vec<String>>,
    #[arg(long)]
    pub estimate: Option<f64>,
    /// Due date as YYYY-MM-DD; `none` clears it.
    #[arg(long)]
    pub due: Option<String>,
}

#[derive(Debug, Args)]
pub struct IssueUpdateArgs {
    /// Issue identifier (e.g. ENG-12) or UUID.
    pub id_or_key: String,
    /// Target team key or ID.
    #[arg(long)]
    pub team: Option<String>,
    /// Project milestone name or ID; `none` clears it.
    #[arg(long)]
    pub milestone: Option<String>,
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long)]
    pub description: Option<String>,
    /// Read the description from a file (`-` reads stdin).
    #[arg(long, value_name = "PATH")]
    pub description_file: Option<PathBuf>,
    /// Write only if the issue's `updatedAt` in Linear is still this value; otherwise fail
    /// with a conflict.
    #[arg(long, value_name = "TIMESTAMP")]
    pub expected_updated_at: Option<String>,
    #[arg(long)]
    pub state: Option<String>,
    #[arg(long)]
    pub priority: Option<i32>,
    #[arg(long)]
    pub assignee: Option<String>,
    #[arg(long)]
    pub cycle: Option<String>,
    #[arg(long)]
    pub project: Option<String>,
    #[arg(long)]
    pub parent: Option<String>,
    /// Estimate from the team's scale, or `none` to clear it.
    #[arg(long, value_name = "POINTS|SIZE|none")]
    pub estimate: Option<String>,
    /// Comma-separated label names or IDs, replacing the issue's labels.
    #[arg(long, value_delimiter = ',')]
    pub labels: Option<Vec<String>>,
    /// Due date as YYYY-MM-DD; `none` clears it.
    #[arg(long)]
    pub due: Option<String>,
}

#[derive(Debug, Args)]
pub struct IssueMoveArgs {
    /// Issue identifier (e.g. ENG-12) or UUID.
    pub id_or_key: String,
    /// Target team key or ID.
    #[arg(long)]
    pub team: Option<String>,
    /// Target workflow state name or ID.
    #[arg(long)]
    pub state: Option<String>,
    /// Target cycle ID, number, or "active".
    #[arg(long)]
    pub cycle: Option<String>,
    /// Target project name or ID.
    #[arg(long)]
    pub project: Option<String>,
    /// Target parent issue identifier (e.g. ENG-2) or UUID.
    #[arg(long)]
    pub parent: Option<String>,
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    /// Linear Personal API key (`lin_api_...`) supplied directly.
    #[arg(long)]
    pub api_key: Option<String>,
    /// Read the Linear Personal API key from stdin (non-interactive safe).
    #[arg(long)]
    pub api_key_stdin: bool,
    /// Sign in with one click in your browser (OAuth 2.0 PKCE; interactive TTY only).
    #[arg(long)]
    pub oauth: bool,
    /// Use your own Linear OAuth app instead of the built-in one (also LINEAR_OAUTH_CLIENT_ID /
    /// config.toml). It must register http://127.0.0.1:8795-8797/callback as redirect URIs.
    #[arg(long)]
    pub client_id: Option<String>,
}

#[derive(Debug, Args)]
pub struct ServeCmdArgs {
    /// Bind interface IP address or "localhost" (defaults to 127.0.0.1).
    #[arg(long, default_value = "127.0.0.1")]
    pub host: String,
    /// TCP port to listen on.
    #[arg(long, default_value_t = DEFAULT_HTTP_PORT)]
    pub port: u16,
    /// Explicit Bearer token (required on non-loopback binds; falls back to LINEAR_SERVE_TOKEN).
    #[arg(long)]
    pub token: Option<String>,
    /// Disable Bearer auth on loopback binds only (rejected on non-loopback binds).
    #[arg(long)]
    pub allow_keyless: bool,
    /// Exact browser origin (`scheme://host[:port]`) allowed cross-origin (repeatable).
    #[arg(long = "allow-origin")]
    pub allow_origin: Vec<String>,
    /// Extra `Host` header name allowed besides loopback (repeatable).
    #[arg(long = "allowed-host")]
    pub allowed_host: Vec<String>,
    /// Also list and run MCP write tools on `POST /mcp` (read-only tools only by default).
    #[arg(long)]
    pub mcp_allow_write: bool,
    /// Maximum character budget for `POST /mcp` tool responses.
    #[arg(long, default_value_t = DEFAULT_MAX_OUTPUT_CHARS)]
    pub mcp_max_output_chars: usize,
}

/// Background daemon actions under `linear daemon`.
#[derive(Debug, Subcommand)]
pub enum DaemonAction {
    /// Start the background sync daemon if not already running.
    Start,
    /// Stop the running background sync daemon.
    Stop,
    /// Show live daemon status.
    Status,
    /// Run the background sync daemon in the foreground (internal launcher target).
    #[command(hide = true)]
    Run,
}

/// Scans raw process arguments for `--json` or `-j` before clap exits on parse errors.
pub fn wants_json_from_args(raw_args: &[String]) -> bool {
    raw_args.iter().skip(1).any(|arg| {
        arg == "--json"
            || arg == "-j"
            || (arg.starts_with('-')
                && !arg.starts_with("--")
                && arg.len() > 1
                && arg[1..].contains('j'))
    })
}
