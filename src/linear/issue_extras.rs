//! Issue relations, attachments, reactions, and comment edits: wire types and client calls.

use anyhow::Result;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};

use super::{
    queries::ISSUE_FIELDS,
    types::{NodeConnection, WireComment, WireIssue, WireIssueUserRef},
    LinearClient,
};
use crate::models::{
    CodedError, IssueAttachment, IssueReaction, IssueRelation, IssueRelationKind, LinearComment,
    LinearIssue,
};

const MUTATION_RELATION_CREATE: &str = r#"
mutation LinkIssues($input: IssueRelationCreateInput!) {
  issueRelationCreate(input: $input) {
    success
    issueRelation { id }
  }
}
"#;

const MUTATION_RELATION_DELETE: &str = r#"
mutation UnlinkIssues($id: String!) {
  issueRelationDelete(id: $id) {
    success
  }
}
"#;

pub(super) const ATTACHMENT_FIELDS: &str = "id title subtitle url sourceType createdAt metadata";

const MUTATION_ATTACHMENT_LINK_URL: &str = r#"
mutation LinkAttachment($issueId: String!, $url: String!, $title: String) {
  attachmentLinkURL(issueId: $issueId, url: $url, title: $title) {
    success
    attachment { id title subtitle url sourceType createdAt metadata }
  }
}
"#;

const MUTATION_ATTACHMENT_DELETE: &str = r#"
mutation DeleteAttachment($id: String!) {
  attachmentDelete(id: $id) {
    success
  }
}
"#;

const MUTATION_REACTION_CREATE: &str = r#"
mutation AddReaction($input: ReactionCreateInput!) {
  reactionCreate(input: $input) {
    success
    reaction { id emoji user { id name displayName } }
  }
}
"#;

const MUTATION_REACTION_DELETE: &str = r#"
mutation RemoveReaction($id: String!) {
  reactionDelete(id: $id) {
    success
  }
}
"#;

