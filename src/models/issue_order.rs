use std::cmp::Ordering;

use super::LinearIssue;

pub(crate) fn rank_near(anchor: f64, neighbor: Option<f64>, after: bool) -> f64 {
    let step = if after { 1.0 } else { -1.0 };
    neighbor.map_or(anchor + step, |rank| anchor.midpoint(rank))
}

pub(crate) fn compare_child_ranks(a: &LinearIssue, b: &LinearIssue) -> Ordering {
    match (a.sub_issue_sort_order, b.sub_issue_sort_order) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}
