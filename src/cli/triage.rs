use anyhow::Result;
use clap::Subcommand;
use serde_json::json;

use super::{
    format::{issue_json, print_json, OutputOptions},
    inbox::snooze_until,
};
use crate::service::{triage::TriageAction, LinearService};

#[derive(Debug, Subcommand)]
pub enum TriageCommand {
    /// Move the issue into its team's default state.
    Accept { id: String },
    /// Move the issue into its team's canceled state.
    Decline { id: String },
    /// Link the issue to its canonical issue and move it into the canceled state.
    Duplicate {
        id: String,
        #[arg(long)]
        of: String,
    },
    /// Hide the issue from Triage for a duration such as 3h, 1d, or 2w.
    Snooze {
        id: String,
        #[arg(long = "for", value_name = "DURATION")]
        duration: String,
    },
}

pub(super) async fn handle_triage(
    service: &LinearService,
    command: TriageCommand,
    out: OutputOptions,
) -> Result<()> {
    let (id, action, verb) = match command {
        TriageCommand::Accept { id } => (id, TriageAction::Accept, "Accepted"),
        TriageCommand::Decline { id } => (id, TriageAction::Decline, "Declined"),
        TriageCommand::Duplicate { id, of } => {
            (id, TriageAction::Duplicate(of), "Marked duplicate")
        }
        TriageCommand::Snooze { id, duration } => (
            id,
            TriageAction::Snooze(snooze_until(&duration)?),
            "Snoozed",
        ),
    };
    let issue = service.apply_triage(&id, action).await?;
    if out.json {
        print_json(&json!({ "ok": true, "issue": issue_json(&issue) }))
    } else {
        println!("{verb} {}", issue.identifier);
        Ok(())
    }
}
