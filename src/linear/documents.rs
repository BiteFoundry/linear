//! Documents: paged list, detail, create, and update.

use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::{
    types::{NodeConnection, PageInfo, WireIssueParentRef, WireProjectLead},
    LinearClient,
};
use crate::models::LinearDocument;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentTarget {
    Project(String),
    Issue(String),
}

pub(super) const DOCUMENT_FIELDS: &str =
    "id title content icon slugId url createdAt updatedAt archivedAt \
     trashed creator { name displayName } project { id name } issue { id identifier } initiative { id name }";

/// One page of documents, most recently updated first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentPage {
    pub documents: Vec<LinearDocument>,
    /// Documents that were archived or moved to the trash.
    pub removed: Vec<LinearDocument>,
    pub page_info: PageInfo,
}

#[derive(Debug, Deserialize)]
struct WireParent {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDocument {
    id: String,
    title: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    slug_id: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    created_at: String,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    archived_at: Option<String>,
    #[serde(default)]
    trashed: Option<bool>,
    #[serde(default)]
    creator: Option<WireProjectLead>,
    #[serde(default)]
    project: Option<WireParent>,
    issue: Option<WireIssueParentRef>,
    #[serde(default)]
    initiative: Option<WireParent>,
}

impl WireDocument {
    pub(crate) fn is_removed(&self) -> bool {
        self.archived_at.is_some() || self.trashed == Some(true)
    }
}

impl From<WireDocument> for LinearDocument {
    fn from(raw: WireDocument) -> Self {
        let archived = raw.is_removed();
        let (project_id, project_name) = raw.project.map(|p| (p.id, p.name)).unzip();
        let (initiative_id, initiative_name) = raw.initiative.map(|i| (i.id, i.name)).unzip();
        Self {
            archived,
            id: raw.id,
            title: raw.title,
            content: Some(raw.content.unwrap_or_default()),
            icon: raw.icon,
            slug_id: raw.slug_id,
            url: raw.url,
            issue_id: raw.issue.map(|issue| issue.id),
            project_id,
            project_name,
            initiative_id,
            initiative_name,
            creator_name: raw.creator.and_then(WireProjectLead::into_name),
            created_at: raw.created_at,
            updated_at: raw.updated_at,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct DocumentsData {
    documents: NodeConnection<WireDocument>,
}

#[derive(Debug, Deserialize)]
struct DocumentData {
    document: WireDocument,
}

impl LinearClient {
    /// Fetches a page of documents with their content. With `updated_after`, only documents
    /// changed since then are returned, including archived and trashed ones.
    pub async fn list_documents_page(
        &self,
        updated_after: Option<&str>,
        after: Option<&str>,
        first: usize,
    ) -> Result<DocumentPage> {
        let (name, extra_var, extra_args) = if updated_after.is_some() {
            (
                "DocumentsDelta",
                ", $updatedAfter: DateTimeOrDuration!",
                "includeArchived: true, filter: { updatedAt: { gte: $updatedAfter } }",
            )
        } else {
            ("DocumentsPage", "", "")
        };
        let query = format!(
            r#"
query {name}($first: Int!, $after: String{extra_var}) {{
  documents(first: $first, after: $after, orderBy: updatedAt, {extra_args}) {{
    nodes {{ {DOCUMENT_FIELDS} }}
    pageInfo {{ hasNextPage endCursor }}
  }}
}}
"#
        );
        let mut variables = json!({ "first": first, "after": after });
        if let Some(since) = updated_after {
            variables["updatedAfter"] = json!(since);
        }
        let data: DocumentsData = self.execute_graphql(&query, Some(variables)).await?;
        let (removed, documents): (Vec<_>, Vec<_>) = data
            .documents
            .nodes
            .into_iter()
            .partition(WireDocument::is_removed);
        Ok(DocumentPage {
            documents: documents.into_iter().map(Into::into).collect(),
            removed: removed.into_iter().map(Into::into).collect(),
            page_info: data.documents.page_info.unwrap_or_default(),
        })
    }

    /// Fetches one document by ID or slug ID.
    pub async fn get_document(&self, id: &str) -> Result<LinearDocument> {
        let query = format!(
            "query DocumentDetail($id: String!) {{ document(id: $id) {{ {DOCUMENT_FIELDS} }} }}"
        );
        let data: DocumentData = self
            .execute_graphql(&query, Some(json!({ "id": id.trim() })))
            .await?;
        Ok(data.document.into())
    }

    pub async fn delete_document(&self, id: &str) -> Result<()> {
        self.catalog_delete("documentDelete", id).await
    }

    pub async fn unarchive_document(&self, id: &str) -> Result<LinearDocument> {
        let document: WireDocument = self
            .catalog_restore("documentUnarchive", id, DOCUMENT_FIELDS)
            .await?;
        Ok(document.into())
    }

    pub async fn create_document(
        &self,
        title: &str,
        content: Option<&str>,
        target: &DocumentTarget,
    ) -> Result<LinearDocument> {
        let query = format!(
            r#"
mutation CreateDocument($input: DocumentCreateInput!) {{
  documentCreate(input: $input) {{
    success
    document {{ {DOCUMENT_FIELDS} }}
  }}
}}
"#
        );
        let mut input = Map::new();
        input.insert("title".into(), json!(title));
        if let Some(content) = content {
            input.insert("content".into(), json!(content));
        }
        let (field, id) = match target {
            DocumentTarget::Project(id) => ("projectId", id),
            DocumentTarget::Issue(id) => ("issueId", id),
        };
        input.insert(field.into(), json!(id));
        let document: WireDocument = self
            .mutate(
                &query,
                json!({ "input": Value::Object(input) }),
                "documentCreate",
                "document",
            )
            .await?;
        Ok(document.into())
    }

    /// Changes a document's title, content, or both.
    pub async fn update_document(
        &self,
        id: &str,
        title: Option<&str>,
        content: Option<&str>,
    ) -> Result<LinearDocument> {
        let query = format!(
            r#"
mutation UpdateDocument($id: String!, $input: DocumentUpdateInput!) {{
  documentUpdate(id: $id, input: $input) {{
    success
    document {{ {DOCUMENT_FIELDS} }}
  }}
}}
"#
        );
        let mut input = Map::new();
        if let Some(title) = title {
            input.insert("title".into(), json!(title));
        }
        if let Some(content) = content {
            input.insert("content".into(), json!(content));
        }
        let document: WireDocument = self
            .mutate(
                &query,
                json!({ "id": id.trim(), "input": Value::Object(input) }),
                "documentUpdate",
                "document",
            )
            .await?;
        Ok(document.into())
    }
}
