//! Projects on [`LinearService`]: detail, create, update, and status updates.

use anyhow::Result;
use chrono::Utc;

use super::{issue_extras::demo_id, resolve, LinearService, ServiceBackend};
use crate::{
    demo,
    models::{
        CodedError, LinearProject, LinearUser, ProjectDetail, ProjectHealth, ProjectInput,
        ProjectStatus, ProjectUpdate,
    },
};

/// High-level project creation input accepting team keys, user names, and status names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreateProjectRequest {
    pub name: String,
    pub description: Option<String>,
    /// Teams the project belongs to; at least one.
    pub teams: Vec<String>,
    pub lead: Option<String>,
    pub status: Option<String>,
    /// `YYYY-MM-DD`.
    pub target_date: Option<String>,
    /// `YYYY-MM-DD`.
    pub start_date: Option<String>,
}

/// High-level project update input; unset fields are left alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateProjectRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    /// A user name, email, or ID, or `none` to remove the lead.
    pub lead: Option<String>,
    /// A status name, ID, or category (`started`, `completed`, ...).
    pub status: Option<String>,
    /// `YYYY-MM-DD`, or `none` to clear it.
    pub target_date: Option<String>,
    /// `YYYY-MM-DD`, or `none` to clear it.
    pub start_date: Option<String>,
    /// `updatedAt` the caller read; a different current value fails with `conflict`.
    pub expected_updated_at: Option<String>,
}

impl UpdateProjectRequest {
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.description.is_none()
            && self.lead.is_none()
            && self.status.is_none()
            && self.target_date.is_none()
            && self.start_date.is_none()
    }
}

/// What the names in a request resolved to, kept to describe the result offline.
#[derive(Default)]
struct Resolved {
    lead: Option<LinearUser>,
    status: Option<ProjectStatus>,
}

impl LinearService {
    /// Returns a project from the cache, with the milestones and status updates it had when
    /// it was last opened (see [`Self::refresh_project`]).
    pub async fn get_project(&self, spec: &str) -> Result<ProjectDetail> {
        self.ensure_metadata_ready().await?;
        let project = resolve::resolve_project(&self.storage, spec)?;
        Ok(self
            .storage
            .get_project_detail(&project.id)?
            .unwrap_or(ProjectDetail {
                project,
                overview: Default::default(),
                milestones: Vec::new(),
                updates: Vec::new(),
            }))
    }

    /// Re-reads a project from Linear with its milestones and recent status updates, and
    /// caches the result. Offline demo data is returned as is.
    pub async fn refresh_project(&self, spec: &str) -> Result<ProjectDetail> {
        let ServiceBackend::Live { client } = &self.backend else {
            return self.get_project(spec).await;
        };
        self.ensure_metadata_ready().await?;
        // A project created elsewhere since the last sync is not cached yet; Linear still
        // knows it by ID.
        let id = resolve::resolve_project(&self.storage, spec)
            .map_or_else(|_| spec.trim().to_string(), |p| p.id);
        let detail = client.get_project_detail(&id).await?;
        self.storage.store_project_detail(&detail)?;
        Ok(detail)
    }

    pub async fn create_project(&self, req: &CreateProjectRequest) -> Result<LinearProject> {
        let name = req.name.trim();
        if name.is_empty() {
            return Err(CodedError::invalid_argument("project name must not be empty").into());
        }
        if req.teams.is_empty() {
            return Err(CodedError::invalid_argument("a project needs at least one team").into());
        }
        self.ensure_metadata_ready().await?;
        let team_ids = req
            .teams
            .iter()
            .map(|team| resolve::resolve_team(&self.storage, team).map(|t| t.id))
            .collect::<Result<Vec<_>>>()?;
        let (mut input, resolved) = self
            .project_input(&UpdateProjectRequest {
                name: Some(name.to_string()),
                description: req.description.clone(),
                lead: req.lead.clone(),
                status: req.status.clone(),
                target_date: req.target_date.clone(),
                start_date: req.start_date.clone(),
                ..Default::default()
            })
            .await?;
        input.team_ids = Some(team_ids);

        let project = match &self.backend {
            ServiceBackend::Demo { seq, .. } => {
                let mut project = LinearProject {
                    id: demo_id("proj", seq),
                    name: name.to_string(),
                    state: "backlog".to_string(),
                    progress: 0.0,
                    archived: false,
                    target_date: None,
                    lead_name: None,
                    description: None,
                    status_name: Some("Backlog".to_string()),
                    health: None,
                    start_date: None,
                    url: None,
                    updated_at: None,
                };
                apply_locally(&mut project, &input, resolved);
                project
            }
            ServiceBackend::Live { client } => client.create_project(&input).await?,
        };
        self.storage.upsert_project(&project)?;
        Ok(project)
    }

