//! Demo relations, attachments, and reactions.

use anyhow::Result;

use crate::{
    models::{IssueAttachment, IssueReaction, IssueRelation, IssueRelationKind},
    storage::Storage,
};

/// `(id, identifier, title)` of a demo issue.
type IssueRef = (&'static str, &'static str, &'static str);

const ENG_1: IssueRef = (
    "iss-eng-1",
    "ENG-1",
    "Enforce raw Authorization header for lin_api_ personal keys",
);
const ENG_2: IssueRef = (
    "iss-eng-2",
    "ENG-2",
    "Implement Relay cursor incremental delta sync via updatedAt",
);
const ENG_3: IssueRef = (
    "iss-eng-3",
    "ENG-3",
    "Add trigram FTS5 index with Korean CJK LIKE fallback",
);

pub(super) fn seed_demo_issue_extras(storage: &Storage) -> Result<()> {
    let relations = [
        ("rel-1", ENG_1, IssueRelationKind::Blocks, ENG_2),
        ("rel-2", ENG_3, IssueRelationKind::Related, ENG_2),
    ];
    // Each relation is stored once per issue, read from that issue's side.
    for (id, issue, kind, other) in relations {
        storage.insert_issue_relation(&relation(id, issue, kind, other))?;
        storage.insert_issue_relation(&relation(id, other, kind.inverse(), issue))?;
    }

    let attachments = [
        IssueAttachment {
            metadata_json: None,
            id: "att-1".into(),
            issue_id: ENG_1.0.into(),
            title: "#42 Send raw lin_api_ keys without the Bearer prefix".into(),
            subtitle: Some("Merged".into()),
            url: "https://github.com/bitefoundry-demo/linear/pull/42".into(),
            source_type: Some("github".into()),
            created_at: "2026-11-28T15:00:00Z".into(),
        },
        IssueAttachment {
            metadata_json: None,
            id: "att-2".into(),
            issue_id: ENG_1.0.into(),
            title: "Linear API authentication".into(),
            subtitle: None,
            url: "https://linear.app/developers/graphql".into(),
            source_type: None,
            created_at: "2026-11-28T15:30:00Z".into(),
        },
    ];
    for attachment in &attachments {
        storage.insert_issue_attachment(attachment)?;
    }

    let reactions = [
        ("rxn-1", None, "tada", "usr-minji", "Minji Park"),
        ("rxn-2", Some("cmt-1"), "+1", "usr-jordan", "Jordan Lee"),
        ("rxn-3", Some("cmt-1"), "+1", "usr-sora", "Sora Tanaka"),
    ];
    for (id, comment_id, emoji, user_id, user_name) in reactions {
        storage.insert_issue_reaction(&IssueReaction {
            id: id.into(),
            issue_id: ENG_1.0.into(),
            comment_id: comment_id.map(Into::into),
            emoji: emoji.into(),
            user_id: Some(user_id.into()),
            user_name: Some(user_name.into()),
        })?;
    }
    Ok(())
}

fn relation(id: &str, issue: IssueRef, kind: IssueRelationKind, other: IssueRef) -> IssueRelation {
    IssueRelation {
        id: id.into(),
        issue_id: issue.0.into(),
        kind,
        other_issue_id: other.0.into(),
        other_identifier: other.1.into(),
        other_title: other.2.into(),
    }
}
