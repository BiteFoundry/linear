use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

use super::{
    issue_extras::WireAttachment,
    queries::{COMMENT_FIELDS, ISSUE_FIELDS},
    types::{NodeConnection, WireComment, WireIssue},
    LinearClient,
};
use crate::models::issue_stage3::describe_change;
use crate::models::{
    priority_label, CodedError, IssueAttachment, IssueHistoryEntry, IssueTemplate, LinearComment,
    LinearIssue,
};

const TEMPLATES: &str =
    "query Templates { templates { id name description templateData team { id } sortOrder } }";

const HISTORY: &str = r#"
query IssueHistory($id: String!, $limit: Int!) {
  issue(id: $id) {
    history(first: $limit) {
      nodes {
        id createdAt actor { name displayName }
        fromState { name } toState { name }
        fromAssignee { name displayName } toAssignee { name displayName }
        fromPriority toPriority
        fromCycle { number name } toCycle { number name }
        fromProject { name } toProject { name }
        addedLabels { name } removedLabels { name }
        fromTitle toTitle archived trashed
      }
    }
  }
}
"#;

const FILE_UPLOAD: &str = r#"
mutation FileUpload($contentType: String!, $filename: String!, $size: Int!) {
  fileUpload(contentType: $contentType, filename: $filename, size: $size) {
    success
    uploadFile { uploadUrl assetUrl headers { key value } }
  }
}
"#;

const ATTACHMENT_CREATE: &str = r#"
mutation AttachmentCreate($input: AttachmentCreateInput!) {
  attachmentCreate(input: $input) {
    success
    attachment { id title subtitle url sourceType createdAt }
  }
}
"#;

#[derive(Debug, Deserialize)]
pub(crate) struct WireHistoryName {
    name: Option<String>,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    number: Option<i64>,
}

