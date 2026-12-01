use std::sync::Arc;

use crate::{linear::SemanticSearchHit, service::search::RemoteSearchResults, ui::TuiState};

pub type RankedResult = Result<Vec<SemanticSearchHit>, String>;

pub(super) fn apply_remote_search(
    state: &mut TuiState,
    term: Arc<str>,
    result: Result<RemoteSearchResults, String>,
) {
    use SemanticSearchHit::{Document, Project};
    state.complete_search(
        term,
        result.map(|results| {
            results
                .issues
                .into_iter()
                .map(SemanticSearchHit::from)
                .chain(results.projects.into_iter().map(Project))
                .chain(results.documents.into_iter().map(Document))
                .collect()
        }),
    );
}
