//! Documents on [`LinearService`]: list, read, search, create, and update.

use anyhow::Result;

pub use crate::linear::documents::DocumentTarget;

use super::{issue_extras::demo_id, resolve, LinearService, ServiceBackend};
use crate::{
    demo,
    models::{CodedError, DocumentSearchHit, LinearDocument},
    sync::now_rfc3339,
};

/// Input for [`LinearService::create_document`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreateDocumentRequest {
    pub title: String,
    /// Markdown body.
    pub content: Option<String>,
    /// Name or ID of the project the document belongs to.
    pub project: String,
}

/// Input for [`LinearService::update_document`]; unset fields are left alone.
#[derive(Debug, Clone, Default)]
pub struct UpdateDocumentRequest {
    pub title: Option<String>,
    /// Markdown body, replacing the current one.
    pub content: Option<String>,
    /// `updatedAt` the caller read; a different current value fails with `conflict`.
    pub expected_updated_at: Option<String>,
}

impl LinearService {
    /// Lists cached documents without their content, most recently updated first,
    /// optionally only those of one project.
    pub async fn list_documents(&self, project: Option<&str>) -> Result<Vec<LinearDocument>> {
        self.list_documents_for(project, None).await
    }

    pub async fn list_documents_by_issue(&self, issue: &str) -> Result<Vec<LinearDocument>> {
        self.list_documents_for(None, Some(issue)).await
    }

    /// Lists cached documents, optionally only those of one project and/or one issue.
    pub async fn list_documents_for(
        &self,
        project: Option<&str>,
        issue: Option<&str>,
    ) -> Result<Vec<LinearDocument>> {
        self.ensure_knowledge_ready().await?;
        let project_id = match project {
            Some(spec) => {
                self.ensure_metadata_ready().await?;
                Some(resolve::resolve_project(&self.storage, spec)?.id)
            }
            None => None,
        };
        let issue_id = match issue {
            Some(spec) => Some(self.get_issue(spec).await?.issue.id),
            None => None,
        };
        self.storage
            .list_documents(project_id.as_deref(), issue_id.as_deref())
    }

    /// Returns a cached document with its content.
    pub async fn get_document(&self, spec: &str) -> Result<LinearDocument> {
        self.ensure_knowledge_ready().await?;
        resolve::resolve_document(&self.storage, spec)
    }

    /// Re-reads a document from Linear and caches it. Offline demo data is returned as is.
    pub async fn refresh_document(&self, spec: &str) -> Result<LinearDocument> {
        let ServiceBackend::Live { client } = &self.backend else {
            return self.get_document(spec).await;
        };
        // A document created elsewhere since the last sync is not cached yet; Linear still
        // knows it by ID.
        let id = resolve::resolve_document(&self.storage, spec)
            .map_or_else(|_| spec.trim().to_string(), |d| d.id);
        let document = client.get_document(&id).await?;
        self.storage
            .upsert_documents(std::slice::from_ref(&document))?;
        Ok(document)
    }

    /// Searches cached documents by title and content.
    pub async fn search_documents(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<DocumentSearchHit>> {
        self.ensure_knowledge_ready().await?;
        self.storage
            .search_documents(query, if limit == 0 { 20 } else { limit })
    }

    pub async fn create_document(&self, req: &CreateDocumentRequest) -> Result<LinearDocument> {
        let target = DocumentTarget::Project(req.project.clone());
        self.create_document_for(&target, &req.title, req.content.as_deref())
            .await
    }

    pub async fn create_document_for(
        &self,
        target: &DocumentTarget,
        title: &str,
        content: Option<&str>,
    ) -> Result<LinearDocument> {
        let title = title.trim();
        if title.is_empty() {
            return Err(CodedError::invalid_argument("document title must not be empty").into());
        }
        let (target, project_name) = match target {
            DocumentTarget::Project(spec) => {
                self.ensure_metadata_ready().await?;
                let project = resolve::resolve_project(&self.storage, spec)?;
                (DocumentTarget::Project(project.id), Some(project.name))
            }
            DocumentTarget::Issue(spec) => {
                let id = self.get_issue(spec).await?.issue.id;
                (DocumentTarget::Issue(id), None)
            }
        };
        let document = match &self.backend {
            ServiceBackend::Demo { seq, .. } => {
                let id = demo_id("doc", seq);
                let now = now_rfc3339();
                let (project_id, issue_id) = match target {
                    DocumentTarget::Project(id) => (Some(id), None),
                    DocumentTarget::Issue(id) => (None, Some(id)),
                };
                LinearDocument {
                    archived: false,
                    url: format!("https://linear.app/bitefoundry-demo/document/{id}"),
                    slug_id: id.clone(),
                    id,
                    title: title.to_string(),
                    content: Some(content.unwrap_or_default().into()),
                    icon: None,
                    issue_id,
                    project_id,
                    project_name,
                    initiative_id: None,
                    initiative_name: None,
                    creator_name: Some(demo::demo_viewer_context().viewer.display_name),
                    created_at: now.clone(),
                    updated_at: now,
                }
            }
            ServiceBackend::Live { client } => {
                client.create_document(title, content, &target).await?
            }
        };
        self.storage
            .upsert_documents(std::slice::from_ref(&document))?;
        Ok(document)
    }

    pub async fn delete_document(&self, spec: &str) -> Result<LinearDocument> {
        let mut document = self.get_document(spec).await?;
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_document(&document.id).await?;
        }
        document.archived = true;
        self.storage
            .upsert_documents(std::slice::from_ref(&document))?;
        Ok(document)
    }

    pub async fn unarchive_document(&self, spec: &str) -> Result<LinearDocument> {
        let archived = self.storage.archived_documents()?;
        let spec = spec.trim();
        let cached = archived
            .iter()
            .find(|d| d.slug_id == spec)
            .cloned()
            .or_else(|| resolve::pick_by_name(&archived, spec, |d| &d.id, |d| &d.title));
        let mut document = match &self.backend {
            ServiceBackend::Live { client } => {
                client
                    .unarchive_document(cached.as_ref().map_or(spec, |d| d.id.as_str()))
                    .await?
            }
            ServiceBackend::Demo { .. } => cached.ok_or_else(|| {
                CodedError::not_found(format!("Archived document not found: {spec}"))
            })?,
        };
        document.archived = false;
        self.storage
            .upsert_documents(std::slice::from_ref(&document))?;
        Ok(document)
    }

    pub async fn update_document(
        &self,
        spec: &str,
        req: &UpdateDocumentRequest,
    ) -> Result<LinearDocument> {
        let title = req.title.as_deref().map(str::trim);
        if title.is_none() && req.content.is_none() {
            return Err(CodedError::invalid_argument("no document fields to update").into());
        }
        if title.is_some_and(str::is_empty) {
            return Err(CodedError::invalid_argument("document title must not be empty").into());
        }
        let mut document = self.get_document(spec).await?;
        let expected = req.expected_updated_at.as_deref();
        let stored = Some(document.updated_at.as_str());
        self.check_updated_at(expected, "document", &document.id, stored)
            .await?;
        match &self.backend {
            ServiceBackend::Demo { .. } => {
                if let Some(title) = title {
                    document.title = title.to_string();
                }
                if let Some(content) = &req.content {
                    document.content = Some(content.clone());
                }
                document.updated_at = now_rfc3339();
            }
            ServiceBackend::Live { client } => {
                document = client
                    .update_document(&document.id, title, req.content.as_deref())
                    .await?;
            }
        }
        self.storage
            .upsert_documents(std::slice::from_ref(&document))?;
        Ok(document)
    }
}
