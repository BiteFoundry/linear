use serde::Deserialize;

use crate::models::v04::{AgentSessionDetail, ReleaseDetail, ReleaseNote};

#[derive(Deserialize)]
pub(crate) struct DemoReads {
    pub session: AgentSessionDetail,
    pub release: ReleaseDetail,
    pub note: ReleaseNote,
}

pub(crate) fn reads() -> serde_json::Result<DemoReads> {
    serde_json::from_str(include_str!("v04.json"))
}