impl WireHistoryName {
    pub(super) fn display(self) -> String {
        self.display_name
            .filter(|name| !name.is_empty())
            .or(self.name.filter(|name| !name.is_empty()))
            .unwrap_or_else(|| {
                self.number
                    .map_or_else(String::new, |n| format!("Cycle {n}"))
            })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireHistoryEntry {
    id: String,
    created_at: String,
    actor: Option<WireHistoryName>,
    from_state: Option<WireHistoryName>,
    to_state: Option<WireHistoryName>,
    from_assignee: Option<WireHistoryName>,
    to_assignee: Option<WireHistoryName>,
    from_priority: Option<f64>,
    to_priority: Option<f64>,
    from_cycle: Option<WireHistoryName>,
    to_cycle: Option<WireHistoryName>,
    from_project: Option<WireHistoryName>,
    to_project: Option<WireHistoryName>,
    added_labels: Option<Vec<WireHistoryName>>,
    removed_labels: Option<Vec<WireHistoryName>>,
    from_title: Option<String>,
    to_title: Option<String>,
    archived: Option<bool>,
    trashed: Option<bool>,
}

impl From<WireHistoryEntry> for IssueHistoryEntry {
    fn from(row: WireHistoryEntry) -> Self {
        let mut changes = Vec::new();
        for (field, from, to) in [
            ("status", row.from_state, row.to_state),
            ("assignee", row.from_assignee, row.to_assignee),
            ("cycle", row.from_cycle, row.to_cycle),
            ("project", row.from_project, row.to_project),
        ] {
            let from = from.map(WireHistoryName::display);
            let to = to.map(WireHistoryName::display);
            describe_change(&mut changes, field, from.as_deref(), to.as_deref());
        }
        let priority = |p: f64| priority_label(p as i32);
        describe_change(
            &mut changes,
            "priority",
            row.from_priority.map(priority),
            row.to_priority.map(priority),
        );
        describe_change(
            &mut changes,
            "title",
            row.from_title.as_deref(),
            row.to_title.as_deref(),
        );
        for (verb, labels) in [("Added", row.added_labels), ("Removed", row.removed_labels)] {
            for label in labels.into_iter().flatten() {
                changes.push(format!("{verb} label {}", label.display()));
            }
        }
        if let Some(archived) = row.archived {
            changes.push(
                if archived {
                    "Archived issue"
                } else {
                    "Unarchived issue"
                }
                .into(),
            );
        }
        if let Some(trashed) = row.trashed {
            changes.push(
                if trashed {
                    "Moved issue to trash"
                } else {
                    "Restored issue"
                }
                .into(),
            );
        }
        Self {
            id: row.id,
            created_at: row.created_at,
            actor: row
                .actor
                .map_or_else(|| "Linear".into(), WireHistoryName::display),
            changes,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireTemplate {
    id: String,
    name: String,
    description: Option<String>,
    #[serde(deserialize_with = "decode_template_data")]
    template_data: Value,
    team: Option<super::types::WireNodeRef>,
    sort_order: f64,
}

fn decode_template_data<'de, D: Deserializer<'de>>(de: D) -> Result<Value, D::Error> {
    let value = Value::deserialize(de)?;
    match value {
        Value::String(json) => serde_json::from_str(&json).map_err(serde::de::Error::custom),
        value => Ok(value),
    }
}

impl From<WireTemplate> for IssueTemplate {
    fn from(wire: WireTemplate) -> Self {
        Self {
            id: wire.id,
            name: wire.name,
            description: wire.description,
            template_data: wire.template_data,
            team_id: wire.team.map(|team| team.id),
            sort_order: wire.sort_order,
        }
    }
}

#[derive(Deserialize)]
struct HistoryData {
    issue: Option<HistoryIssue>,
}

#[derive(Deserialize)]
struct HistoryIssue {
    history: NodeConnection<WireHistoryEntry>,
}

#[derive(Deserialize)]
struct TemplatesData {
    templates: Vec<WireTemplate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BranchData {
    issue_vcs_branch_search: Option<WireIssue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadFile {
    upload_url: String,
    asset_url: String,
    headers: Vec<UploadHeader>,
}

#[derive(Deserialize)]
struct UploadHeader {
    key: String,
    value: String,
}

#[derive(Deserialize)]
struct ResolvedComment {
    issue: super::types::WireNodeRef,
    #[serde(flatten)]
    comment: WireComment,
}

impl LinearClient {
    pub async fn issue_history(&self, id: &str, limit: u32) -> Result<Vec<IssueHistoryEntry>> {
        let data: HistoryData = self
            .execute_graphql(HISTORY, Some(json!({ "id": id, "limit": limit })))
            .await?;
        let issue = data
            .issue
            .ok_or_else(|| CodedError::not_found(format!("Issue not found: {id}")))?;
        Ok(issue.history.nodes.into_iter().map(Into::into).collect())
    }

    pub async fn list_templates(&self) -> Result<Vec<IssueTemplate>> {
        let data: TemplatesData = self.execute_graphql(TEMPLATES, None).await?;
        Ok(data.templates.into_iter().map(Into::into).collect())
    }

    pub async fn issue_for_branch(&self, branch: &str) -> Result<Option<LinearIssue>> {
        let query = format!(
            "query IssueVcsBranchSearch($branch: String!) {{ issueVcsBranchSearch(branchName: $branch) {{ {ISSUE_FIELDS} }} }}"
        );
        let data: BranchData = self
            .execute_graphql(&query, Some(json!({ "branch": branch })))
            .await?;
        Ok(data.issue_vcs_branch_search.map(Into::into))
    }

    pub async fn set_comment_resolved(&self, id: &str, resolved: bool) -> Result<LinearComment> {
        let field = if resolved {
            "commentResolve"
        } else {
            "commentUnresolve"
        };
        let query = format!(
            "mutation SetCommentResolved($id: String!) {{ {field}(id: $id) {{ success comment {{ issue {{ id }} {COMMENT_FIELDS} }} }} }}"
        );
        let result: ResolvedComment = self
            .mutate(&query, json!({ "id": id }), field, "comment")
            .await?;
        Ok(result.comment.into_model(&result.issue.id))
    }

    pub async fn upload_attachment(
        &self,
        issue_id: &str,
        filename: &str,
        bytes: Vec<u8>,
        title: &str,
    ) -> Result<IssueAttachment> {
        let content_type = content_type(filename);
        let size =
            i32::try_from(bytes.len()).context("File size exceeds the Linear API integer range")?;
        let upload: UploadFile = self
            .mutate(
                FILE_UPLOAD,
                json!({ "contentType": content_type, "filename": filename, "size": size }),
                "fileUpload",
                "uploadFile",
            )
            .await?;
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static(content_type),
        );
        for header in upload.headers {
            headers.insert(
                reqwest::header::HeaderName::try_from(header.key)?,
                header.value.parse()?,
            );
        }
        let put = self.http.put(upload.upload_url).headers(headers);
        put.body(bytes)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(reqwest::Error::without_url)
            .context("Linear file upload failed")?;
        let attachment: WireAttachment = self.mutate(
            ATTACHMENT_CREATE,
            json!({ "input": { "issueId": issue_id, "title": title, "url": upload.asset_url } }),
            "attachmentCreate", "attachment",
        ).await?;
        Ok(attachment.into_model(issue_id))
    }
}

fn content_type(filename: &str) -> &'static str {
    match Path::new(filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}
