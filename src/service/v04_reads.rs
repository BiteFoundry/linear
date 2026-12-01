use std::future::Future;

use anyhow::Result;

use super::{LinearService, ServiceBackend};
use crate::{
    demo::v04,
    models::{
        v04::{
            AgentSession, AgentSessionDetail, ReadPage, Release, ReleaseDetail, ReleaseGroup,
            ReleaseNote,
        },
        CodedError,
    },
};

const RELEASE_PAGE_SIZE: usize = 50;

impl LinearService {
    pub async fn list_agent_sessions(
        &self,
        first: usize,
        include_archived: bool,
    ) -> Result<Vec<AgentSession>> {
        if let ServiceBackend::Live { client } = &self.backend {
            return Ok(client
                .list_agent_sessions_page(first, None, include_archived)
                .await?
                .nodes);
        }
        Ok([v04::reads()?.session.session]
            .into_iter()
            .take(first)
            .collect())
    }

    pub async fn get_agent_session(&self, id: &str, first: usize) -> Result<AgentSessionDetail> {
        if let ServiceBackend::Live { client } = &self.backend {
            return client.get_agent_session(id, first, None).await;
        }
        let mut detail = v04::reads()?.session;
        demo_lookup(
            id,
            &detail.session.id,
            &detail.session.slug_id,
            "Agent session",
        )?;
        let activities = &mut detail.activities;
        activities.page_info.has_next_page = first < activities.nodes.len();
        activities.nodes.truncate(first);
        activities.page_info.end_cursor = activities.nodes.last().map(|item| item.id.clone());
        Ok(detail)
    }

    pub async fn list_release_pipelines(&self) -> Result<Vec<ReleaseGroup>> {
        self.list_release_pipelines_with_archived(false).await
    }

    pub(crate) async fn list_release_pipelines_with_archived(
        &self,
        include_archived: bool,
    ) -> Result<Vec<ReleaseGroup>> {
        if let ServiceBackend::Live { client } = &self.backend {
            return collect_pages(|after| async move {
                client
                    .list_release_pipelines_page(
                        RELEASE_PAGE_SIZE,
                        after.as_deref(),
                        include_archived,
                    )
                    .await
            })
            .await;
        }
        Ok(vec![v04::reads()?.release.release.pipeline])
    }

    pub async fn list_releases(
        &self,
        pipeline: Option<&str>,
        include_archived: bool,
    ) -> Result<Vec<Release>> {
        if let ServiceBackend::Live { client } = &self.backend {
            return collect_pages(|after| async move {
                client
                    .list_releases_page(
                        pipeline,
                        RELEASE_PAGE_SIZE,
                        after.as_deref(),
                        include_archived,
                    )
                    .await
            })
            .await;
        }
        Ok([v04::reads()?.release.release]
            .into_iter()
            .filter(|r| pipeline.is_none_or(|id| id == r.pipeline.id))
            .collect())
    }

    pub async fn get_release(&self, id: &str) -> Result<ReleaseDetail> {
        if let ServiceBackend::Live { client } = &self.backend {
            return client.get_release(id).await;
        }
        let detail = v04::reads()?.release;
        demo_lookup(id, &detail.release.id, &detail.release.slug_id, "Release")?;
        Ok(detail)
    }

    pub async fn list_release_notes(
        &self,
        pipeline: Option<&str>,
        release: Option<&str>,
    ) -> Result<Vec<ReleaseNote>> {
        self.list_release_notes_with_archived(pipeline, release, false)
            .await
    }

    pub(crate) async fn list_release_notes_with_archived(
        &self,
        pipeline: Option<&str>,
        release: Option<&str>,
        include_archived: bool,
    ) -> Result<Vec<ReleaseNote>> {
        if let ServiceBackend::Live { client } = &self.backend {
            return collect_pages(|after| async move {
                client
                    .list_release_notes_page(
                        pipeline,
                        release,
                        RELEASE_PAGE_SIZE,
                        after.as_deref(),
                        include_archived,
                    )
                    .await
            })
            .await;
        }
        let mut demo = v04::reads()?;
        let matches = pipeline.is_none_or(|id| id == demo.release.release.pipeline.id)
            && release.is_none_or(|id| id == demo.release.release.id);
        demo.note.document_content = None;
        Ok(matches.then_some(demo.note).into_iter().collect())
    }

    pub async fn get_release_note(&self, id: &str) -> Result<ReleaseNote> {
        if let ServiceBackend::Live { client } = &self.backend {
            return client.get_release_note(id).await;
        }
        let detail = v04::reads()?.note;
        demo_lookup(id, &detail.id, &detail.slug_id, "Release note")?;
        Ok(detail)
    }
}

async fn collect_pages<T, F>(mut fetch: impl FnMut(Option<String>) -> F) -> Result<Vec<T>>
where
    F: Future<Output = Result<ReadPage<T>>>,
{
    let mut nodes = Vec::new();
    let mut after = None;
    loop {
        let page = fetch(after).await?;
        nodes.extend(page.nodes);
        after = page
            .page_info
            .end_cursor
            .filter(|_| page.page_info.has_next_page);
        if after.is_none() {
            return Ok(nodes);
        }
    }
}

fn demo_lookup(id: &str, uuid: &str, slug: &str, entity: &str) -> Result<()> {
    match id.trim() {
        id if id == uuid || id == slug => Ok(()),
        id => Err(CodedError::not_found(format!("{entity} {id} not found")).into()),
    }
}
