//! Creating and updating issues in batches.

use std::sync::atomic::Ordering;

use anyhow::Result;
use serde_json::Value;

use super::{
    resolve,
    writes::{apply_demo_patch, update_input, RelationSpecs, ResolvedRelations},
    ArchiveOutcome, CreateIssueRequest, LinearService, ServiceBackend, UpdateIssueRequest,
};
use crate::models::{CodedError, LinearIssue};

/// Linear accepts at most this many issues per batch mutation.
pub(crate) const BATCH_LIMIT: usize = 50;

impl LinearService {
    pub async fn batch_create_issues(&self, issues: &[Value]) -> Result<Vec<LinearIssue>> {
        if !(1..=BATCH_LIMIT).contains(&issues.len()) {
            return Err(CodedError::invalid_argument(format!(
                "Provide between 1 and {BATCH_LIMIT} issues"
            ))
            .into());
        }
        if let Some(index) = issues.iter().position(|issue| {
            issue
                .get("teamId")
                .and_then(Value::as_str)
                .is_none_or(|id| id.trim().is_empty())
        }) {
            return Err(CodedError::invalid_argument(format!(
                "issues[{index}] must be an object with a non-empty teamId"
            ))
            .into());
        }
        let created = match &self.backend {
            ServiceBackend::Live { client } => {
                let created = client.batch_create_issues(issues).await?;
                self.storage.upsert_issues_batch(&created)?;
                created
            }
            ServiceBackend::Demo { seq, .. } => {
                let mut created: Vec<LinearIssue> = Vec::with_capacity(issues.len());
                for input in issues {
                    let id = match input.get("id") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(id))
                            if !id.trim().is_empty() && !id.starts_with("iss-demo-") =>
                        {
                            Some(id)
                        }
                        _ => {
                            return Err(CodedError::invalid_argument(
                                "Provide an issue UUID for 'id'",
                            )
                            .into())
                        }
                    };
                    let mut req = self.demo_batch_issue_request(input.clone()).await?;
                    let parent = req
                        .parent
                        .as_deref()
                        .and_then(|id| created.iter().find(|issue| issue.id == id));
                    if parent.is_some() {
                        req.parent = None;
                    }
                    let (team, rel, due_date) = self.resolve_create_issue(&req).await?;
                    let num = seq.fetch_add(1, Ordering::Relaxed);
                    let mut issue = self.build_demo_issue(num, &team, &req, rel)?;
                    if let Some(id) = id {
                        issue.id.clone_from(id);
                    }
                    if let Some(parent) = parent {
                        issue.parent_id = Some(parent.id.clone());
                        issue.parent_identifier = Some(parent.identifier.clone());
                    }
                    issue.due_date = due_date;
                    created.push(issue);
                }
                self.storage.insert_issues_batch(&created)?;
                created
            }
        };
        Ok(created)
    }

    async fn demo_batch_issue_request(&self, mut input: Value) -> Result<CreateIssueRequest> {
        if input["title"].is_null() {
            input["title"] = Value::String(String::new());
        }
        let mut request: CreateIssueRequest = serde_json::from_value(input)
            .map_err(|err| CodedError::invalid_argument(format!("Invalid issue input: {err}")))?;
        if let Some(id) = request.template_id.as_deref() {
            let defaults = self
                .list_templates(Some(&request.team))
                .await?
                .into_iter()
                .find(|template| template.id == id)
                .ok_or_else(|| CodedError::not_found(format!("Template not found: {id}")))?
                .defaults();
            if request.title.is_empty() {
                request.title = defaults.title.unwrap_or_default();
            }
            request.description = request.description.or(defaults.description);
            request.priority = request.priority.or(defaults.priority);
            for id in defaults.label_ids.into_iter().flatten() {
                let labels = request.labels.get_or_insert_default();
                if !labels.contains(&id) {
                    labels.push(id);
                }
            }
        }
        Ok(request)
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
