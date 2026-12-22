//! Wire types for issues, comments, and issue mutation payloads.

use serde::Deserialize;

use super::NodeConnection;
use crate::{
    linear::issue_extras::{WireAttachment, WireReaction, WireRelation},
    models::{IssueDetail, IssueReaction, LinearComment, LinearIssue, WorkflowStateType},
};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssuesPageData {
    pub issues: NodeConnection<WireIssue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueDetailData {
    pub issue: Option<WireIssueDetail>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueStateRef {
    pub id: String,
    pub name: String,
    #[serde(rename = "type", default)]
    pub state_type: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueTeamRef {
    pub id: String,
    pub key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueUserRef {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueCycleRef {
    pub id: String,
    #[serde(default)]
    pub number: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueProjectRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueParentRef {
    pub id: String,
    pub identifier: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueLabelRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssue {
    pub id: String,
    pub identifier: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub estimate: Option<f64>,
    #[serde(default)]
    pub state: Option<WireIssueStateRef>,
    #[serde(default)]
    pub team: Option<WireIssueTeamRef>,
    #[serde(default)]
    pub assignee: Option<WireIssueUserRef>,
    #[serde(default)]
    pub cycle: Option<WireIssueCycleRef>,
    #[serde(default)]
    pub project: Option<WireIssueProjectRef>,
    #[serde(default)]
    pub parent: Option<WireIssueParentRef>,
    #[serde(default)]
    pub labels: Option<NodeConnection<WireIssueLabelRef>>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub archived_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub due_date: Option<String>,
    #[serde(default)]
    pub branch_name: Option<String>,
    #[serde(default)]
    pub sort_order: f64,
    pub sub_issue_sort_order: Option<f64>,
    pub sla_started_at: Option<String>,
    pub sla_medium_risk_at: Option<String>,
    pub sla_high_risk_at: Option<String>,
    pub sla_breaches_at: Option<String>,
    pub sla_type: Option<String>,
    pub completed_at: Option<String>,
    pub canceled_at: Option<String>,
    pub creator: Option<WireIssueUserRef>,
    pub project_milestone: Option<WireIssueProjectRef>,
    pub snoozed_until_at: Option<String>,
    pub subscribers: Option<NodeConnection<WireIssueUserRef>>,
    pub trashed: Option<bool>,
}

impl From<WireIssue> for LinearIssue {
    fn from(raw: WireIssue) -> Self {
        let (state_id, state_name, state_type) = match raw.state {
            Some(s) => (
                s.id,
                s.name,
                WorkflowStateType::from_str_lossy(&s.state_type),
            ),
            None => (
                String::new(),
                "Unknown".to_string(),
                WorkflowStateType::Backlog,
            ),
        };
        let (team_id, team_key) = match raw.team {
            Some(t) => (t.id, t.key),
            None => (String::new(), String::new()),
        };
        let (assignee_id, assignee_name) = match raw.assignee {
            Some(a) => (Some(a.id), Some(a.display_name.unwrap_or(a.name))),
            None => (None, None),
        };
        let (cycle_id, cycle_name) = match raw.cycle {
            Some(c) => {
                let label = c
                    .name
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| c.number.map(|n| format!("Cycle {n}")));
                (Some(c.id), label)
            }
            None => (None, None),
        };
        let (project_id, project_name) = match raw.project {
            Some(p) => (Some(p.id), Some(p.name)),
            None => (None, None),
        };
        let (parent_id, parent_identifier) = match raw.parent {
            Some(p) => (Some(p.id), Some(p.identifier)),
            None => (None, None),
        };
        let (label_ids, label_names) = match raw.labels {
            Some(conn) => {
                let mut ids = Vec::with_capacity(conn.nodes.len());
                let mut names = Vec::with_capacity(conn.nodes.len());
                for label in conn.nodes {
                    ids.push(label.id);
                    names.push(label.name);
                }
                (ids, names)
            }
            None => (Vec::new(), Vec::new()),
        };

        let (subscriber_ids, subscriber_names) = raw
            .subscribers
            .into_iter()
            .flat_map(|conn| conn.nodes)
            .map(|user| (user.id, user.display_name.unwrap_or(user.name)))
            .unzip();
        let (creator_id, creator_name) = raw
            .creator
            .map(|user| (Some(user.id), Some(user.display_name.unwrap_or(user.name))))
            .unwrap_or_default();
        let (project_milestone_id, project_milestone_name) = raw
            .project_milestone
            .map(|milestone| (Some(milestone.id), Some(milestone.name)))
            .unwrap_or_default();
        Self {
            id: raw.id,
            identifier: raw.identifier,
            title: raw.title,
            description: raw.description,
            priority: raw.priority.clamp(0, 4),
            estimate: raw.estimate,
            state_id,
            state_name,
            state_type,
            team_id,
            team_key,
            assignee_id,
            assignee_name,
            cycle_id,
            cycle_name,
            project_id,
            project_name,
            parent_id,
            parent_identifier,
            label_ids,
            label_names,
            url: raw.url,
            archived: raw.archived_at.is_some() || raw.trashed.unwrap_or(false),
            created_at: raw.created_at,
            updated_at: raw.updated_at,
            due_date: raw.due_date,
            branch_name: raw.branch_name.filter(|b| !b.trim().is_empty()),
            sort_order: raw.sort_order,
            sub_issue_sort_order: raw.sub_issue_sort_order,
            sla_started_at: raw.sla_started_at,
            sla_medium_risk_at: raw.sla_medium_risk_at,
            sla_high_risk_at: raw.sla_high_risk_at,
            sla_breaches_at: raw.sla_breaches_at,
            sla_type: raw.sla_type,
            completed_at: raw.completed_at,
            canceled_at: raw.canceled_at,
            creator_id,
            creator_name,
            project_milestone_id,
            project_milestone_name,
            snoozed_until_at: raw.snoozed_until_at,
            subscriber_ids,
            subscriber_names,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireComment {
    pub resolved_at: Option<String>,
    pub resolving_user: Option<crate::linear::issue_stage3::WireHistoryName>,
    pub id: String,
    pub body: String,
    #[serde(default)]
    pub user: Option<WireIssueUserRef>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub edited_at: Option<String>,
    #[serde(default)]
    pub parent: Option<WireNodeRef>,
    #[serde(default)]
    pub reactions: Vec<WireReaction>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct WireNodeRef {
    pub id: String,
}

impl WireComment {
    pub fn into_model(self, issue_id: &str) -> LinearComment {
        let (user_id, user_name) = match self.user {
            Some(u) => (Some(u.id), Some(u.display_name.unwrap_or(u.name))),
            None => (None, None),
        };
        LinearComment {
            id: self.id,
            issue_id: issue_id.to_string(),
            body: self.body,
            user_id,
            user_name,
            created_at: self.created_at,
            updated_at: self.updated_at,
            parent_id: self.parent.map(|p| p.id),
            edited_at: self.edited_at,
            resolved_at: self.resolved_at,
            resolving_user_name: self.resolving_user.map(|u| u.display()),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireIssueDetail {
    #[serde(flatten)]
    pub base: WireIssue,
    #[serde(default)]
    pub comments: Option<NodeConnection<WireComment>>,
    #[serde(default)]
    pub children: Option<NodeConnection<WireIssue>>,
    #[serde(default)]
    pub reactions: Vec<WireReaction>,
    #[serde(default)]
    pub relations: Option<NodeConnection<WireRelation>>,
    #[serde(default)]
    pub inverse_relations: Option<NodeConnection<WireRelation>>,
    #[serde(default)]
    pub attachments: Option<NodeConnection<WireAttachment>>,
}

impl From<WireIssueDetail> for IssueDetail {
    fn from(raw: WireIssueDetail) -> Self {
        fn more<T>(connection: &Option<NodeConnection<T>>) -> bool {
            connection
                .as_ref()
                .is_some_and(NodeConnection::has_next_page)
        }
        let truncated_collections = [
            ("comments", more(&raw.comments)),
            ("children", more(&raw.children)),
            (
                "relations",
                more(&raw.relations) || more(&raw.inverse_relations),
            ),
            ("attachments", more(&raw.attachments)),
        ]
        .into_iter()
        .filter(|(_, truncated)| *truncated)
        .map(|(name, _)| name.to_owned())
        .collect();
        let issue: LinearIssue = raw.base.into();
        let issue_id = issue.id.clone();
        let mut reactions: Vec<IssueReaction> = raw
            .reactions
            .into_iter()
            .map(|r| r.into_model(&issue_id, None))
            .collect();
        let mut comments = Vec::new();
        for mut comment in raw.comments.map(|c| c.nodes).unwrap_or_default() {
            let on_comment = std::mem::take(&mut comment.reactions);
            reactions.extend(
                on_comment
                    .into_iter()
                    .map(|r| r.into_model(&issue_id, Some(&comment.id))),
            );
            comments.push(comment.into_model(&issue_id));
        }
        let mut sub_issues: Vec<LinearIssue> = raw
            .children
            .map(|c| c.nodes.into_iter().map(LinearIssue::from).collect())
            .unwrap_or_default();
        for child in &mut sub_issues {
            if child.parent_id.is_none() {
                child.parent_id = Some(issue_id.clone());
                child.parent_identifier = Some(issue.identifier.clone());
            }
        }
        sub_issues.sort_by(crate::models::issue_order::compare_child_ranks);
        let outgoing = raw.relations.map(|c| c.nodes).unwrap_or_default();
        let incoming = raw.inverse_relations.map(|c| c.nodes).unwrap_or_default();
        let relations = outgoing
            .into_iter()
            .filter_map(|r| r.into_model(&issue_id, true))
            .chain(
                incoming
                    .into_iter()
                    .filter_map(|r| r.into_model(&issue_id, false)),
            )
            .collect();
        let attachments = raw
            .attachments
            .map(|c| c.nodes)
            .unwrap_or_default()
            .into_iter()
            .map(|a| a.into_model(&issue_id))
            .collect();
        Self {
            issue,
            comments,
            sub_issues,
            truncated_collections,
            relations,
            attachments,
            reactions,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueMutationData {
    #[serde(alias = "issueCreate", alias = "issueUpdate")]
    pub payload: IssueMutationPayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueMutationPayload {
    pub success: bool,
    pub issue: Option<WireIssue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueBatchUpdateData {
    pub issue_batch_update: IssueBatchPayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueBatchPayload {
    pub success: bool,
    #[serde(default)]
    pub issues: Vec<WireIssue>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommentCreateData {
    pub comment_create: CommentCreatePayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommentCreatePayload {
    pub success: bool,
    pub comment: Option<WireComment>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueArchiveData {
    pub issue_archive: IssueArchivePayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueUnarchiveData {
    pub issue_unarchive: IssueArchivePayload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IssueArchivePayload {
    pub success: bool,
    pub entity: Option<WireIssue>,
}
