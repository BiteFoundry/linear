//! Overlay, picker, modal, and side-effect types used by [`super::state::TuiState`].

use bitefoundry_theme::{ThemePickerLayout, ThemePickerState};
use bitefoundry_tui_chrome::{
    ConfirmModalLayout, ConfirmSpec, ContextMenuState, ListModalState, PaletteState,
};
use bitefoundry_tui_preview::HtmlPreviewState;

use crate::{
    models::{
        IssueAttachment, IssueReaction, IssueRelation, IssueRelationKind, LinearIssue,
        ProjectHealth,
    },
    service::{CreateIssueRequest, UpdateIssueRequest},
    ui::{
        filter_bar::FilterDim, registry::LinearActionId, state_catalog::ProjectRequest,
        state_knowledge::DocumentRequest,
    },
};

/// Kind of quick property picker rendered through `ListModalState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Status,
    Priority,
    Assignee,
    Members,
    Cycle,
    Project,
    Estimate,
    Reminder,
    Milestone,
    MoveTeam,
    TriageDuplicate,
    TriageSnooze,
    /// Inbox snooze length; the picker's `issue_id` carries the notification id.
    Snooze,
    /// Health to report with a project status update; `issue_id` carries the project id.
    ProjectHealth,
    Catalog(super::action::overlays_projects::CatalogPicker),
    /// Relation kinds to add, followed by the issue's relations to remove.
    Relation,
    /// The issue's attachments; choosing one opens its URL.
    Attachment,
    /// The issue's comments; choosing one opens [`Self::CommentAction`] for it.
    Comment,
    /// Reply, react, edit, or delete; each option id is `<verb>:<comment id>`.
    CommentAction,
    /// Emoji to react with; each option id is `<comment id, or empty for the issue>|<emoji>`.
    Reaction,
    /// View options (see `filter_bar.rs`): the properties to filter by, the checklist of one
    /// property's values, the sort orders, and the groupings.
    Filter,
    FilterValue(FilterDim),
    Sort,
    Group,
    /// The cycles the Left Rail's cycle entry can show; `issue_id` is unused.
    CycleView,
    SaveView,
}

/// Active input field inside the `c` Create Issue modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CreateField {
    #[default]
    Title,
    Team,
    Priority,
    Description,
    Template,
}

impl CreateField {
    pub const fn next(self) -> Self {
        match self {
            Self::Title => Self::Description,
            Self::Description => Self::Team,
            Self::Team => Self::Template,
            Self::Template => Self::Priority,
            Self::Priority => Self::Title,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Title => Self::Priority,
            Self::Priority => Self::Template,
            Self::Template => Self::Team,
            Self::Team => Self::Description,
            Self::Description => Self::Title,
        }
    }
}

/// State for the `c` Create Issue modal.
#[derive(Debug, Clone)]
pub struct CreateIssueModal {
    pub teams: Vec<(String, String)>, // (key, name)
    pub team_idx: usize,
    pub template_id: Option<String>,
    pub labels: Option<Vec<String>>,
    pub title: String,
    pub priority: i32,
    pub description: String,
    pub field: CreateField,
}

impl CreateIssueModal {
    pub fn has_draft(&self) -> bool {
        !self.title.trim().is_empty()
            || !self.description.trim().is_empty()
            || self.template_id.is_some()
            || self.labels.is_some()
            || self.priority != 0
    }
}

/// What the Comment composer writes when submitted.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CommentTarget {
    /// A new top-level comment on the issue.
    #[default]
    New,
    /// A reply in the thread of this comment id.
    Reply(String),
    /// A new body for this comment id.
    Edit(String),
    /// A status update on a project, reporting this health; the modal's `issue_id` and
    /// `identifier` carry the project's id and name.
    ProjectUpdate(Option<ProjectHealth>),
    EditProjectUpdate {
        id: String,
        health: Option<ProjectHealth>,
    },
}

/// State for the `m` Comment composer modal.
#[derive(Debug, Clone)]
pub struct CommentModal {
    pub issue_id: String,
    pub identifier: String,
    pub title: String,
    pub body: String,
    pub initial_body: String,
    pub target: CommentTarget,
    pub mention_selection: Option<usize>,
}

impl CommentModal {
    pub fn has_draft(&self) -> bool {
        self.body != self.initial_body && !self.body.trim().is_empty()
    }
}

/// The single value a [`PromptModal`] asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// `YYYY-MM-DD`, or empty to clear the due date.
    DueDate,
    Reminder,
    RestoreIssue,
    RestoreCatalog(super::state_catalog::Catalog),
    AttachFile,
    AttachUrl,
    ViewName,
    /// Title of a new sub-issue.
    SubIssue,
    /// Identifier of the issue to relate to, read from the open issue's side.
    Relate(IssueRelationKind),
}

/// State for the one-line prompt that sets a property of an issue.
#[derive(Debug, Clone)]
pub struct PromptModal {
    pub kind: PromptKind,
    pub issue_id: String,
    pub identifier: String,
    pub value: String,
}

/// A read or write behind the inspector: when it lands, the issue's comments, relations,
/// attachments, and reactions are replaced by what the cache then holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailRequest {
    /// Re-read the issue from Linear.
    Refresh,
    Link {
        kind: IssueRelationKind,
        other: String,
    },
    Unlink {
        relation_id: String,
    },
    Reply {
        comment_id: String,
        body: String,
    },
    EditComment {
        comment_id: String,
        body: String,
    },
    DeleteComment {
        comment_id: String,
    },
    SetCommentResolved {
        comment_id: String,
        resolved: bool,
    },
    AttachFile(std::path::PathBuf),
    AttachUrl(String),
    AttachmentTitle(String, String),
    React {
        comment_id: Option<String>,
        emoji: String,
    },
    Unreact {
        reaction_id: String,
    },
}

