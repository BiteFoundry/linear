use anyhow::Result;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::json;

use super::{
    documents::{WireDocument, DOCUMENT_FIELDS},
    projects::PROJECT_FIELDS,
    queries::ISSUE_FIELDS,
    types::{NodeConnection, WireIssue, WireProject},
    LinearClient,
};
use crate::models::{LinearDocument, LinearIssue, LinearProject};

#[derive(Deserialize)]
pub(super) struct SearchData<T> {
    pub results: T,
}

impl LinearClient {
    pub async fn search_issues_remote(&self, term: &str, first: usize) -> Result<Vec<LinearIssue>> {
        let query = format!(
            "query SearchIssues($term: String!, $first: Int!) {{
              results: searchIssues(term: $term, first: $first, includeArchived: true, includeComments: true) {{
                nodes {{ {ISSUE_FIELDS} }}
              }}
            }}"
        );
        self.search_remote_nodes::<WireIssue, _>(&query, term, first)
            .await
    }

    pub async fn search_projects_remote(
        &self,
        term: &str,
        first: usize,
    ) -> Result<Vec<LinearProject>> {
        let query = format!(
            "query SearchProjects($term: String!, $first: Int!) {{
              results: searchProjects(term: $term, first: $first) {{ nodes {{ {PROJECT_FIELDS} }} }}
            }}"
        );
        self.search_remote_nodes::<WireProject, _>(&query, term, first)
            .await
    }

    pub async fn search_documents_remote(
        &self,
        term: &str,
        first: usize,
    ) -> Result<Vec<LinearDocument>> {
        let query = format!(
            "query SearchDocuments($term: String!, $first: Int!) {{
              results: searchDocuments(term: $term, first: $first) {{ nodes {{ {DOCUMENT_FIELDS} }} }}
            }}"
        );
        self.search_remote_nodes::<WireDocument, _>(&query, term, first)
            .await
    }

    async fn search_remote_nodes<W: DeserializeOwned + Into<T>, T>(
        &self,
        query: &str,
        term: &str,
        first: usize,
    ) -> Result<Vec<T>> {
        let data: SearchData<NodeConnection<W>> = self
            .execute_graphql(query, Some(json!({ "term": term, "first": first })))
            .await?;
        Ok(data.results.nodes.into_iter().map(Into::into).collect())
    }
}
