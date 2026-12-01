use chrono::{DateTime, Utc};
use serde::Serialize;

use super::LinearIssue;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SlaStatus {
    Breached,
    HighRisk,
    MediumRisk,
    LowRisk,
    Completed,
    Failed,
}

impl SlaStatus {
    pub(crate) const fn badge(self, ascii: bool) -> &'static str {
        match self {
            Self::Breached => "SLA!",
            Self::HighRisk if !ascii => "SLA↑",
            Self::HighRisk => "SLA^",
            Self::MediumRisk => "SLA~",
            Self::LowRisk => "SLA",
            Self::Completed if !ascii => "SLA✓",
            Self::Completed => "SLA+",
            Self::Failed => "SLA x",
        }
    }
}

fn timestamp(value: &Option<String>) -> Option<DateTime<Utc>> {
    value.as_deref()?.parse().ok()
}

#[must_use]
pub fn compute_sla_status(issue: &LinearIssue, now: DateTime<Utc>) -> Option<SlaStatus> {
    use SlaStatus::*;

    let breach = timestamp(&issue.sla_breaches_at)?;
    if issue.canceled_at.is_some() {
        return None;
    }
    Some(if let Some(completed) = timestamp(&issue.completed_at) {
        if completed < breach {
            Completed
        } else {
            Failed
        }
    } else if now >= breach {
        Breached
    } else if timestamp(&issue.sla_high_risk_at).is_some_and(|at| now >= at) {
        HighRisk
    } else if timestamp(&issue.sla_medium_risk_at).is_some_and(|at| now >= at) {
        MediumRisk
    } else {
        LowRisk
    })
}

pub fn next_sla_transition<'a>(
    issues: impl IntoIterator<Item = &'a LinearIssue>,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    issues
        .into_iter()
        .filter(|issue| issue.completed_at.is_none() && issue.canceled_at.is_none())
        .filter_map(|issue| {
            let breach = timestamp(&issue.sla_breaches_at)?;
            let high = timestamp(&issue.sla_high_risk_at).filter(|at| *at < breach);
            let medium =
                timestamp(&issue.sla_medium_risk_at).filter(|at| *at < high.unwrap_or(breach));
            [medium, high, Some(breach)]
                .into_iter()
                .flatten()
                .find(|at| *at > now)
        })
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_completion_and_cancellation_match_linear_statuses() {
        let mut issue = crate::demo::demo_issues().remove(0);
        let now = "2026-04-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let time = |hour| now + chrono::Duration::hours(hour);
        issue.sla_type = Some("all".into());
        assert_eq!(compute_sla_status(&issue, now), None);
        assert_eq!(next_sla_transition([&issue], now), None);
        issue.sla_medium_risk_at = Some(time(1).to_rfc3339());
        issue.sla_high_risk_at = Some(time(2).to_rfc3339());
        issue.sla_breaches_at = Some(time(3).to_rfc3339());
        for (hour, status, next) in [
            (0, SlaStatus::LowRisk, Some(time(1))),
            (1, SlaStatus::MediumRisk, Some(time(2))),
            (2, SlaStatus::HighRisk, Some(time(3))),
            (3, SlaStatus::Breached, None),
        ] {
            assert_eq!(compute_sla_status(&issue, time(hour)), Some(status));
            assert_eq!(next_sla_transition([&issue], time(hour)), next);
        }
        issue.completed_at = Some(time(2).to_rfc3339());
        assert_eq!(
            compute_sla_status(&issue, time(4)),
            Some(SlaStatus::Completed)
        );
        issue.completed_at = Some(time(3).to_rfc3339());
        assert_eq!(compute_sla_status(&issue, time(4)), Some(SlaStatus::Failed));
        assert_eq!(next_sla_transition([&issue], now), None);
        issue.canceled_at = Some(time(2).to_rfc3339());
        assert_eq!(compute_sla_status(&issue, time(4)), None);
        assert_eq!(next_sla_transition([&issue], now), None);
    }
}
