//! CLI handlers for `linear inbox`.

use anyhow::Result;
use chrono::{Duration, Utc};
use serde_json::json;

use super::{
    args::{InboxAction, InboxCmd, InboxListArgs},
    format::{print_json, OutputOptions},
    format_extra::print_notifications,
};
use crate::{
    models::{CodedError, LinearNotification},
    service::LinearService,
};

/// Dispatches `linear inbox [subcommand]`; no subcommand lists the inbox.
pub async fn handle_inbox(
    service: &LinearService,
    cmd: InboxCmd,
    out: OutputOptions,
) -> Result<()> {
    match cmd.action.unwrap_or(InboxAction::List(cmd.list)) {
        InboxAction::ReadAll => {
            service.mark_all_notifications_read().await?;
            report_all("Marked all notifications read", out)
        }
        InboxAction::ArchiveAll { confirm } => {
            if !confirm {
                return Err(CodedError::invalid_argument(
                    "Pass --confirm to archive all notifications",
                )
                .into());
            }
            service.archive_all_notifications().await?;
            report_all("Archived all notifications", out)
        }
        InboxAction::Unarchive { id } => report(
            &service.unarchive_notification(&id).await?,
            "Restored notification",
            out,
        ),
        InboxAction::List(args) => cmd_list(service, &args, out).await,
        InboxAction::Read { id } => {
            let n = service.set_notification_read(&id, true).await?;
            report(&n, "Marked read", out)
        }
        InboxAction::Unread { id } => {
            let n = service.set_notification_read(&id, false).await?;
            report(&n, "Marked unread", out)
        }
        InboxAction::Snooze { id, duration } => {
            let until = snooze_until(&duration)?;
            let n = service.snooze_notification(&id, Some(until)).await?;
            report(&n, "Snoozed", out)
        }
        InboxAction::Unsnooze { id } => {
            let n = service.snooze_notification(&id, None).await?;
            report(&n, "Unsnoozed", out)
        }
        InboxAction::Archive { id, confirm } => {
            if !confirm {
                return Err(CodedError::invalid_argument(format!(
                    "Refusing to archive notification {id} without --confirm."
                ))
                .into());
            }
            service.archive_notification(&id).await?;
            if out.json {
                print_json(&json!({ "ok": true, "id": id, "archived": true }))
            } else {
                println!("Archived notification {id}");
                Ok(())
            }
        }
    }
}

async fn cmd_list(service: &LinearService, args: &InboxListArgs, out: OutputOptions) -> Result<()> {
    if args.refresh {
        service.refresh_inbox().await?;
    }
    let mut notifications = service.list_inbox(args.snoozed).await?;
    let unread = notifications.iter().filter(|n| n.is_unread()).count();
    if args.unread {
        notifications.retain(LinearNotification::is_unread);
    }
    if out.json {
        print_json(&json!({
            "ok": true,
            "count": notifications.len(),
            "unread": unread,
            "notifications": notifications,
        }))
    } else {
        print_notifications(&notifications);
        Ok(())
    }
}

fn report_all(verb: &str, out: OutputOptions) -> Result<()> {
    if out.json {
        print_json(&json!({ "ok": true }))
    } else {
        println!("{verb}");
        Ok(())
    }
}

pub(super) fn snooze_until(duration: &str) -> Result<chrono::DateTime<Utc>> {
    Utc::now()
        .checked_add_signed(parse_snooze(duration)?)
        .ok_or_else(|| {
            CodedError::invalid_argument("snooze time is outside the supported date range").into()
        })
}

fn report(n: &LinearNotification, verb: &str, out: OutputOptions) -> Result<()> {
    if out.json {
        print_json(&json!({ "ok": true, "notification": n }))
    } else {
        println!("{verb} {}", n.id);
        Ok(())
    }
}

/// Parses a snooze length such as `3h`, `1d`, or `2w`.
fn parse_snooze(spec: &str) -> Result<Duration> {
    let spec = spec.trim();
    let unit_at = spec.char_indices().last().map_or(0, |(i, _)| i);
    let (count, unit) = spec.split_at(unit_at);
    let length = count.parse::<i64>().ok().filter(|n| *n > 0).and_then(|n| {
        match unit.to_ascii_lowercase().as_str() {
            "h" => Duration::try_hours(n),
            "d" => Duration::try_days(n),
            "w" => Duration::try_weeks(n),
            _ => None,
        }
    });
    length.ok_or_else(|| {
        CodedError::invalid_argument(format!(
            "snooze length must be a number followed by h, d, or w (e.g. 3h, 1d), got `{spec}`"
        ))
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snooze_lengths_parse_hours_days_and_weeks() {
        assert_eq!(parse_snooze("3h").unwrap(), Duration::hours(3));
        assert_eq!(parse_snooze(" 1D ").unwrap(), Duration::days(1));
        assert_eq!(parse_snooze("2w").unwrap(), Duration::weeks(2));
        for bad in ["", "h", "0d", "-1d", "3", "3x", "1.5h", "내일"] {
            assert!(parse_snooze(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
