use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{
    documents::{WireDocument, DOCUMENT_FIELDS},
    initiatives::{WireInitiative, INITIATIVE_FIELDS},
    projects::PROJECT_FIELDS,
    queries::ISSUE_FIELDS,
    search::SearchData,
    types::{NodeConnection, WireIssue, WireProject},
    LinearClient,
};
use crate::models::{LinearDocument, LinearInitiative, LinearIssue, LinearProject};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum SemanticSearchType {
    Issue,
    Project,
    Initiative,
    Document,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", content = "result", rename_all = "lowercase")]
pub enum SemanticSearchHit {
    Issue(Box<LinearIssue>),
    Project(LinearProject),
    Initiative(LinearInitiative),
    Document(LinearDocument),
}

impl From<LinearIssue> for SemanticSearchHit {
    fn from(issue: LinearIssue) -> Self {
        Self::Issue(Box::new(issue))
    }
}

impl SemanticSearchHit {
    pub fn display(&self) -> (&'static str, String) {
        match self {
            Self::Issue(issue) => {
                let archived = if issue.archived { " [archived]" } else { "" };
                (
                    "Issue",
                    format!("{}{archived}  {}", issue.identifier, issue.title),
                )
            }
            Self::Project(project) => ("Project", project.name.clone()),
            Self::Initiative(initiative) => ("Initiative", initiative.name.clone()),
            Self::Document(document) => ("Document", document.title.clone()),
        }
    }
}

#[derive(Deserialize)]
struct WireHit {
    issue: Option<WireIssue>,
    project: Option<WireProject>,
    initiative: Option<WireInitiative>,
    document: Option<WireDocument>,
}

impl WireHit {
    fn into_hit(self) -> Option<SemanticSearchHit> {
        use SemanticSearchHit::*;
        self.issue
            .map(|issue| LinearIssue::from(issue).into())
            .or_else(|| self.project.map(|project| Project(project.into())))
            .or_else(|| {
                self.initiative
                    .map(|initiative| Initiative(initiative.into()))
            })
            .or_else(|| self.document.map(|document| Document(document.into())))
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct IssueFilterSuggestion {
    pub filter: Option<Value>,
    #[serde(rename(deserialize = "logId"))]
    pub log_id: Option<String>,
}

impl LinearClient {
    pub async fn semantic_search(
        &self,
        query: &str,
        types: &[SemanticSearchType],
        limit: usize,
        include_archived: bool,
    ) -> Result<Vec<SemanticSearchHit>> {
        let document = format!(
            "query SemanticSearch($query: String!, $types: [SemanticSearchResultType!],
                                  $maxResults: Int, $includeArchived: Boolean) {{
              results: semanticSearch(query: $query, types: $types, maxResults: $maxResults,
                                      includeArchived: $includeArchived) {{
                results {{
                  issue {{ {ISSUE_FIELDS} }}
                  project {{ {PROJECT_FIELDS} }}
                  initiative {{ {INITIATIVE_FIELDS} }}
                  document {{ {DOCUMENT_FIELDS} }}
                }}
              }}
            }}"
        );
        let types = (!types.is_empty()).then_some(types);
        let data: SearchData<SearchData<Vec<WireHit>>> = self.execute_graphql(&document, Some(json!({
            "query": query, "types": types, "maxResults": limit, "includeArchived": include_archived,
        }))).await?;
        Ok(data
            .results
            .results
            .into_iter()
            .filter_map(WireHit::into_hit)
            .collect())
    }

    pub async fn suggest_issue_filter(
        &self,
        prompt: &str,
        team_id: Option<&str>,
        project_id: Option<&str>,
    ) -> Result<IssueFilterSuggestion> {
        #[derive(Deserialize)]
        struct Data {
            suggestion: IssueFilterSuggestion,
        }
        let data: Data = self.execute_graphql(
            "query IssueFilterSuggestion($prompt: String!, $teamId: String, $projectId: String) {
              suggestion: issueFilterSuggestion(prompt: $prompt, teamId: $teamId, projectId: $projectId) {
                filter logId
              }
            }",
            Some(json!({ "prompt": prompt, "teamId": team_id, "projectId": project_id })),
        ).await?;
        Ok(data.suggestion)
    }

    pub(crate) async fn search_issues_by_filter(
        &self,
        filter: Value,
        first: usize,
    ) -> Result<Vec<LinearIssue>> {
        let query = format!(
            "query SuggestedIssues($filter: IssueFilter!, $first: Int!) {{
              results: issues(filter: $filter, first: $first) {{ nodes {{ {ISSUE_FIELDS} }} }}
            }}"
        );
        let data: SearchData<NodeConnection<WireIssue>> = self
            .execute_graphql(&query, Some(json!({ "filter": filter, "first": first })))
            .await?;
        Ok(data.results.nodes.into_iter().map(Into::into).collect())
    }
}
