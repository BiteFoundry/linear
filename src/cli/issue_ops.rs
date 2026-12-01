use anyhow::Result;
use clap::Subcommand;
use serde_json::json;

use super::{
    args::IssuesAction,
    format::{issue_json, print_json, print_labels, OutputOptions},
};
use crate::{
    models::CodedError,
    service::{issue_ops::team_estimation_choices, resolve::resolve_team, LinearService},
};

#[derive(Debug, Subcommand)]
pub enum LabelsAction {
    /// Create an issue label.
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        team: Option<String>,
        #[arg(long, value_name = "#hex")]
        color: Option<String>,
    },
}

pub async fn handle_labels(
    service: &LinearService,
    action: LabelsAction,
    out: OutputOptions,
) -> Result<()> {
    let LabelsAction::Create { name, team, color } = action;
    let label = service
        .create_label(&name, team.as_deref(), color.as_deref())
        .await?;
    if out.json {
        print_json(&json!({ "ok": true, "label": label }))
    } else {
        print_labels(&[label]);
        Ok(())
    }
}

pub async fn handle_issue_operation(
    service: &LinearService,
    action: IssuesAction,
    out: OutputOptions,
) -> Result<()> {
    use IssuesAction::*;
    let (issue, action) = match action {
        Subscribe { id_or_key } => (service.subscribe_issue(&id_or_key).await?, "Subscribed to"),
        Unsubscribe { id_or_key } => (
            service.unsubscribe_issue(&id_or_key).await?,
            "Unsubscribed from",
        ),
        AddLabel { id_or_key, label } => (
            service.add_issue_label(&id_or_key, &label).await?,
            "Added label to",
        ),
        RemoveLabel { id_or_key, label } => (
            service.remove_issue_label(&id_or_key, &label).await?,
            "Removed label from",
        ),
        Delete { id_or_key, confirm } => {
            if !confirm {
                return Err(
                    CodedError::invalid_argument("Pass --confirm to delete the issue").into(),
                );
            }
            let outcome = service.delete_issue(&id_or_key).await?;
            if out.json {
                return print_json(&json!({ "ok": true, "id": outcome.id,
                    "identifier": outcome.identifier, "deleted": true }));
            }
            println!("Deleted {}", outcome.identifier);
            return Ok(());
        }
        Remind { id_or_key, at } => {
            let at = service.remind_issue(&id_or_key, &at).await?;
            if out.json {
                return print_json(&json!({ "ok": true, "issue": id_or_key, "reminder_at": at }));
            }
            println!("Reminder for {id_or_key} set for {at}");
            return Ok(());
        }
        _ => unreachable!("issue operation dispatch"),
    };
    if out.json {
        print_json(&json!({ "ok": true, "issue": issue_json(&issue) }))
    } else {
        println!("{action} {}", issue.identifier);
        Ok(())
    }
}

pub async fn estimate_update(
    service: &LinearService,
    issue: &str,
    team: Option<&str>,
    estimate: Option<&str>,
) -> Result<(Option<f64>, bool)> {
    let Some(spec) = estimate else {
        return Ok((None, false));
    };
    let spec = spec.trim();
    if spec.eq_ignore_ascii_case("none") {
        return Ok((None, true));
    }
    service.list_teams().await?;
    let current_team;
    let team = match team {
        Some(team) => team,
        None => {
            current_team = service.get_issue(issue).await?.issue.team_id;
            &current_team
        }
    };
    let team = resolve_team(service.storage(), team)?;
    let points = spec.parse::<f64>().ok();
    let estimate = team_estimation_choices(&team)
        .into_iter()
        .find_map(|(value, label)| {
            (Some(value) == points || label.eq_ignore_ascii_case(spec)).then_some(value)
        })
        .ok_or_else(|| {
            CodedError::invalid_argument(format!(
                "Estimate {spec} is outside the {} scale",
                team.key
            ))
        })?;
    Ok((Some(estimate), false))
}