    pub async fn update_project(
        &self,
        spec: &str,
        req: &UpdateProjectRequest,
    ) -> Result<LinearProject> {
        if req.is_empty() {
            return Err(CodedError::invalid_argument("no project fields to update").into());
        }
        if req.name.as_deref().is_some_and(|n| n.trim().is_empty()) {
            return Err(CodedError::invalid_argument("project name must not be empty").into());
        }
        self.ensure_metadata_ready().await?;
        let mut project = resolve::resolve_project(&self.storage, spec)?;
        let (input, resolved) = self.project_input(req).await?;
        let expected = req.expected_updated_at.as_deref();
        let stored = project.updated_at.as_deref();
        self.check_updated_at(expected, "project", &project.id, stored)
            .await?;
        match &self.backend {
            ServiceBackend::Demo { .. } => apply_locally(&mut project, &input, resolved),
            ServiceBackend::Live { client } => {
                project = client.update_project(&project.id, &input).await?;
            }
        }
        self.storage.upsert_project(&project)?;
        Ok(project)
    }

    /// Posts a status update to a project. A reported health becomes the project's health.
    pub async fn post_project_update(
        &self,
        spec: &str,
        body: &str,
        health: Option<ProjectHealth>,
    ) -> Result<ProjectUpdate> {
        let body = body.trim();
        if body.is_empty() {
            return Err(CodedError::invalid_argument("update body must not be empty").into());
        }
        self.ensure_metadata_ready().await?;
        let mut project = resolve::resolve_project(&self.storage, spec)?;
        let update = match &self.backend {
            ServiceBackend::Demo { seq, .. } => ProjectUpdate {
                id: demo_id("pupd", seq),
                project_id: project.id.clone(),
                body: body.to_string(),
                health,
                user_name: Some(demo::demo_viewer_context().viewer.display_name),
                created_at: Utc::now().to_rfc3339(),
                url: None,
            },
            ServiceBackend::Live { client } => {
                client
                    .create_project_update(&project.id, body, health)
                    .await?
            }
        };
        self.after_write(self.storage.insert_project_update(&update))?;
        if update.health.is_some() && update.health != project.health {
            project.health = update.health;
            self.after_write(self.storage.upsert_project(&project))?;
        }
        Ok(update)
    }

    /// Lists the statuses this workspace's projects can be in.
    pub async fn list_project_statuses(&self) -> Result<Vec<ProjectStatus>> {
        match &self.backend {
            ServiceBackend::Demo { .. } => Ok(demo::demo_project_statuses()),
            ServiceBackend::Live { client } => client.list_project_statuses().await,
        }
    }

    /// Resolves a status by ID or name, then by category (case-insensitive).
    async fn resolve_project_status(&self, spec: &str) -> Result<ProjectStatus> {
        let needle = spec.trim();
        let statuses = self.list_project_statuses().await?;
        statuses
            .iter()
            .find(|s| s.id == needle || s.name.eq_ignore_ascii_case(needle))
            .or_else(|| {
                statuses
                    .iter()
                    .find(|s| s.kind.eq_ignore_ascii_case(needle))
            })
            .cloned()
            .ok_or_else(|| {
                CodedError::not_found(format!("Project status not found: {needle}")).into()
            })
    }

    async fn project_input(&self, req: &UpdateProjectRequest) -> Result<(ProjectInput, Resolved)> {
        let mut resolved = Resolved::default();
        let lead_id = match req.lead.as_deref().map(str::trim) {
            None => None,
            Some(spec) if spec.is_empty() || spec.eq_ignore_ascii_case("none") => {
                Some(String::new())
            }
            Some(spec) => {
                let user = resolve::resolve_user(&self.storage, spec)?;
                let id = user.id.clone();
                resolved.lead = Some(user);
                Some(id)
            }
        };
        if let Some(spec) = req.status.as_deref() {
            resolved.status = Some(self.resolve_project_status(spec).await?);
        }
        let input = ProjectInput {
            name: req.name.as_deref().map(|n| n.trim().to_string()),
            description: req.description.clone(),
            team_ids: None,
            lead_id,
            status_id: resolved.status.as_ref().map(|s| s.id.clone()),
            target_date: resolve::parse_date("target date", req.target_date.as_deref())?,
            start_date: resolve::parse_date("start date", req.start_date.as_deref())?,
        };
        Ok((input, resolved))
    }
}

/// Applies a write to the cached project the way Linear would, for the offline demo.
fn apply_locally(project: &mut LinearProject, input: &ProjectInput, resolved: Resolved) {
    let non_empty = |text: &String| Some(text.clone()).filter(|t| !t.is_empty());
    if let Some(name) = &input.name {
        project.name.clone_from(name);
    }
    if let Some(description) = &input.description {
        project.description = non_empty(description);
    }
    if input.lead_id.is_some() {
        project.lead_name = resolved.lead.map(|user| user.display_name);
    }
    if let Some(status) = resolved.status {
        project.state = status.kind;
        project.status_name = Some(status.name);
    }
    if let Some(date) = &input.target_date {
        project.target_date = non_empty(date);
    }
    if let Some(date) = &input.start_date {
        project.start_date = non_empty(date);
    }
}
