//! Linear GraphQL mutations and input variable builders.

use serde_json::{json, Map, Value};

use anyhow::Result;
use serde::Deserialize;

use super::{queries::ISSUE_FIELDS, types::IssueBatchPayload, LinearClient};
use crate::models::{CodedError, CreateIssueInput, LinearIssue, UpdateIssueInput};

impl LinearClient {
    /// Creates all issues in a single server transaction.
    pub async fn batch_create_issues(&self, issues: &[Value]) -> Result<Vec<LinearIssue>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            issue_batch_create: IssueBatchPayload,
        }
        let query = format!(
            "mutation IssueBatchCreate($issues: [IssueCreateInput!]!) {{
              issueBatchCreate(input: {{ issues: $issues }}) {{
                success issues {{ {ISSUE_FIELDS} }}
              }}
            }}"
        );
        let data: Data = self
            .execute_graphql(&query, Some(json!({ "issues": issues })))
            .await?;
        if !data.issue_batch_create.success {
            return Err(CodedError::api_error(
                "Linear issueBatchCreate returned success=false",
                None,
            )
            .into());
        }
        Ok(data
            .issue_batch_create
            .issues
            .into_iter()
            .map(Into::into)
            .collect())
    }
}

/// Builds the `issueCreate` GraphQL mutation string.
pub fn build_create_issue_mutation() -> String {
    format!(
        r#"
mutation CreateIssue($input: IssueCreateInput!) {{
  issueCreate(input: $input) {{
    success
    issue {{
      {ISSUE_FIELDS}
    }}
  }}
}}
"#
    )
}

/// Builds the `issueUpdate` GraphQL mutation string.
pub fn build_update_issue_mutation() -> String {
    format!(
        r#"
mutation UpdateIssue($id: String!, $input: IssueUpdateInput!) {{
  issueUpdate(id: $id, input: $input) {{
    success
    issue {{
      {ISSUE_FIELDS}
    }}
  }}
}}
"#
    )
}

/// Builds the `issueBatchUpdate` GraphQL mutation string.
pub fn build_batch_update_issues_mutation() -> String {
    format!(
        r#"
mutation IssueBatchUpdate($ids: [UUID!]!, $input: IssueUpdateInput!) {{
  issueBatchUpdate(ids: $ids, input: $input) {{
    success
    issues {{
      {ISSUE_FIELDS}
    }}
  }}
}}
"#
    )
}

/// GraphQL mutation for adding a comment to an issue.
pub const MUTATION_COMMENT_CREATE: &str = r#"
mutation AddComment($input: CommentCreateInput!) {
  commentCreate(input: $input) {
    success
    comment {
      id
      body
      createdAt
      updatedAt
      editedAt
      resolvedAt
      resolvingUser { name displayName }
      parent { id }
      user { id name displayName }
    }
  }
}
"#;

/// GraphQL mutation for archiving an issue.
pub const MUTATION_ISSUE_ARCHIVE: &str = r#"
mutation ArchiveIssue($id: String!) {
  issueArchive(id: $id) {
    success
  }
}
"#;

/// GraphQL mutation for restoring an archived issue.
pub fn build_unarchive_issue_mutation() -> String {
    format!(
        "mutation UnarchiveIssue($id: String!) {{
            issueUnarchive(id: $id) {{ success entity {{ {ISSUE_FIELDS} }} }}
        }}"
    )
}