const MUTATION_COMMENT_UPDATE: &str = r#"
mutation EditComment($id: String!, $input: CommentUpdateInput!) {
  commentUpdate(id: $id, input: $input) {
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

const MUTATION_COMMENT_DELETE: &str = r#"
mutation DeleteComment($id: String!) {
  commentDelete(id: $id) {
    success
  }
}
"#;

#[derive(Debug, Deserialize)]
pub(crate) struct WireRelationIssue {
    id: String,
    identifier: String,
    title: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireRelation {
    id: String,
    #[serde(rename = "type", default)]
    relation_type: String,
    #[serde(default)]
    issue: Option<WireRelationIssue>,
    #[serde(default)]
    related_issue: Option<WireRelationIssue>,
}

impl WireRelation {
    /// Reads the relation from the side of `issue_id`. `outgoing` relations come from the
    /// issue's `relations` (it is the source); the others from `inverseRelations`.
    pub(crate) fn into_model(self, issue_id: &str, outgoing: bool) -> Option<IssueRelation> {
        let kind = IssueRelationKind::from_wire(&self.relation_type, outgoing)?;
        let other = if outgoing {
            self.related_issue
        } else {
            self.issue
        }?;
        Some(IssueRelation {
            id: self.id,
            issue_id: issue_id.to_string(),
            kind,
            other_issue_id: other.id,
            other_identifier: other.identifier,
            other_title: other.title,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireAttachment {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    subtitle: Option<String>,
    url: String,
    #[serde(default)]
    source_type: Option<String>,
    metadata: Option<Value>,
    #[serde(default)]
    created_at: String,
}

#[derive(Deserialize)]
struct LinkedAttachment<T> {
    #[serde(flatten)]
    attachment: WireAttachment,
    issue: T,
}

impl WireAttachment {
    pub(crate) fn into_model(self, issue_id: &str) -> IssueAttachment {
        IssueAttachment {
            id: self.id,
            issue_id: issue_id.to_string(),
            title: self.title,
            subtitle: self.subtitle.filter(|s| !s.trim().is_empty()),
            url: self.url,
            source_type: self.source_type,
            metadata_json: self.metadata.map(|value| value.to_string()),
            created_at: self.created_at,
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireReaction {
    id: String,
    emoji: String,
    #[serde(default)]
    user: Option<WireIssueUserRef>,
}

impl WireReaction {
    pub(crate) fn into_model(self, issue_id: &str, comment_id: Option<&str>) -> IssueReaction {
        let (user_id, user_name) = match self.user {
            Some(u) => (Some(u.id), Some(u.display_name.unwrap_or(u.name))),
            None => (None, None),
        };
        IssueReaction {
            id: self.id,
            issue_id: issue_id.to_string(),
            comment_id: comment_id.map(str::to_string),
            emoji: self.emoji,
            user_id,
            user_name,
        }
    }
}

impl LinearClient {
    /// Creates a relation of Linear type `relation_type` (`blocks`, `duplicate`, `related`)
    /// from `issue_id` to `related_issue_id`; returns the new relation's id.
    pub async fn create_issue_relation(
        &self,
        issue_id: &str,
        related_issue_id: &str,
        relation_type: &str,
    ) -> Result<String> {
        let variables = json!({ "input": {
            "issueId": required(issue_id, "issue id")?,
            "relatedIssueId": required(related_issue_id, "related issue id")?,
            "type": relation_type,
        } });
        let node: WireNodeId = self
            .mutate(
                MUTATION_RELATION_CREATE,
                variables,
                "issueRelationCreate",
                "issueRelation",
            )
            .await?;
        Ok(node.id)
    }

    pub async fn delete_issue_relation(&self, id: &str) -> Result<()> {
        self.delete_node(MUTATION_RELATION_DELETE, "issueRelationDelete", id)
            .await
    }

    /// Attaches `url` to an issue. Linear derives a title from the URL when none is given.
    pub async fn link_attachment(
        &self,
        issue_id: &str,
        url: &str,
        title: Option<&str>,
    ) -> Result<IssueAttachment> {
        let issue_id = required(issue_id, "issue id")?;
        let variables =
            json!({ "issueId": issue_id, "url": required(url, "url")?, "title": title });
        let attachment: WireAttachment = self
            .mutate(
                MUTATION_ATTACHMENT_LINK_URL,
                variables,
                "attachmentLinkURL",
                "attachment",
            )
            .await?;
        Ok(attachment.into_model(issue_id))
    }

    pub async fn attachments_for_url(
        &self,
        url: &str,
        archived: bool,
    ) -> Result<Vec<(IssueAttachment, LinearIssue)>> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(rename = "attachmentsForURL")]
            matches: NodeConnection<LinkedAttachment<WireIssue>>,
        }
        let query = format!("query AttachmentsForURL($url: String!, $after: String, $includeArchived: Boolean!) {{
            attachmentsForURL(url: $url, first: 50, after: $after, includeArchived: $includeArchived) {{
                nodes {{ {ATTACHMENT_FIELDS} issue {{ {ISSUE_FIELDS} }} }}
                pageInfo {{ hasNextPage endCursor }}
            }}
        }}");
        let mut found = Vec::new();
        let mut after = None;
        loop {
            let data: Data = self
                .execute_graphql(
                    &query,
                    Some(json!({
                        "url": required(url, "url")?, "after": after, "includeArchived": archived
                    })),
                )
                .await?;
            let page = data.matches;
            found.extend(page.nodes.into_iter().map(|item| {
                let issue: LinearIssue = item.issue.into();
                (item.attachment.into_model(&issue.id), issue)
            }));
            after = page
                .page_info
                .filter(|page| page.has_next_page)
                .and_then(|page| page.end_cursor)
                .filter(|cursor| Some(cursor) != after.as_ref());
            if after.is_none() {
                return Ok(found);
            }
        }
    }

    pub async fn update_attachment_title(&self, id: &str, title: &str) -> Result<IssueAttachment> {
        let field = "attachmentUpdate";
        let query = format!("mutation($id: String!, $title: String!) {{
            {field}(id: $id, input: {{ title: $title }}) {{ success attachment {{ {ATTACHMENT_FIELDS} issue {{ id }} }} }}
        }}");
        let vars = json!({ "id": required(id, "id")?, "title": required(title, "title")? });
        let node: LinkedAttachment<WireNodeId> =
            self.mutate(&query, vars, field, "attachment").await?;
        Ok(node.attachment.into_model(&node.issue.id))
    }

    pub async fn delete_attachment(&self, id: &str) -> Result<()> {
        self.delete_node(MUTATION_ATTACHMENT_DELETE, "attachmentDelete", id)
            .await
    }

    /// Reacts with `emoji` to the comment when `comment_id` is given, otherwise to the issue.
    pub async fn create_reaction(
        &self,
        issue_id: &str,
        comment_id: Option<&str>,
        emoji: &str,
    ) -> Result<IssueReaction> {
        let issue_id = required(issue_id, "issue id")?;
        let emoji = required(emoji, "emoji")?;
        let input = match comment_id {
            Some(comment_id) => json!({ "commentId": comment_id, "emoji": emoji }),
            None => json!({ "issueId": issue_id, "emoji": emoji }),
        };
        let reaction: WireReaction = self
            .mutate(
                MUTATION_REACTION_CREATE,
                json!({ "input": input }),
                "reactionCreate",
                "reaction",
            )
            .await?;
        Ok(reaction.into_model(issue_id, comment_id))
    }

    pub async fn delete_reaction(&self, id: &str) -> Result<()> {
        self.delete_node(MUTATION_REACTION_DELETE, "reactionDelete", id)
            .await
    }

    /// Replaces the body of a comment that belongs to `issue_id`.
    pub async fn update_comment(
        &self,
        issue_id: &str,
        comment_id: &str,
        body: &str,
    ) -> Result<LinearComment> {
        let variables = json!({
            "id": required(comment_id, "comment id")?,
            "input": { "body": required(body, "comment body")? },
        });
        let comment: WireComment = self
            .mutate(
                MUTATION_COMMENT_UPDATE,
                variables,
                "commentUpdate",
                "comment",
            )
            .await?;
        Ok(comment.into_model(issue_id.trim()))
    }

    pub async fn delete_comment(&self, id: &str) -> Result<()> {
        self.delete_node(MUTATION_COMMENT_DELETE, "commentDelete", id)
            .await
    }

    /// Runs a mutation whose payload is `{ success, <entity> }` and returns the entity.
    pub(super) async fn mutate<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: Value,
        field: &str,
        entity: &str,
    ) -> Result<T> {
        let mut payload = self.mutation_payload(query, variables, field).await?;
        serde_json::from_value(payload[entity].take()).map_err(|err| {
            CodedError::api_error(format!("Linear {field} returned no {entity}: {err}"), None)
                .into()
        })
    }

    async fn delete_node(&self, query: &str, field: &str, id: &str) -> Result<()> {
        let variables = json!({ "id": required(id, "id")? });
        self.mutation_payload(query, variables, field).await?;
        Ok(())
    }

    pub(super) async fn mutation_payload(
        &self,
        query: &str,
        variables: Value,
        field: &str,
    ) -> Result<Value> {
        let mut data: Value = self.execute_graphql(query, Some(variables)).await?;
        let payload = data[field].take();
        if payload["success"].as_bool() != Some(true) {
            return Err(CodedError::api_error(
                format!("Linear {field} returned success=false"),
                None,
            )
            .into());
        }
        Ok(payload)
    }
}

#[derive(Debug, Deserialize)]
struct WireNodeId {
    id: String,
}

fn required<'a>(value: &'a str, what: &str) -> Result<&'a str> {
    let value = value.trim();
    if value.is_empty() {
        return Err(CodedError::invalid_argument(format!("{what} is required")).into());
    }
    Ok(value)
}
