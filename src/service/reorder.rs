use anyhow::Result;

use super::{LinearService, ServiceBackend, UpdateIssueRequest};
use crate::models::{issue_order::rank_near, LinearIssue};

impl LinearService {
    /// Updates the manual rank relative to an issue, using the sibling rank for a shared parent.
    pub async fn reorder_issue(
        &self,
        key: &str,
        anchor_key: &str,
        after: bool,
    ) -> Result<LinearIssue> {
        if let ServiceBackend::Live { client } = &self.backend {
            crate::sync::delta_sync_issues(client, &self.storage).await?;
        }
        let issue = self.get_issue(key).await?.issue;
        let anchor = self.get_issue(anchor_key).await?.issue;
        if issue.id == anchor.id {
            return Ok(issue);
        }

        let parent = anchor
            .parent_id
            .as_deref()
            .filter(|id| issue.parent_id.as_deref() == Some(*id));
        let anchor_rank = parent
            .and(anchor.sub_issue_sort_order)
            .unwrap_or(anchor.sort_order);
        let neighbor = self
            .storage
            .neighbor_issue_rank(&issue.id, parent, anchor_rank, after)?;
        let rank = rank_near(anchor_rank, neighbor, after);
        let patch = UpdateIssueRequest {
            sort_order: parent.is_none().then_some(rank),
            sub_issue_sort_order: parent.is_some().then_some(rank),
            ..Default::default()
        };
        self.update_issue(&issue.id, &patch).await
    }
}
