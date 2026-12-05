//! Case-insensitive resolution helpers mapping human-friendly keys/names (team key, state name,
//! cycle number/name, project name, user name/email, labels) to canonical Linear IDs.

use anyhow::Result;

use crate::{
    models::{
        CodedError, CustomView, LinearCycle, LinearDocument, LinearInitiative, LinearLabel,
        LinearProject, LinearTeam, LinearUser, WorkflowState, WorkflowStateType,
    },
    storage::Storage,
};

/// Resolves a team by UUID, key (`ENG`), or name (case-insensitive).
pub fn resolve_team(storage: &Storage, spec: &str) -> Result<LinearTeam> {
    let needle = spec.trim();
    if needle.is_empty() {
        return Err(CodedError::invalid_argument("team key or ID must not be empty").into());
    }
    let teams = storage.list_teams()?;
    if let Some(found) = teams.iter().find(|t| {
        t.id == needle || t.key.eq_ignore_ascii_case(needle) || t.name.eq_ignore_ascii_case(needle)
    }) {
        return Ok(found.clone());
    }
    Err(CodedError::not_found(format!("Team not found: {needle}")).into())
}

/// Resolves a workflow state by UUID, exact name, or state type (case-insensitive),
/// scoped to `team_id` when provided.
pub fn resolve_state(
    storage: &Storage,
    team_id: Option<&str>,
    spec: &str,
) -> Result<WorkflowState> {
    let needle = spec.trim();
    if needle.is_empty() {
        return Err(CodedError::invalid_argument("workflow state must not be empty").into());
    }
    let states = storage.list_workflow_states(team_id)?;
    if let Some(found) = states
        .iter()
        .find(|s| s.id == needle || s.name.eq_ignore_ascii_case(needle))
    {
        return Ok(found.clone());
    }
    let lower = needle.to_ascii_lowercase();
    let parsed_type = match lower.as_str() {
        "triage" => Some(WorkflowStateType::Triage),
        "backlog" => Some(WorkflowStateType::Backlog),
        "unstarted" | "todo" => Some(WorkflowStateType::Unstarted),
        "started" | "in_progress" | "in progress" => Some(WorkflowStateType::Started),
        "completed" | "done" => Some(WorkflowStateType::Completed),
        "canceled" | "cancelled" => Some(WorkflowStateType::Canceled),
        "duplicate" => Some(WorkflowStateType::Duplicate),
        _ => None,
    };
    if let Some(st) = parsed_type {
        if let Some(found) = states.iter().find(|s| s.state_type == st) {
            return Ok(found.clone());
        }
    }
    let names = states.iter().map(|s| s.name.as_str()).collect::<Vec<_>>();
    let mut message = format!("Workflow state not found: {needle}");
    if !names.is_empty() {
        message.push_str(&format!(" (valid: {})", names.join(", ")));
    }
    Err(CodedError::not_found(message).into())
}

/// Resolves a cycle by UUID, `"active"`/`"current"`, cycle number (`14` or `Cycle 14`), or name.
pub fn resolve_cycle(storage: &Storage, team_id: Option<&str>, spec: &str) -> Result<LinearCycle> {
    let needle = spec.trim();
    if needle.is_empty() {
        return Err(CodedError::invalid_argument("cycle identifier must not be empty").into());
    }
    let cycles = storage.list_cycles(team_id)?;
    if needle.eq_ignore_ascii_case("active") || needle.eq_ignore_ascii_case("current") {
        if let Some(found) = cycles.iter().find(|c| c.is_active) {
            return Ok(found.clone());
        }
        return Err(CodedError::not_found("No active cycle found").into());
    }
    if let Some(found) = cycles.iter().find(|c| c.id == needle) {
        return Ok(found.clone());
    }
    let num_str = needle
        .strip_prefix("cycle ")
        .or_else(|| needle.strip_prefix("Cycle "))
        .or_else(|| needle.strip_prefix('#'))
        .unwrap_or(needle)
        .trim();
    if let Ok(number) = num_str.parse::<i64>() {
        if let Some(found) = cycles.iter().find(|c| c.number == number) {
            return Ok(found.clone());
        }
    }
    let lower = needle.to_ascii_lowercase();
    if let Some(found) = cycles.iter().find(|c| {
        c.name.as_deref().is_some_and(|n| {
            n.eq_ignore_ascii_case(needle) || n.to_ascii_lowercase().contains(&lower)
        })
    }) {
        return Ok(found.clone());
    }
    Err(CodedError::not_found(format!("Cycle not found: {needle}")).into())
}

/// Resolves a project by UUID, exact name, or case-insensitive substring.
pub fn resolve_project(storage: &Storage, spec: &str) -> Result<LinearProject> {
    let needle = spec.trim();
    if needle.is_empty() {
        return Err(CodedError::invalid_argument("project name or ID must not be empty").into());
    }
    let projects = storage.list_projects()?;
    if let Some(found) = projects
        .iter()
        .find(|p| p.id == needle || p.name.eq_ignore_ascii_case(needle))
    {
        return Ok(found.clone());
    }
    let lower = needle.to_ascii_lowercase();
    let matches: Vec<&LinearProject> = projects
        .iter()
        .filter(|p| p.name.to_ascii_lowercase().contains(&lower))
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0].clone());
    }
    Err(CodedError::not_found(format!("Project not found: {needle}")).into())
}

