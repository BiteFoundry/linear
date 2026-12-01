use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;

use super::effects::AsyncResult;
use crate::{linear::SemanticSearchHit, service::LinearService, ui::state::RankedSearch};

pub(super) fn spawn_ranked_search(
    service: Option<&Arc<LinearService>>,
    term: Arc<str>,
    kind: RankedSearch,
    tx: &UnboundedSender<AsyncResult>,
) {
    let Some(service) = service.cloned() else {
        return;
    };
    let tx = tx.clone();
    tokio::spawn(async move {
        let result = match kind {
            RankedSearch::Semantic => service.semantic_search(&term, &[], 20, false).await,
            RankedSearch::Filter {
                team_id,
                project_id,
            } => service
                .search_issues_by_filter_prompt(
                    &term,
                    team_id.as_deref(),
                    project_id.as_deref(),
                    25,
                )
                .await
                .map(|issues| issues.into_iter().map(SemanticSearchHit::from).collect()),
        }
        .map_err(|err| err.to_string());
        let _ = tx.send(AsyncResult::RankedSearchLoaded(term, result));
    });
}
