use anyhow::Result;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Map, Value};

use super::LinearClient;
use crate::models::{
    v04::{ReadPage, Release, ReleaseDetail, ReleaseGroup, ReleaseNote},
    CodedError,
};

const RELEASE_FIELDS: &str = "id slugId name version commitSha url startDate targetDate startedAt
    completedAt pipeline { id name type } stage { id name type }";
const NOTE_FIELDS: &str = "id slugId title createdAt updatedAt";

#[derive(Deserialize)]
pub(super) struct ReadData<T> {
    pub result: T,
}

impl LinearClient {
    pub async fn list_release_pipelines_page(
        &self,
        first: usize,
        after: Option<&str>,
        include_archived: bool,
    ) -> Result<ReadPage<ReleaseGroup>> {
        let vars = page_variables(first, after, include_archived);
        self.read_v04_page("releasePipelines", "id name type", vars, None)
            .await
    }

    pub async fn list_releases_page(
        &self,
        pipeline: Option<&str>,
        first: usize,
        after: Option<&str>,
        include_archived: bool,
    ) -> Result<ReadPage<Release>> {
        let mut vars = page_variables(first, after, include_archived);
        vars["filter"] = json!(pipeline.map(|id| json!({ "pipeline": { "id": { "eq": id } } })));
        self.read_v04_page("releases", RELEASE_FIELDS, vars, Some("ReleaseFilter"))
            .await
    }

    pub async fn get_release(&self, id: &str) -> Result<ReleaseDetail> {
        let query = format!(
            "query Release($id: String!) {{
                result: release(id: $id) {{ {RELEASE_FIELDS} issues(first: 50) {{ nodes {{ id identifier title }} }} }}
            }}"
        );
        let data: ReadData<_> = self
            .execute_graphql(&query, Some(json!({ "id": id.trim() })))
            .await?;
        Ok(data.result)
    }

    pub async fn list_release_notes_page(
        &self,
        pipeline: Option<&str>,
        release: Option<&str>,
        first: usize,
        after: Option<&str>,
        include_archived: bool,
    ) -> Result<ReadPage<ReleaseNote>> {
        let mut filter = Map::new();
        for (key, id) in [("pipeline", pipeline), ("release", release)] {
            if let Some(id) = id {
                filter.insert(key.into(), json!({ "id": { "eq": id } }));
            }
        }
        let mut vars = page_variables(first, after, include_archived);
        vars["filter"] = json!((!filter.is_empty()).then_some(filter));
        self.read_v04_page("releaseNotes", NOTE_FIELDS, vars, Some("ReleaseNoteFilter"))
            .await
    }

    pub async fn get_release_note(&self, id: &str) -> Result<ReleaseNote> {
        let id = id.trim();
        let query = format!(
            "query ReleaseNote($id: String!) {{
                result: releaseNote(id: $id) {{ {NOTE_FIELDS} documentContent {{ content }} }}
            }}"
        );
        let data: ReadData<_> = self
            .execute_graphql_with_error_map(&query, Some(json!({ "id": id })), |errors| {
                let [error] = errors else { return None };
                (error.extension_code() == Some("INPUT_ERROR") && error.message == "not found")
                    .then(|| CodedError::not_found(format!("Release note {id} not found")))
            })
            .await?;
        Ok(data.result)
    }

    pub(super) async fn read_v04_page<T: DeserializeOwned>(
        &self,
        field: &str,
        fields: &str,
        variables: Value,
        filter_type: Option<&str>,
    ) -> Result<ReadPage<T>> {
        let (filter_var, filter_arg) = if let Some(kind) = filter_type {
            (format!(", $filter: {kind}"), ", filter: $filter")
        } else {
            (String::new(), "")
        };
        let query = format!(
            "query {field}($first: Int!, $after: String, $includeArchived: Boolean!{filter_var}) {{
                result: {field}(first: $first, after: $after, includeArchived: $includeArchived{filter_arg}) {{
                    nodes {{ {fields} }} pageInfo {{ hasNextPage endCursor }}
                }}
            }}"
        );
        let data: ReadData<_> = self.execute_graphql(&query, Some(variables)).await?;
        Ok(data.result)
    }
}

pub(super) fn page_variables(first: usize, after: Option<&str>, include_archived: bool) -> Value {
    json!({ "first": first, "after": after, "includeArchived": include_archived })
}
