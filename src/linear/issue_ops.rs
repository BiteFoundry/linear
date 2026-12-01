use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Map};

use super::{
    queries::{ISSUE_FIELDS, SUBSCRIBER_FIELDS},
    types::{WireIssue, WireLabel},
    LinearClient,
};
use crate::models::{CodedError, LinearIssue, LinearLabel};

#[derive(Deserialize)]
struct Response<T> {
    payload: T,
}

#[derive(Deserialize)]
struct IssueSubscription {
    subscribers: super::types::NodeConnection<super::types::WireRefId>,
}

#[derive(Deserialize)]
struct IssuePayload {
    success: bool,
    issue: Option<WireIssue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LabelPayload {
    success: bool,
    issue_label: Option<WireLabel>,
}

impl LinearClient {
    pub(crate) async fn issue_has_subscriber(&self, id: &str, viewer: &str) -> Result<bool> {
        let response: Response<Option<IssueSubscription>> = self
            .execute_graphql(
                "query($id: String!, $viewer: ID!) {
                payload: issue(id: $id) {
                    subscribers(first: 1, filter: {id: {eq: $viewer}}) { nodes { id } }
                }
            }",
                Some(json!({ "id": id, "viewer": viewer })),
            )
            .await?;
        let issue = response
            .payload
            .ok_or_else(|| CodedError::not_found(format!("Issue not found: {id}")))?;
        Ok(!issue.subscribers.nodes.is_empty())
    }

    pub async fn set_issue_subscription(&self, id: &str, subscribe: bool) -> Result<LinearIssue> {
        let operation = if subscribe {
            "issueSubscribe"
        } else {
            "issueUnsubscribe"
        };
        let query = format!(
            "mutation($id: String!) {{
                payload: {operation}(id: $id) {{
                    success issue {{ {ISSUE_FIELDS} {SUBSCRIBER_FIELDS} }}
                }}
            }}"
        );
        let response: Response<IssuePayload> = self
            .execute_graphql(&query, Some(json!({ "id": id })))
            .await?;
        mutation_issue(response.payload, operation)
    }

    pub async fn set_issue_label(&self, id: &str, label: &str, add: bool) -> Result<LinearIssue> {
        let operation = if add {
            "issueAddLabel"
        } else {
            "issueRemoveLabel"
        };
        let query = format!(
            "mutation($id: String!, $labelId: String!) {{
                payload: {operation}(id: $id, labelId: $labelId) {{
                    success issue {{ {ISSUE_FIELDS} }}
                }}
            }}"
        );
        let response: Response<IssuePayload> = self
            .execute_graphql(&query, Some(json!({ "id": id, "labelId": label })))
            .await?;
        mutation_issue(response.payload, operation)
    }

    pub async fn delete_issue(&self, id: &str) -> Result<()> {
        let response: Response<super::types::IssueArchivePayload> = self
            .execute_graphql(
                "mutation($id: String!) { payload: issueDelete(id: $id) { success } }",
                Some(json!({ "id": id })),
            )
            .await?;
        require_success(response.payload.success, "issueDelete")
    }

    pub async fn remind_issue(&self, id: &str, at: &str) -> Result<()> {
        let response: Response<super::types::IssueArchivePayload> = self
            .execute_graphql(
                "mutation($id: String!, $reminderAt: DateTime!) {
                payload: issueReminder(id: $id, reminderAt: $reminderAt) { success }
            }",
                Some(json!({ "id": id, "reminderAt": at })),
            )
            .await?;
        require_success(response.payload.success, "issueReminder")
    }

    pub async fn create_label(
        &self,
        name: &str,
        team: Option<&str>,
        color: Option<&str>,
    ) -> Result<LinearLabel> {
        let mut input = Map::from_iter([("name".into(), json!(name))]);
        for (key, value) in [("teamId", team), ("color", color)] {
            if let Some(value) = value {
                input.insert(key.into(), json!(value));
            }
        }
        let response: Response<LabelPayload> = self
            .execute_graphql(
                "mutation($input: IssueLabelCreateInput!) {
                payload: issueLabelCreate(input: $input) {
                    success issueLabel { id name color team { id } }
                }
            }",
                Some(json!({ "input": input })),
            )
            .await?;
        require_success(response.payload.success, "issueLabelCreate")?;
        let label = response
            .payload
            .issue_label
            .ok_or_else(|| CodedError::api_error("issueLabelCreate returned no label", None))?;
        Ok(LinearLabel {
            id: label.id,
            name: label.name,
            color: label.color,
            team_id: label.team.map(|t| t.id),
        })
    }
}

fn mutation_issue(payload: IssuePayload, operation: &str) -> Result<LinearIssue> {
    require_success(payload.success, operation)?;
    payload
        .issue
        .map(Into::into)
        .ok_or_else(|| CodedError::api_error(format!("{operation} returned no issue"), None).into())
}

fn require_success(success: bool, operation: &str) -> Result<()> {
    anyhow::ensure!(
        success,
        CodedError::api_error(format!("{operation} failed"), None)
    );
    Ok(())
}
