use serde::{Deserialize, Serialize};

use crate::linear::PageInfo;

#[derive(Debug, Deserialize, Serialize)]
pub struct ReadPage<T> {
    pub nodes: Vec<T>,
    #[serde(rename(deserialize = "pageInfo"))]
    pub page_info: PageInfo,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct AgentSession {
    pub id: String,
    pub slug_id: String,
    pub status: String,
    pub summary: Option<String>,
    pub url: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub app_user: AgentUser,
    pub issue: Option<IssueReference>,
    pub external_links: Vec<AgentLink>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct AgentUser {
    pub id: String,
    pub display_name: String,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AgentLink {
    pub url: String,
    pub label: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct IssueReference {
    pub id: String,
    pub identifier: String,
    pub title: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AgentSessionDetail {
    #[serde(flatten)]
    pub session: AgentSession,
    pub activities: ReadPage<AgentActivity>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct AgentActivity {
    pub id: String,
    pub created_at: String,
    pub ephemeral: bool,
    pub signal: Option<String>,
    pub content: AgentActivityContent,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "__typename")]
pub enum AgentActivityContent {
    #[serde(rename = "AgentActivityResponseContent")]
    Response { body: String },
    #[serde(rename = "AgentActivityErrorContent")]
    Error {
        body: String,
        #[serde(rename(deserialize = "reasonCode"))]
        reason_code: Option<String>,
    },
    #[serde(rename = "AgentActivityActionContent")]
    Action {
        action: String,
        result: Option<String>,
    },
    #[serde(rename = "AgentActivityPromptContent")]
    Prompt { title: Option<String>, body: String },
    #[serde(rename = "AgentActivityElicitationContent")]
    Elicitation { body: String },
    #[serde(rename = "AgentActivityThoughtContent")]
    Thought { body: String },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ReleaseGroup {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct Release {
    pub id: String,
    pub slug_id: String,
    pub name: String,
    pub version: Option<String>,
    pub commit_sha: Option<String>,
    pub url: String,
    pub start_date: Option<String>,
    pub target_date: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub pipeline: ReleaseGroup,
    pub stage: ReleaseGroup,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ReleaseDetail {
    #[serde(flatten)]
    pub release: Release,
    pub issues: ReleaseIssues,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ReleaseIssues {
    pub nodes: Vec<IssueReference>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct ReleaseNote {
    pub id: String,
    pub slug_id: String,
    pub title: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_content: Option<ReleaseNoteContent>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ReleaseNoteContent {
    pub content: Option<String>,
}
