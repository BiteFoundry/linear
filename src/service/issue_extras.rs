//! Issue relations, attachments, reactions, and comment threads on [`LinearService`].

use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Result;
use chrono::Utc;

use super::{LinearService, ServiceBackend};
use crate::{
    demo,
    models::{
        CodedError, IssueAttachment, IssueDetail, IssueReaction, IssueRelation, IssueRelationKind,
        LinearComment, LinearIssue,
    },
};

impl LinearService {
    /// Re-reads an issue from Linear, including its comments, relations, attachments, and
    /// reactions, and caches the result. Offline demo data is returned as is.
    pub async fn refresh_issue(&self, id_or_key: &str) -> Result<IssueDetail> {
        let ServiceBackend::Live { client } = &self.backend else {
            return self.get_issue(id_or_key).await;
        };
        let detail = client.get_issue_detail(id_or_key).await?;
        self.storage.store_issue_detail(&detail)?;
        Ok(self
            .storage
            .get_issue_detail(&detail.issue.id)?
            .unwrap_or(detail))
    }

    /// Links `id_or_key` to `other`; `kind` reads from the first issue's side
    /// (`BlockedBy` means `other` blocks it).
    pub async fn link_issues(
        &self,
        id_or_key: &str,
        kind: IssueRelationKind,
        other: &str,
    ) -> Result<IssueRelation> {
        let issue = self.get_issue(id_or_key).await?.issue;
        let other = self.get_issue(other).await?.issue;
        if issue.id == other.id {
            return Err(CodedError::invalid_argument("an issue cannot be linked to itself").into());
        }
        let (relation_type, issue_is_source) = kind.wire();
        let (source, target) = if issue_is_source {
            (&issue, &other)
        } else {
            (&other, &issue)
        };
        let id = match &self.backend {
            ServiceBackend::Demo { seq, .. } => demo_id("rel", seq),
            ServiceBackend::Live { client } => {
                client
                    .create_issue_relation(&source.id, &target.id, relation_type)
                    .await?
            }
        };
        let relation = relation_between(&id, &issue, kind, &other);
        self.storage.insert_issue_relation(&relation)?;
        self.storage.insert_issue_relation(&relation_between(
            &id,
            &other,
            kind.inverse(),
            &issue,
        ))?;
        if relation_type == "duplicate" && matches!(self.backend, ServiceBackend::Live { .. }) {
            // Linear moves the duplicate into its team's Duplicate state. Re-read it now
            // rather than showing the old state until the next sync; the link already holds.
            let _ = self.refresh_issue(&source.id).await;
        }
        Ok(relation)
    }

