//! Clap definitions for `linear inbox`, `projects`, `documents`, `initiatives`, and `views`.

use std::path::PathBuf;

use clap::{Args, Subcommand, ValueEnum};

#[derive(Debug, Subcommand)]
pub enum AgentAction {
    /// Read sessions and their activities.
    #[command(subcommand)]
    Sessions(AgentSessionsAction),
}

#[derive(Debug, Subcommand)]
pub enum AgentSessionsAction {
    /// List agent sessions.
    List {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        include_archived: bool,
    },
    /// Read an agent session and its activities.
    Get {
        #[arg(value_name = "ID_OR_SLUG")]
        id: String,
        #[arg(long, default_value_t = 20)]
        activities_limit: usize,
    },
}

#[derive(Debug, Subcommand)]
pub enum ReleasesAction {
    /// List release pipelines.
    Pipelines,
    /// List releases, optionally filtered by pipeline ID.
    List {
        #[arg(long, value_name = "ID")]
        pipeline: Option<String>,
        #[arg(long)]
        include_archived: bool,
    },
    /// Read a release and its associated issues.
    Get {
        #[arg(value_name = "ID_OR_SLUG")]
        id: String,
    },
    /// List notes, optionally filtered by pipeline or release ID.
    Notes {
        #[arg(long, value_name = "ID")]
        pipeline: Option<String>,
        #[arg(long, value_name = "ID")]
        release: Option<String>,
    },
    /// Read a release note. Use --print for the Markdown body.
    Note {
        #[arg(value_name = "ID_OR_SLUG")]
        id: String,
    },
}

/// `linear inbox`: a subcommand, or the list flags on their own (`linear inbox --unread`).
#[derive(Debug, Args)]
pub struct InboxCmd {
    #[command(subcommand)]
    pub action: Option<InboxAction>,
    #[command(flatten)]
    pub list: InboxListArgs,
}

/// Inbox subcommands under `linear inbox`; without one, the inbox is listed.
#[derive(Debug, Subcommand)]
pub enum InboxAction {
    /// Mark all inbox notifications read.
    ReadAll,
    /// Archive all inbox notifications (requires --confirm).
    ArchiveAll {
        #[arg(long)]
        confirm: bool,
    },
    /// Restore an archived notification.
    Unarchive { id: String },
    /// List notifications, newest first.
    List(InboxListArgs),
    /// Mark a notification read.
    Read {
        /// Notification ID (see `linear inbox list`).
        id: String,
    },
    /// Mark a notification unread.
    Unread {
        /// Notification ID.
        id: String,
    },
    /// Hide a notification for a while.
    Snooze {
        /// Notification ID.
        id: String,
        /// How long to hide it: a number followed by `h`, `d`, or `w` (e.g. 3h, 1d, 2w).
        #[arg(long = "for", value_name = "DURATION", default_value = "1d")]
        duration: String,
    },
    /// Bring a snoozed notification back.
    Unsnooze {
        /// Notification ID.
        id: String,
    },
    /// Archive a notification (requires `--confirm`).
    Archive {
        /// Notification ID.
        id: String,
        /// Required confirmation flag.
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Debug, Args, Default)]
pub struct InboxListArgs {
    /// Show only unread notifications.
    #[arg(long)]
    pub unread: bool,
    /// Include snoozed notifications.
    #[arg(long)]
    pub snoozed: bool,
    /// Fetch the newest notifications from Linear first.
    #[arg(long)]
    pub refresh: bool,
}

