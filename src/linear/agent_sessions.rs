use anyhow::Result;
use serde_json::json;

use super::{
    releases::{page_variables, ReadData},
    LinearClient,
};
use crate::models::v04::{AgentSession, AgentSessionDetail, ReadPage};

const SESSION_FIELDS: &str = "id slugId status summary url createdAt updatedAt startedAt endedAt
    appUser { id displayName name } issue { id identifier title } externalLinks { url label }";

impl LinearClient {
    pub async fn list_agent_sessions_page(
        &self,
        first: usize,
        after: Option<&str>,
        include_archived: bool,
    ) -> Result<ReadPage<AgentSession>> {
        let vars = page_variables(first, after, include_archived);
        self.read_v04_page("agentSessions", SESSION_FIELDS, vars, None)
            .await
    }

    pub async fn get_agent_session(
        &self,
        id: &str,
        first: usize,
        after: Option<&str>,
    ) -> Result<AgentSessionDetail> {
        let query = format!(
            "query AgentSession($id: String!, $first: Int!, $after: String) {{
                result: agentSession(id: $id) {{
                    {SESSION_FIELDS}
                    activities(first: $first, after: $after) {{
                        nodes {{
                            id createdAt ephemeral signal
                            content {{
                                __typename
                                ... on AgentActivityResponseContent {{ body }}
                                ... on AgentActivityErrorContent {{ body reasonCode }}
                                ... on AgentActivityActionContent {{ action result }}
                                ... on AgentActivityPromptContent {{ title body }}
                                ... on AgentActivityElicitationContent {{ body }}
                                ... on AgentActivityThoughtContent {{ body }}
                            }}
                        }}
                        pageInfo {{ hasNextPage endCursor }}
                    }}
                }}
            }}"
        );
        let variables = json!({ "id": id.trim(), "first": first, "after": after });
        let data: ReadData<_> = self.execute_graphql(&query, Some(variables)).await?;
        Ok(data.result)
    }
}