    /// Removes a relation by its id (see [`IssueDetail::relations`]).
    pub async fn unlink_issues(&self, relation_id: &str) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_issue_relation(relation_id).await?;
        }
        let removed = self.storage.delete_issue_relation(relation_id)?;
        self.demo_requires(removed, "Relation", relation_id)
    }

    /// Attaches a web link to an issue. Without a title, Linear derives one from the URL.
    pub async fn attach_link(
        &self,
        id_or_key: &str,
        url: &str,
        title: Option<&str>,
    ) -> Result<IssueAttachment> {
        let url = url.trim();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(CodedError::invalid_argument(
                "attachment URL must start with http:// or https://",
            )
            .into());
        }
        let title = title.map(str::trim).filter(|t| !t.is_empty());
        let issue = self.get_issue(id_or_key).await?.issue;
        let attachment = match &self.backend {
            ServiceBackend::Demo { seq, .. } => IssueAttachment {
                metadata_json: None,
                id: demo_id("att", seq),
                issue_id: issue.id,
                title: title.unwrap_or(url).to_string(),
                subtitle: None,
                url: url.to_string(),
                source_type: None,
                created_at: Utc::now().to_rfc3339(),
            },
            ServiceBackend::Live { client } => {
                client.link_attachment(&issue.id, url, title).await?
            }
        };
        self.storage.insert_issue_attachment(&attachment)?;
        Ok(attachment)
    }

    pub async fn find_issues_by_url(
        &self,
        url: &str,
        archived: bool,
    ) -> Result<Vec<(IssueAttachment, LinearIssue)>> {
        let url = url.trim();
        if let ServiceBackend::Live { client } = &self.backend {
            return client.attachments_for_url(url, archived).await;
        }
        let mut matches = Vec::new();
        for attachment in self.storage.find_attachments("url", url)? {
            let issue = self.storage.get_issue(&attachment.issue_id)?;
            if let Some(issue) = issue.filter(|issue| archived || !issue.archived) {
                matches.push((attachment, issue));
            }
        }
        Ok(matches)
    }
    pub async fn update_attachment_title(
        &self,
        attachment_id: &str,
        title: &str,
    ) -> Result<IssueAttachment> {
        let attachment_id = attachment_id.trim();
        let title = title.trim();
        if title.is_empty() {
            return Err(CodedError::invalid_argument("attachment title is required").into());
        }
        let attachment = match &self.backend {
            ServiceBackend::Live { client } => {
                client.update_attachment_title(attachment_id, title).await?
            }
            ServiceBackend::Demo { .. } => {
                let mut rows = self.storage.find_attachments("id", attachment_id)?;
                let missing =
                    || CodedError::not_found(format!("Attachment not found: {attachment_id}"));
                let mut attachment = rows.pop().ok_or_else(missing)?;
                attachment.title = title.into();
                attachment
            }
        };
        self.storage.insert_issue_attachment(&attachment)?;
        Ok(attachment)
    }

    pub async fn remove_attachment(&self, attachment_id: &str) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_attachment(attachment_id).await?;
        }
        let removed = self.storage.delete_issue_attachment(attachment_id)?;
        self.demo_requires(removed, "Attachment", attachment_id)
    }

    /// Adds an emoji reaction to an issue.
    pub async fn react_to_issue(&self, id_or_key: &str, emoji: &str) -> Result<IssueReaction> {
        let issue = self.get_issue(id_or_key).await?.issue;
        self.add_reaction(&issue.id, None, emoji).await
    }

    /// Adds an emoji reaction to a comment of an issue that was opened before.
    pub async fn react_to_comment(&self, comment_id: &str, emoji: &str) -> Result<IssueReaction> {
        let comment = self.cached_comment(comment_id)?;
        self.add_reaction(&comment.issue_id, Some(&comment.id), emoji)
            .await
    }

    pub async fn remove_reaction(&self, reaction_id: &str) -> Result<()> {
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_reaction(reaction_id).await?;
        }
        let removed = self.storage.delete_issue_reaction(reaction_id)?;
        self.demo_requires(removed, "Reaction", reaction_id)
    }

    /// Replies inside a comment's thread. Linear threads are one level deep, so a reply to a
    /// reply lands in the same thread.
    pub async fn reply_to_comment(&self, comment_id: &str, body: &str) -> Result<LinearComment> {
        let body = required_body(body)?;
        let target = self.cached_comment(comment_id)?;
        let thread_id = target.parent_id.unwrap_or(target.id);
        let reply = match &self.backend {
            ServiceBackend::Demo { seq, .. } => {
                demo_comment(seq, &target.issue_id, Some(thread_id), body)
            }
            ServiceBackend::Live { client } => {
                client
                    .create_comment(&target.issue_id, Some(&thread_id), body)
                    .await?
            }
        };
        let comments = std::slice::from_ref(&reply);
        self.after_write(self.storage.upsert_comments(&reply.issue_id, comments))?;
        Ok(reply)
    }

    pub async fn edit_comment(&self, comment_id: &str, body: &str) -> Result<LinearComment> {
        let body = required_body(body)?;
        let existing = self.cached_comment(comment_id)?;
        let edited = match &self.backend {
            ServiceBackend::Demo { .. } => {
                let now = Utc::now().to_rfc3339();
                LinearComment {
                    body: body.to_string(),
                    updated_at: now.clone(),
                    edited_at: Some(now),
                    ..existing
                }
            }
            ServiceBackend::Live { client } => {
                client
                    .update_comment(&existing.issue_id, &existing.id, body)
                    .await?
            }
        };
        let comments = std::slice::from_ref(&edited);
        self.after_write(self.storage.upsert_comments(&edited.issue_id, comments))?;
        Ok(edited)
    }

    /// Deletes a comment; its replies go with it.
    pub async fn delete_comment(&self, comment_id: &str) -> Result<()> {
        let existing = self.cached_comment(comment_id)?;
        if let ServiceBackend::Live { client } = &self.backend {
            client.delete_comment(&existing.id).await?;
        }
        self.storage.delete_comment(&existing.id)?;
        Ok(())
    }

    async fn add_reaction(
        &self,
        issue_id: &str,
        comment_id: Option<&str>,
        emoji: &str,
    ) -> Result<IssueReaction> {
        let emoji = emoji.trim();
        if emoji.is_empty() {
            return Err(CodedError::invalid_argument("emoji must not be empty").into());
        }
        let reaction = match &self.backend {
            ServiceBackend::Demo { seq, .. } => {
                let viewer = demo::demo_viewer_context().viewer;
                IssueReaction {
                    id: demo_id("rxn", seq),
                    issue_id: issue_id.to_string(),
                    comment_id: comment_id.map(str::to_string),
                    emoji: emoji.to_string(),
                    user_id: Some(viewer.id),
                    user_name: Some(viewer.display_name),
                }
            }
            ServiceBackend::Live { client } => {
                client.create_reaction(issue_id, comment_id, emoji).await?
            }
        };
        self.storage.insert_issue_reaction(&reaction)?;
        Ok(reaction)
    }

    /// Comments are addressed by id, which is only known for issues that were opened.
    fn cached_comment(&self, comment_id: &str) -> Result<LinearComment> {
        self.storage.get_comment(comment_id)?.ok_or_else(|| {
            CodedError::not_found(format!("Comment not found: {}", comment_id.trim())).into()
        })
    }

    /// Live deletions succeed once Linear accepted them, cached or not; the demo workspace
    /// has nothing but its cache, so a miss there is a wrong id.
    fn demo_requires(&self, removed: bool, what: &str, id: &str) -> Result<()> {
        if removed || matches!(self.backend, ServiceBackend::Live { .. }) {
            return Ok(());
        }
        Err(CodedError::not_found(format!("{what} not found: {}", id.trim())).into())
    }
}