/// Picks the entry matching `needle` by ID, then by exact name, then by a name fragment only
/// one entry contains (case-insensitive).
pub(super) fn pick_by_name<T: Clone>(
    items: &[T],
    needle: &str,
    id: impl Fn(&T) -> &str,
    name: impl Fn(&T) -> &str,
) -> Option<T> {
    if let Some(found) = items
        .iter()
        .find(|item| id(item) == needle || name(item).eq_ignore_ascii_case(needle))
    {
        return Some(found.clone());
    }
    if needle.is_empty() {
        return None;
    }
    let lower = needle.to_lowercase();
    let mut matches = items
        .iter()
        .filter(|item| name(item).to_lowercase().contains(&lower));
    match (matches.next(), matches.next()) {
        (Some(only), None) => Some(only.clone()),
        _ => None,
    }
}

/// Resolves a document by UUID, slug ID, exact title, or a title fragment only one document
/// contains. The result carries the document's content.
pub fn resolve_document(storage: &Storage, spec: &str) -> Result<LinearDocument> {
    let needle = spec.trim();
    if needle.is_empty() {
        return Err(CodedError::invalid_argument("document title or ID must not be empty").into());
    }
    if let Some(document) = storage.get_document(needle)? {
        return Ok(document);
    }
    let documents = storage.list_documents(None, None)?;
    let found = pick_by_name(&documents, needle, |d| &d.id, |d| &d.title)
        .map(|d| storage.get_document(&d.id))
        .transpose()?
        .flatten();
    found.ok_or_else(|| CodedError::not_found(format!("Document not found: {needle}")).into())
}

/// Resolves an initiative by UUID, exact name, or a name fragment only one initiative contains.
pub fn resolve_initiative(storage: &Storage, spec: &str) -> Result<LinearInitiative> {
    let needle = spec.trim();
    if needle.is_empty() {
        return Err(CodedError::invalid_argument("initiative name or ID must not be empty").into());
    }
    pick_by_name(&storage.list_initiatives()?, needle, |i| &i.id, |i| &i.name)
        .ok_or_else(|| CodedError::not_found(format!("Initiative not found: {needle}")).into())
}

/// Resolves a custom view by UUID, exact name, or a name fragment only one view contains.
pub fn resolve_custom_view(storage: &Storage, spec: &str) -> Result<CustomView> {
    let needle = spec.trim();
    if needle.is_empty() {
        return Err(CodedError::invalid_argument("view name or ID must not be empty").into());
    }
    pick_by_name(
        &storage.list_custom_views()?,
        needle,
        |v| &v.id,
        |v| &v.name,
    )
    .ok_or_else(|| CodedError::not_found(format!("Custom view not found: {needle}")).into())
}

/// Resolves a workspace user by UUID, email, display name, or name (case-insensitive).
pub fn resolve_user(storage: &Storage, spec: &str) -> Result<LinearUser> {
    let needle = spec.trim();
    if needle.is_empty() {
        return Err(CodedError::invalid_argument("assignee must not be empty").into());
    }
    let users = storage.list_users()?;
    if let Some(found) = users.iter().find(|u| {
        u.id == needle
            || u.display_name.eq_ignore_ascii_case(needle)
            || u.name.eq_ignore_ascii_case(needle)
            || u.email
                .as_deref()
                .is_some_and(|e| e.eq_ignore_ascii_case(needle))
    }) {
        return Ok(found.clone());
    }
    let lower = needle.to_ascii_lowercase();
    let partial: Vec<&LinearUser> = users
        .iter()
        .filter(|u| {
            u.display_name.to_ascii_lowercase().contains(&lower)
                || u.name.to_ascii_lowercase().contains(&lower)
        })
        .collect();
    if partial.len() == 1 {
        return Ok(partial[0].clone());
    }
    Err(CodedError::not_found(format!("User not found: {needle}")).into())
}

/// Resolves a list of label names or IDs to `(label_ids, label_names)`.
pub fn resolve_labels(
    storage: &Storage,
    team_id: Option<&str>,
    specs: &[String],
) -> Result<(Vec<String>, Vec<String>)> {
    let labels = storage.list_labels(team_id)?;
    let mut ids = Vec::with_capacity(specs.len());
    let mut names = Vec::with_capacity(specs.len());
    for raw in specs {
        let needle = raw.trim();
        if needle.is_empty() {
            continue;
        }
        let found: &LinearLabel = labels
            .iter()
            .find(|l| l.id == needle || l.name.eq_ignore_ascii_case(needle))
            .ok_or_else(|| CodedError::not_found(format!("Label not found: {needle}")))?;
        ids.push(found.id.clone());
        names.push(found.name.clone());
    }
    Ok((ids, names))
}

/// Validates Linear's `0..=4` issue priority range.
pub fn validate_priority(priority: i32) -> Result<i32> {
    if (0..=4).contains(&priority) {
        Ok(priority)
    } else {
        Err(CodedError::invalid_argument(format!(
            "priority must be between 0 (No priority) and 4 (Low), got {priority}"
        ))
        .into())
    }
}

/// Validates a due date given as `YYYY-MM-DD`. `none` (or an empty string) asks to clear the
/// date and comes back as an empty string; `None` means the caller did not mention it.
pub fn parse_due_date(spec: Option<&str>) -> Result<Option<String>> {
    parse_date("due date", spec)
}

/// [`parse_due_date`] for any date field; `what` names the field in the error.
pub fn parse_date(what: &str, spec: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = spec.map(str::trim) else {
        return Ok(None);
    };
    if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
        return Ok(Some(String::new()));
    }
    match chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        Ok(date) => Ok(Some(date.format("%Y-%m-%d").to_string())),
        Err(_) => Err(CodedError::invalid_argument(format!(
            "{what} must be YYYY-MM-DD or `none`, got `{raw}`"
        ))
        .into()),
    }
}
