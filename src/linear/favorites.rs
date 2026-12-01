use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{types::NodeConnection, LinearClient};
use crate::models::{CodedError, Favorite, FavoriteKind};

const FIELDS: &str = "id type sortOrder folderName
    issue { id identifier title } project { id name } customView { id name }
    document { id title } cycle { id number name } team { id key name } url";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireFavorite {
    id: String,
    #[serde(rename = "type")]
    fav_type: String,
    sort_order: f64,
    folder_name: Option<String>,
    issue: Option<Target>,
    project: Option<Target>,
    custom_view: Option<Target>,
    document: Option<Target>,
    cycle: Option<Target>,
    team: Option<Target>,
    url: Option<String>,
}

#[derive(Deserialize)]
struct Target {
    id: String,
    name: Option<String>,
    title: Option<String>,
    identifier: Option<String>,
    number: Option<i64>,
}

impl From<WireFavorite> for Favorite {
    fn from(f: WireFavorite) -> Self {
        let label = [
            &f.issue,
            &f.project,
            &f.custom_view,
            &f.document,
            &f.cycle,
            &f.team,
        ]
        .into_iter()
        .flatten()
        .next()
        .map(
            |target| match (&target.identifier, &target.title, target.number) {
                (Some(id), Some(title), _) => format!("{id} {title}"),
                (_, _, Some(number)) => format!(
                    "Cycle {number}{}",
                    target
                        .name
                        .as_ref()
                        .map(|name| format!(" - {name}"))
                        .unwrap_or_default()
                ),
                _ => target
                    .name
                    .clone()
                    .or_else(|| target.title.clone())
                    .unwrap_or_default(),
            },
        )
        .or(f.folder_name)
        .or_else(|| f.url.clone())
        .unwrap_or_else(|| f.fav_type.clone());
        Self {
            id: f.id,
            fav_type: f.fav_type,
            sort_order: f.sort_order,
            label,
            issue_id: f.issue.map(|target| target.id),
            project_id: f.project.map(|target| target.id),
            custom_view_id: f.custom_view.map(|target| target.id),
            document_id: f.document.map(|target| target.id),
            cycle_id: f.cycle.map(|target| target.id),
            team_id: f.team.map(|target| target.id),
            url: f.url,
        }
    }
}

impl LinearClient {
    pub async fn list_favorites(&self) -> Result<Vec<Favorite>> {
        #[derive(Deserialize)]
        struct Data {
            favorites: NodeConnection<WireFavorite>,
        }

        let query = format!("query Favorites($after: String) {{
            favorites(first: 100, after: $after) {{ nodes {{ {FIELDS} }} pageInfo {{ hasNextPage endCursor }} }}
        }}");
        let mut after = None;
        let mut favorites = Vec::new();
        loop {
            let data: Data = self
                .execute_graphql(&query, Some(json!({ "after": after })))
                .await?;
            favorites.extend(data.favorites.nodes.into_iter().map(Favorite::from));
            after = data
                .favorites
                .page_info
                .filter(|p| p.has_next_page)
                .and_then(|p| p.end_cursor);
            if after.is_none() {
                return Ok(favorites);
            }
        }
    }

    pub async fn add_favorite(&self, kind: FavoriteKind, id: &str) -> Result<Favorite> {
        let key = match kind {
            FavoriteKind::Issue => "issueId",
            FavoriteKind::Project => "projectId",
            FavoriteKind::View => "customViewId",
            FavoriteKind::Document => "documentId",
        };
        let query = format!(
            "mutation FavoriteCreate($input: FavoriteCreateInput!) {{
            favoriteCreate(input: $input) {{ success favorite {{ {FIELDS} }} }}
        }}"
        );
        let data: Value = self
            .execute_graphql(&query, Some(json!({"input": {key: id}})))
            .await?;
        let payload = mutation_payload(data, "favoriteCreate")?;
        Ok(serde_json::from_value::<WireFavorite>(payload["favorite"].clone())?.into())
    }

    pub async fn remove_favorite(&self, id: &str) -> Result<()> {
        self.delete_reference("FavoriteDelete", "favoriteDelete", id)
            .await
    }

    pub(super) async fn delete_reference(&self, name: &str, field: &str, id: &str) -> Result<()> {
        let query = format!("mutation {name}($id: String!) {{ {field}(id: $id) {{ success }} }}");
        let data: Value = self
            .execute_graphql(&query, Some(json!({"id": id})))
            .await?;
        mutation_payload(data, field).map(|_| ())
    }
}

pub(super) fn mutation_payload(mut data: Value, operation: &str) -> Result<Value> {
    let payload = data[operation].take();
    if payload["success"] == true {
        Ok(payload)
    } else {
        Err(
            CodedError::api_error(format!("Linear {operation} returned success=false"), None)
                .into(),
        )
    }
}