/// Builds a comment authored by the demo viewer.
pub(super) fn demo_comment(
    seq: &AtomicU64,
    issue_id: &str,
    parent_id: Option<String>,
    body: &str,
) -> LinearComment {
    let viewer = demo::demo_viewer_context().viewer;
    let now = Utc::now().to_rfc3339();
    LinearComment {
        id: demo_id("cmt", seq),
        issue_id: issue_id.to_string(),
        body: body.to_string(),
        user_id: Some(viewer.id),
        user_name: Some(viewer.display_name),
        created_at: now.clone(),
        updated_at: now,
        parent_id,
        edited_at: None,
        resolved_at: None,
        resolving_user_name: None,
    }
}

pub(super) fn demo_id(prefix: &str, seq: &AtomicU64) -> String {
    format!("{prefix}-demo-{}", seq.fetch_add(1, Ordering::Relaxed))
}

fn relation_between(
    id: &str,
    issue: &LinearIssue,
    kind: IssueRelationKind,
    other: &LinearIssue,
) -> IssueRelation {
    IssueRelation {
        id: id.to_string(),
        issue_id: issue.id.clone(),
        kind,
        other_issue_id: other.id.clone(),
        other_identifier: other.identifier.clone(),
        other_title: other.title.clone(),
    }
}

fn required_body(body: &str) -> Result<&str> {
    let body = body.trim();
    if body.is_empty() {
        return Err(CodedError::invalid_argument("comment body must not be empty").into());
    }
    Ok(body)
}
