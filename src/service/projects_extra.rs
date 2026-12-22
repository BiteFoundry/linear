use anyhow::Result;

use super::{issue_extras::demo_id, resolve, LinearService, ServiceBackend};
use crate::models::{
    CodedError, LinearProject, MilestoneInput, ProjectHealth, ProjectLabel, ProjectLink,
    ProjectMilestone, ProjectUpdate,
};

impl LinearService {
    pub async fn save_project_link(
        &self,
        project: &str,
        id: Option<&str>,
        label: Option<&str>,
        url: Option<&str>,
    ) -> Result<ProjectLink> {
        let (project, mut link) = match (id, label, url) {
            (Some(_), None, None) => {
                return Err(CodedError::invalid_argument("Pass --label or --url").into())
            }
            (Some(id), _, _) => self.project_link(project, id).await?,
            (None, Some(label), Some(url)) => {
                let link = ProjectLink {
                    id: String::new(),
                    label: label.into(),
                    url: url.into(),
                };
                (self.get_project(project).await?.project.id, link)
            }
            _ => return Err(CodedError::invalid_argument("Pass --label and --url").into()),
        };
        if let ServiceBackend::Live { client } = &self.backend {
            link = match id {
                Some(id) => client.update_project_link(id, label, url).await?,
                None => {
                    client
                        .create_project_link(&project, &link.label, &link.url)
                        .await?
                }
            };
        } else if let ServiceBackend::Demo { seq, .. } = &self.backend {
            link.label = label.map_or(link.label, str::to_owned);
            link.url = url.map_or(link.url, str::to_owned);
            link.id = id.map_or_else(|| demo_id("plink", seq), str::to_owned);
        }
        self.storage
            .change_project_link(&project, &link.id, Some(&link))?;
        Ok(link)
    }
    pub async fn delete_project_link(&self, project: &str, id: &str) -> Result<ProjectLink> {
        let (project_id, link) = self.project_link(project, id).await?;
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_project_link(id).await?;
        }
        self.storage.change_project_link(&project_id, id, None)?;
        Ok(link)
    }

    async fn project_link(&self, project: &str, id: &str) -> Result<(String, ProjectLink)> {
        let mut detail = self.get_project(project).await?;
        let links = &detail.overview.external_links;
        if !links.iter().any(|link| link.id == id) {
            detail = self.refresh_project(project).await?;
        }
        let missing =
            || CodedError::not_found(format!("Link {id} does not belong to project {project}"));
        let links = detail.overview.external_links;
        let link = links
            .into_iter()
            .find(|link| link.id == id)
            .ok_or_else(missing)?;
        Ok((detail.project.id, link))
    }

    pub async fn create_project_label(
        &self,
        name: &str,
        color: Option<&str>,
    ) -> Result<ProjectLabel> {
        let label = match &self.backend {
            ServiceBackend::Live { client } => client.create_project_label(name, color).await?,
            ServiceBackend::Demo { seq, .. } => ProjectLabel {
                id: demo_id("plabel", seq),
                name: name.into(),
                color: color.unwrap_or("#8a8f98").into(),
                is_group: false,
            },
        };
        self.storage.upsert_project_label(&label)?;
        Ok(label)
    }

    pub async fn delete_project(&self, spec: &str) -> Result<LinearProject> {
        self.ensure_metadata_ready().await?;
        let mut project = resolve::resolve_project(&self.storage, spec)?;
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_project(&project.id).await?;
        }
        project.archived = true;
        self.storage.upsert_project(&project)?;
        Ok(project)
    }

    pub async fn unarchive_project(&self, spec: &str) -> Result<LinearProject> {
        let cached = resolve::pick_by_name(
            &self.storage.archived_projects()?,
            spec.trim(),
            |p| &p.id,
            |p| &p.name,
        );
        let mut project = match &self.backend {
            ServiceBackend::Live { client } => {
                client
                    .unarchive_project(cached.as_ref().map_or(spec.trim(), |p| p.id.as_str()))
                    .await?
            }
            ServiceBackend::Demo { .. } => cached.ok_or_else(|| {
                CodedError::not_found(format!("Archived project not found: {spec}"))
            })?,
        };
        project.archived = false;
        self.storage.upsert_project(&project)?;
        Ok(project)
    }

    pub async fn list_project_labels(&self) -> Result<Vec<ProjectLabel>> {
        if let ServiceBackend::Live { client } = &self.backend {
            let labels = client.list_project_labels().await?;
            self.storage
                .upsert_workspace_metadata(&crate::models::WorkspaceMetadata {
                    project_labels: Some(labels.clone()),
                    ..Default::default()
                })?;
            return Ok(labels);
        }
        self.storage.list_project_labels()
    }

    pub async fn set_project_label(&self, spec: &str, label: &str, add: bool) -> Result<()> {
        let project = self.get_project(spec).await?;
        let mut labels = self.storage.list_project_labels()?;
        if labels.is_empty() {
            labels = self.list_project_labels().await?;
        }
        let label = resolve::pick_by_name(&labels, label.trim(), |l| &l.id, |l| &l.name)
            .ok_or_else(|| CodedError::not_found(format!("Project label not found: {label}")))?;
        let labels = match &self.backend {
            ServiceBackend::Live { client } => client
                .set_project_label(&project.project.id, &label.id, add)
                .await?
                .into_iter()
                .map(|l| (l.id, l.name))
                .collect(),
            ServiceBackend::Demo { .. } => {
                let mut labels: Vec<_> = project
                    .overview
                    .label_ids
                    .into_iter()
                    .zip(project.overview.label_names)
                    .filter(|(id, _)| *id != label.id)
                    .collect();
                if add {
                    labels.push((label.id, label.name));
                }
                labels
            }
        };
        self.storage
            .set_project_labels(&project.project.id, &labels)
    }

    pub async fn create_milestone(
        &self,
        spec: &str,
        input: MilestoneInput,
    ) -> Result<ProjectMilestone> {
        let project = self.get_project(spec).await?;
        let input = milestone_dates(input)?;
        let name = input
            .name
            .clone()
            .ok_or_else(|| CodedError::invalid_argument("milestone name is required"))?;
        let result = match &self.backend {
            ServiceBackend::Live { client } => {
                client.create_milestone(&project.project.id, &input).await?
            }
            ServiceBackend::Demo { seq, .. } => {
                let sort_order = project
                    .milestones
                    .last()
                    .map_or(0.0, |m| m.sort_order + 1.0);
                ProjectMilestone {
                    id: demo_id("milestone", seq),
                    project_id: project.project.id,
                    name,
                    description: input.description,
                    target_date: input.target_date.filter(|d| !d.is_empty()),
                    sort_order,
                    progress: 0.0,
                }
            }
        };
        self.storage.upsert_milestone(&result)?;
        Ok(result)
    }

    pub async fn update_milestone(
        &self,
        id: &str,
        input: MilestoneInput,
    ) -> Result<ProjectMilestone> {
        let input = milestone_dates(input)?;
        let result = match &self.backend {
            ServiceBackend::Live { client } => client.update_milestone(id, &input).await?,
            ServiceBackend::Demo { .. } => {
                let mut milestone = self
                    .storage
                    .get_milestone(id)?
                    .ok_or_else(|| CodedError::not_found(format!("Milestone not found: {id}")))?;
                if let Some(name) = input.name {
                    milestone.name = name;
                }
                if let Some(description) = input.description {
                    milestone.description = Some(description);
                }
                if let Some(date) = input.target_date {
                    milestone.target_date = (!date.is_empty()).then_some(date);
                }
                milestone
            }
        };
        self.storage.upsert_milestone(&result)?;
        Ok(result)
    }

    pub async fn delete_milestone(&self, id: &str) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_milestone(id).await?;
        }
        self.storage.delete_milestone(id)
    }

    pub async fn edit_project_update(
        &self,
        id: &str,
        body: &str,
        health: Option<ProjectHealth>,
    ) -> Result<ProjectUpdate> {
        let body = body.trim();
        if body.is_empty() {
            return Err(CodedError::invalid_argument("update body must not be empty").into());
        }
        let result = match &self.backend {
            ServiceBackend::Live { client } => client.edit_project_update(id, body, health).await?,
            ServiceBackend::Demo { .. } => {
                let mut update = self.storage.get_project_update(id)?.ok_or_else(|| {
                    CodedError::not_found(format!("Project update not found: {id}"))
                })?;
                update.body = body.into();
                update.health = health.or(update.health);
                update
            }
        };
        self.after_write(self.storage.insert_project_update(&result))?;
        Ok(result)
    }

    pub async fn archive_project_update(&self, id: &str) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            client.archive_project_update(id).await?;
        }
        self.storage.delete_project_update(id)
    }
}

fn milestone_dates(mut input: MilestoneInput) -> Result<MilestoneInput> {
    input.target_date = resolve::parse_date("target date", input.target_date.as_deref())?;
    if let Some(name) = &mut input.name {
        *name = name.trim().to_string();
        if name.is_empty() {
            return Err(CodedError::invalid_argument("milestone name must not be empty").into());
        }
    }
    Ok(input)
}