/// Relations, attachments, and reactions of an issue, as far as the cache knows them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssueExtras {
    pub truncated_collections: Vec<String>,
    pub relations: Vec<IssueRelation>,
    pub attachments: Vec<IssueAttachment>,
    pub reactions: Vec<IssueReaction>,
}

/// Action triggered by an item inside the right-click [`ContextMenuState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextAction {
    Action(LinearActionId),
    CopyText { label: &'static str, value: String },
}

/// Active floating modal overlay (strictly one open at a time).
#[derive(Debug, Default)]
pub enum OverlayState {
    #[default]
    None,
    CommandPalette {
        state: PaletteState,
        actions: Vec<LinearActionId>,
    },
    ListPicker {
        kind: PickerKind,
        issue_id: String,
        state: ListModalState,
        option_ids: Vec<String>,
    },
    LabelPicker(super::action::overlays_v03::LabelPicker),
    CreateIssue(CreateIssueModal),
    CatalogForm(super::action::overlays_projects::CatalogForm),
    ConfirmCatalogDelete {
        target: super::action::overlays_projects::CatalogDelete,
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    CommentComposer(CommentModal),
    Prompt(PromptModal),
    ConfirmDeleteView {
        view_id: String,
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    ConfirmDeleteIssue {
        issue_id: String,
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    ConfirmDeleteComment {
        issue_id: String,
        comment_id: String,
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    ConfirmArchive {
        issue_id: String,
        identifier: String,
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    ConfirmQuit {
        spec: ConfirmSpec,
        layout: ConfirmModalLayout,
    },
    Help {
        scroll: usize,
    },
    ThemePicker {
        state: Box<ThemePickerState>,
        layout: ThemePickerLayout,
        hover: Option<usize>,
    },
    ContextMenu {
        state: ContextMenuState,
        actions: Vec<ContextAction>,
    },
    HtmlPreview {
        state: Box<HtmlPreviewState>,
        title: String,
    },
}

impl OverlayState {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }

    #[must_use]
    pub fn has_unsaved_edits(&self) -> bool {
        match self {
            Self::CreateIssue(m) => m.has_draft(),
            Self::CommentComposer(m) => m.has_draft(),
            _ => false,
        }
    }
}

/// An Inbox change already applied in memory and still to be written through the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboxWrite {
    SetRead { id: String, read: bool },
    Snooze { id: String, hours: i64 },
    Archive { id: String },
    ReadAll,
    ArchiveAll,
    Unarchive { id: String },
}

#[derive(Debug, Clone)]
pub enum SubmittedDraft {
    Create(Box<CreateIssueModal>),
    Comment(Box<CommentModal>),
}

/// Side effect queued by pure UI reducers and executed by `src/tui/effects.rs`.
#[derive(Debug, Clone)]
pub enum UiEffect {
    SyncWorkspace {
        open_branch: bool,
    },
    SearchRemote(std::sync::Arc<str>),
    SearchRanked {
        term: std::sync::Arc<str>,
        kind: super::state_search::RankedSearch,
    },
    LoadIssueHistory(String),
    CurrentBranchIssue {
        quiet: bool,
    },
    IssueOperation(String, super::action::overlays_v03::IssueOperation),
    CreateIssue(CreateIssueRequest, Option<SubmittedDraft>),
    UpdateIssue {
        issue_id: String,
        identifier: String,
        prev_snapshot: Box<LinearIssue>,
        patch: UpdateIssueRequest,
        summary: String,
    },
    AddComment {
        draft: Option<SubmittedDraft>,
        issue_id: String,
        identifier: String,
        body: String,
    },
    ArchiveIssue {
        issue_id: String,
        identifier: String,
        prev_snapshot: Box<LinearIssue>,
    },
    EditExternal {
        issue_id: String,
        identifier: String,
        current_description: String,
    },
    PrintIssue {
        issue_id: String,
    },
    SaveTheme(String),
    CopyClipboard(String),
    EmitOsc52(String),
    OpenUrl(String),
    ToggleMouseCapture(bool),
    SubmitApiKeyLogin(String),
    StartBrowserLogin,
    InboxWrite(InboxWrite),
    Project {
        draft: Option<SubmittedDraft>,
        project_id: String,
        request: ProjectRequest,
    },
    /// Ask Linear which issues a saved view lists now.
    ManageView(super::state_favorites::ViewAction),
    LoadView {
        view_id: String,
    },
    Detail {
        draft: Option<SubmittedDraft>,
        issue_id: String,
        request: DetailRequest,
    },
    Document {
        document_id: String,
        request: DocumentRequest,
    },
    CreateDocumentInEditor(crate::service::documents::DocumentTarget, String),
    /// Edit a document's Markdown in `$EDITOR`, then save it.
    EditDocument {
        document_id: String,
        content: String,
    },
}

impl UiEffect {
    pub fn is_write(&self) -> bool {
        use super::{action::overlays_v03::IssueOperation, state_favorites::ViewAction};

        match self {
            Self::UpdateIssue { .. }
            | Self::CreateIssue(..)
            | Self::AddComment { .. }
            | Self::ArchiveIssue { .. }
            | Self::InboxWrite(_)
            | Self::CreateDocumentInEditor(..)
            | Self::EditDocument { .. }
            | Self::SaveTheme(_) => true,
            Self::Detail { request, .. } => request.done_message().is_some(),
            Self::IssueOperation(_, op) => !matches!(op, IssueOperation::LoadMilestones(_)),
            Self::Project { request, .. } => request.done_message().is_some(),
            Self::Document { request, .. } => request.done_message().is_some(),
            Self::ManageView(action) => !matches!(action, ViewAction::OpenIssue(_)),
            _ => false,
        }
    }
}