/// Project subcommands under `linear projects`; without one, projects are listed.
#[derive(Debug, Subcommand)]
pub enum ProjectsAction {
    /// List workspace projects.
    List,
    /// Show a project with its milestones and recent status updates.
    Get {
        /// Project name or ID.
        project: String,
    },
    /// Create a project.
    Create(ProjectCreateArgs),
    /// Update fields on a project.
    Update(ProjectUpdateArgs),
    /// List a project's status updates, newest first.
    Updates {
        /// Project name or ID.
        project: Option<String>,
        #[command(subcommand)]
        action: Option<ProjectStatusAction>,
    },
    /// Move a project to the trash.
    Delete {
        project: String,
        #[arg(long)]
        confirm: bool,
    },
    /// Restore a trashed project.
    Unarchive { project: String },
    /// List or create workspace project labels.
    Labels {
        #[command(subcommand)]
        action: Option<ProjectLabelsAction>,
    },
    /// Add, edit, or delete a project external link.
    Link(ProjectLinkArgs),
    /// Add a label to a project.
    AddLabel { project: String, label: String },
    /// Remove a label from a project.
    RemoveLabel { project: String, label: String },
    /// Create, edit, or delete a project milestone.
    #[command(subcommand)]
    Milestones(MilestonesAction),
    /// Post a status update to a project.
    PostUpdate {
        /// Project name or ID.
        project: String,
        /// Markdown body of the update.
        #[arg(required_unless_present = "body_file")]
        body: Option<String>,
        /// Read the body from a file (`-` reads stdin).
        #[arg(long, value_name = "PATH")]
        body_file: Option<PathBuf>,
        /// Health to report: on-track, at-risk, or off-track.
        #[arg(long)]
        health: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectLabelsAction {
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        color: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum LinkAction {
    Add,
    Edit,
    Delete,
}

#[derive(Debug, Args)]
pub struct ProjectLinkArgs {
    pub action: LinkAction,
    pub project: String,
    #[arg(required_if_eq_any([("action", "edit"), ("action", "delete")]))]
    pub link_id: Option<String>,
    #[arg(long, required_if_eq("action", "add"))]
    pub label: Option<String>,
    #[arg(long, required_if_eq("action", "add"))]
    pub url: Option<String>,
    #[arg(long)]
    pub confirm: bool,
}

#[derive(Debug, Subcommand)]
pub enum MilestonesAction {
    Create {
        project: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        target_date: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// Read the description from a file (`-` reads stdin).
        #[arg(long, value_name = "PATH")]
        description_file: Option<PathBuf>,
    },
    Update {
        milestone_id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        target_date: Option<String>,
    },
    Delete {
        milestone_id: String,
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectStatusAction {
    Edit {
        update_id: String,
        #[arg(long, required_unless_present = "body_file")]
        body: Option<String>,
        /// Read the body from a file (`-` reads stdin).
        #[arg(long, value_name = "PATH")]
        body_file: Option<PathBuf>,
        #[arg(long)]
        health: Option<String>,
    },
    Archive {
        update_id: String,
        #[arg(long)]
        confirm: bool,
    },
}

#[derive(Debug, Args)]
pub struct ProjectCreateArgs {
    /// Project name.
    #[arg(long)]
    pub name: String,
    /// Comma-separated team keys or IDs the project belongs to (e.g. ENG,DES).
    #[arg(long, value_delimiter = ',', required = true)]
    pub team: Vec<String>,
    #[arg(long)]
    pub description: Option<String>,
    /// Read the description from a file (`-` reads stdin).
    #[arg(long, value_name = "PATH")]
    pub description_file: Option<PathBuf>,
    /// Lead's name, email, or user ID.
    #[arg(long)]
    pub lead: Option<String>,
    /// Status name, ID, or category (e.g. planned, started).
    #[arg(long)]
    pub status: Option<String>,
    /// Target date as YYYY-MM-DD.
    #[arg(long)]
    pub target_date: Option<String>,
    /// Start date as YYYY-MM-DD.
    #[arg(long)]
    pub start_date: Option<String>,
}

#[derive(Debug, Args)]
pub struct ProjectUpdateArgs {
    /// Project name or ID.
    pub project: String,
    #[arg(long)]
    pub name: Option<String>,
    #[arg(long)]
    pub description: Option<String>,
    /// Read the description from a file (`-` reads stdin).
    #[arg(long, value_name = "PATH")]
    pub description_file: Option<PathBuf>,
    /// Write only if the project's `updatedAt` in Linear is still this value; otherwise fail
    /// with a conflict.
    #[arg(long, value_name = "TIMESTAMP")]
    pub expected_updated_at: Option<String>,
    /// Lead's name, email, or user ID; `none` removes the lead.
    #[arg(long)]
    pub lead: Option<String>,
    /// Status name, ID, or category (e.g. started, completed).
    #[arg(long)]
    pub status: Option<String>,
    /// Target date as YYYY-MM-DD; `none` clears it.
    #[arg(long)]
    pub target_date: Option<String>,
    /// Start date as YYYY-MM-DD; `none` clears it.
    #[arg(long)]
    pub start_date: Option<String>,
}

/// `linear documents`: a subcommand, or `--project` on its own to list one project's documents.
#[derive(Debug, Args)]
pub struct DocumentsCmd {
    #[command(subcommand)]
    pub action: Option<DocumentsAction>,
    /// Only documents of this project (name or ID).
    #[arg(long)]
    pub project: Option<String>,
}

/// Document subcommands under `linear documents`; without one, documents are listed.
#[derive(Debug, Subcommand)]
pub enum DocumentsAction {
    /// Move a document to the trash.
    Delete {
        document: String,
        #[arg(long)]
        confirm: bool,
    },
    /// Restore a trashed document.
    Unarchive { document: String },
    /// List documents, most recently updated first.
    List {
        /// Only documents of this project (name or ID).
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        issue: Option<String>,
    },
    /// Show a document with its Markdown content.
    Get {
        /// Document title, slug ID, or ID.
        document: String,
        /// Re-read the document from Linear first.
        #[arg(long)]
        refresh: bool,
    },
    /// Search cached documents by title and content.
    Search {
        query: String,
        /// Maximum number of matches to return.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Create a document on a project or issue.
    Create {
        #[arg(long)]
        title: String,
        /// Project the document belongs to (name or ID).
        #[arg(long, required_unless_present = "issue", conflicts_with = "issue")]
        project: Option<String>,
        #[arg(long)]
        issue: Option<String>,
        #[command(flatten)]
        body: DocumentBodyArgs,
    },
    /// Change a document's title or replace its content.
    Update {
        /// Document title, slug ID, or ID.
        document: String,
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        body: DocumentBodyArgs,
        /// Write only if the document's `updatedAt` in Linear is still this value; otherwise
        /// fail with a conflict.
        #[arg(long, value_name = "TIMESTAMP")]
        expected_updated_at: Option<String>,
    },
}

#[derive(Debug, Args, Default)]
pub struct DocumentBodyArgs {
    /// Markdown content.
    #[arg(
        long = "body",
        visible_alias = "content",
        conflicts_with = "content_file"
    )]
    pub content: Option<String>,
    /// Read the Markdown content from a file (`-` reads stdin).
    #[arg(
        long = "body-file",
        visible_alias = "content-file",
        value_name = "PATH"
    )]
    pub content_file: Option<PathBuf>,
}

/// Initiative subcommands under `linear initiatives`; without one, initiatives are listed.
#[derive(Debug, Subcommand)]
pub enum InitiativesAction {
    /// List initiatives.
    List,
    /// Show an initiative with the projects it groups.
    Get {
        /// Initiative name or ID.
        initiative: String,
    },
}

/// Saved-view subcommands under `linear views`; without one, views are listed.
#[derive(Debug, Subcommand)]
pub enum ViewsAction {
    /// Save an issue filter as a new view.
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        team: Option<String>,
        #[arg(long)]
        shared: bool,
        #[command(flatten)]
        filters: ViewFilterArgs,
    },
    /// Change the name or filters of a saved view.
    Update {
        view: String,
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        filters: ViewFilterArgs,
    },
    /// Delete a saved view.
    Delete {
        view: String,
        #[arg(long)]
        confirm: bool,
    },
    /// List saved views.
    List,
    /// List the issues a saved view selects.
    Issues {
        /// View name or ID.
        view: String,
        /// Ask Linear which issues the view selects now.
        #[arg(long)]
        refresh: bool,
    },
}

#[derive(Debug, Args)]
pub struct ViewFilterArgs {
    /// Workflow state names, types, or IDs.
    #[arg(long, value_delimiter = ',')]
    pub state: Vec<String>,
    /// Linear priorities (0=None, 1=Urgent, 2=High, 3=Medium, 4=Low).
    #[arg(long, value_delimiter = ',')]
    pub priority: Vec<i32>,
    /// Assignee names or IDs, or "none" for unassigned.
    #[arg(long, value_delimiter = ',')]
    pub assignee: Vec<String>,
    /// Label names or IDs.
    #[arg(long, value_delimiter = ',')]
    pub label: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum FavoritesAction {
    /// List favorites.
    List,
    /// Add one item to Favorites.
    Add(FavoriteTargetArgs),
    /// Remove a favorite by its favorite ID.
    Remove { id: String },
}

#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct FavoriteTargetArgs {
    #[arg(long)]
    pub issue: Option<String>,
    #[arg(long)]
    pub project: Option<String>,
    #[arg(long)]
    pub view: Option<String>,
    #[arg(long)]
    pub document: Option<String>,
}
