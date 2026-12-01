//! Applying one change to several issues at once.

use anyhow::Result;

use super::{
    resolve,
    writes::{apply_demo_patch, update_input, RelationSpecs, ResolvedRelations},
    ArchiveOutcome, LinearService, ServiceBackend, UpdateIssueRequest,
};
use crate::models::{CodedError, LinearIssue};

/// Linear accepts at most this many issues per `issueBatchUpdate`.
const BATCH_LIMIT: usize = 50;

impl LinearService {
    pub async fn batch_create_issues(
        &self,
        issues: &[serde_json::Value],
    ) -> Result<Vec<LinearIssue>> {
        let ServiceBackend::Live { client } = &self.backend else {
            return Err(
                CodedError::invalid_argument("Batch create requires a Linear workspace").into(),
            );
        };
        let created = client.batch_create_issues(issues).await?;
        self.storage.upsert_issues_batch(&created)?;
        Ok(created)
    }

    /// Applies the same change to every listed issue and returns them in the order given.
    ///
    /// State, cycle, and label names are resolved per team, so a batch may span teams; a name
    /// one of the teams lacks fails the batch before anything changes. Linear then applies
    /// each team's issues atomically, 50 at a time.
    pub async fn update_issues(
        &self,
        ids_or_keys: &[String],
        req: &UpdateIssueRequest,
    ) -> Result<Vec<LinearIssue>> {
        if req.is_empty() {
            return Err(CodedError::invalid_argument(
                "update requires at least one field to modify",
            )
            .into());
        }
        if req.title.is_some() || req.description.is_some() {
            return Err(CodedError::invalid_argument(
                "title and description cannot be set on several issues at once",
            )
            .into());
        }
        if let Some(p) = req.priority {
            resolve::validate_priority(p)?;
        }
        let due_date = resolve::parse_due_date(req.due_date.as_deref())?;
        self.ensure_metadata_ready().await?;

        let mut issues: Vec<LinearIssue> = Vec::with_capacity(ids_or_keys.len());
        for key in ids_or_keys {
            let issue = self.get_issue(key).await?.issue;
            if issues.iter().all(|i| i.id != issue.id) {
                issues.push(issue);
            }
        }
        if issues.is_empty() {
            return Err(CodedError::invalid_argument("at least one issue is required").into());
        }

        let mut teams: Vec<(ResolvedRelations, Vec<LinearIssue>)> = Vec::new();
        for issue in &issues {
            match teams
                .iter_mut()
                .find(|(_, group)| group[0].team_id == issue.team_id)
            {
                Some((_, group)) => group.push(issue.clone()),
                None => {
                    let rel = self
                        .resolve_relations(&issue.team_id, RelationSpecs::of_update(req))
                        .await?;
                    teams.push((rel, vec![issue.clone()]));
                }
            }
        }

        let mut updated = Vec::with_capacity(issues.len());
        for (rel, group) in teams {
            match &self.backend {
                ServiceBackend::Demo { .. } => {
                    let patched: Vec<LinearIssue> = group
                        .into_iter()
                        .map(|issue| apply_demo_patch(issue, req, rel.clone(), due_date.clone()))
                        .collect();
                    self.storage.upsert_issues_batch(&patched)?;
                    updated.extend(patched);
                }
                ServiceBackend::Live { client } => {
                    let input = update_input(req, rel, due_date.clone());
                    for chunk in group.chunks(BATCH_LIMIT) {
                        let ids: Vec<&str> = chunk.iter().map(|i| i.id.as_str()).collect();
                        let changed = client.batch_update_issues(&ids, &input).await?;
                        // Cached per call: what Linear already applied stays applied even if
                        // a later call fails.
                        self.storage.upsert_issues_batch(&changed)?;
                        updated.extend(changed);
                    }
                }
            }
        }
        updated.sort_by_key(|u| issues.iter().position(|i| i.id == u.id));
        Ok(updated)
    }

    /// Archives several issues. Linear has no batch archive, so they go one by one and the
    /// first failure stops the run.
    pub async fn archive_issues(&self, ids_or_keys: &[String]) -> Result<Vec<ArchiveOutcome>> {
        let mut outcomes = Vec::with_capacity(ids_or_keys.len());
        for key in ids_or_keys {
            outcomes.push(self.archive_issue(key).await?);
        }
        Ok(outcomes)
    }
}