/// Validates and serializes [`CreateIssueInput`] into GraphQL `variables`.
pub fn create_issue_variables(input: &CreateIssueInput) -> anyhow::Result<Value> {
    if input.team_id.trim().is_empty() {
        return Err(CodedError::invalid_argument("team_id is required to create an issue").into());
    }
    if input.title.trim().is_empty() {
        return Err(CodedError::invalid_argument("title is required to create an issue").into());
    }
    if let Some(p) = input.priority {
        if !(0..=4).contains(&p) {
            return Err(
                CodedError::invalid_argument(format!("priority must be 0..=4, got {p}")).into(),
            );
        }
    }

    let mut obj = Map::new();
    obj.insert("teamId".to_string(), json!(input.team_id.trim()));
    obj.insert("title".to_string(), json!(input.title.trim()));
    insert_opt(&mut obj, "templateId", &input.template_id);
    insert_opt(&mut obj, "description", &input.description);
    insert_opt(&mut obj, "priority", &input.priority);
    insert_opt(&mut obj, "estimate", &input.estimate);
    insert_opt(&mut obj, "stateId", &input.state_id);
    insert_opt(&mut obj, "assigneeId", &input.assignee_id);
    insert_opt(&mut obj, "cycleId", &input.cycle_id);
    insert_opt(&mut obj, "projectId", &input.project_id);
    insert_opt(&mut obj, "parentId", &input.parent_id);
    insert_opt(&mut obj, "labelIds", &input.label_ids);
    insert_opt(&mut obj, "dueDate", &input.due_date);

    Ok(json!({ "input": Value::Object(obj) }))
}

/// Validates and serializes [`UpdateIssueInput`] into GraphQL `variables`.
pub fn update_issue_variables(id: &str, input: &UpdateIssueInput) -> anyhow::Result<Value> {
    if id.trim().is_empty() {
        return Err(CodedError::invalid_argument("issue id is required").into());
    }
    Ok(json!({ "id": id.trim(), "input": update_issue_input(input)? }))
}

/// Serializes one [`UpdateIssueInput`] for `issueBatchUpdate` over `ids` (issue UUIDs).
pub fn batch_update_issue_variables(
    ids: &[&str],
    input: &UpdateIssueInput,
) -> anyhow::Result<Value> {
    if ids.is_empty() {
        return Err(CodedError::invalid_argument("at least one issue id is required").into());
    }
    Ok(json!({ "ids": ids, "input": update_issue_input(input)? }))
}

fn update_issue_input(input: &UpdateIssueInput) -> anyhow::Result<Value> {
    if let Some(p) = input.priority {
        if !(0..=4).contains(&p) {
            return Err(
                CodedError::invalid_argument(format!("priority must be 0..=4, got {p}")).into(),
            );
        }
    }

    let mut obj = Map::new();
    insert_opt(&mut obj, "title", &input.title);
    insert_opt(&mut obj, "description", &input.description);
    insert_opt(&mut obj, "priority", &input.priority);
    insert_opt(&mut obj, "estimate", &input.estimate);
    insert_opt(&mut obj, "sortOrder", &input.sort_order);
    insert_opt(&mut obj, "subIssueSortOrder", &input.sub_issue_sort_order);
    insert_opt(&mut obj, "stateId", &input.state_id);
    insert_opt(&mut obj, "assigneeId", &input.assignee_id);
    insert_opt(&mut obj, "cycleId", &input.cycle_id);
    insert_opt(&mut obj, "projectId", &input.project_id);
    insert_opt(&mut obj, "parentId", &input.parent_id);
    insert_opt(&mut obj, "labelIds", &input.label_ids);
    insert_opt(&mut obj, "teamId", &input.team_id);
    for (key, input) in [
        ("dueDate", &input.due_date),
        ("projectMilestoneId", &input.project_milestone_id),
        ("snoozedUntilAt", &input.snoozed_until_at),
    ] {
        if let Some(value) = input {
            obj.insert(
                key.to_string(),
                if value.is_empty() {
                    Value::Null
                } else {
                    json!(value)
                },
            );
        }
    }
    if input.clear_estimate {
        obj.insert("estimate".to_string(), Value::Null);
    }

    if obj.is_empty() {
        return Err(CodedError::invalid_argument(
            "update_issue requires at least one field to change",
        )
        .into());
    }
    Ok(Value::Object(obj))
}

fn insert_opt<T: serde::Serialize>(map: &mut Map<String, Value>, key: &str, value: &Option<T>) {
    if let Some(v) = value {
        if let Ok(serialized) = serde_json::to_value(v) {
            map.insert(key.to_string(), serialized);
        }
    }
}
