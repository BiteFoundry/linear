use std::path::Path;

use anyhow::{Context, Result};
use tokio::process::Command;

use super::{LinearService, ServiceBackend};
use crate::models::{CodedError, LinearIssue};

pub async fn detect_current_git_branch(cwd: Option<&Path>) -> Result<String> {
    let mut git = Command::new("git");
    if let Some(cwd) = cwd {
        git.current_dir(cwd);
    }
    let output = git
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .await
        .context("Could not run git to find the current branch")?;
    if !output.status.success() {
        return Err(CodedError::invalid_argument(format!(
            "Could not detect the current Git branch: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
        .into());
    }
    let branch = String::from_utf8(output.stdout)?;
    let branch = branch.trim_end_matches(['\r', '\n']);
    if branch == "HEAD" {
        return Err(
            CodedError::invalid_argument("Git HEAD is detached; pass --branch <name>").into(),
        );
    }
    Ok(branch.to_owned())
}

impl LinearService {
    pub async fn current_branch_issue(&self, branch_override: Option<&str>) -> Result<LinearIssue> {
        let detected;
        let branch = match branch_override {
            Some(branch) => branch,
            None => {
                detected = detect_current_git_branch(None).await?;
                &detected
            }
        };
        let issue = match &self.backend {
            ServiceBackend::Demo { .. } => self.storage.issue_for_branch(branch)?,
            ServiceBackend::Live { client } => client.issue_for_branch(branch).await?,
        };
        let issue = issue.ok_or_else(|| {
            CodedError::not_found(format!("No issue found for Git branch {branch}"))
        })?;
        self.storage
            .upsert_issues_batch(std::slice::from_ref(&issue))?;
        Ok(issue)
    }
}
