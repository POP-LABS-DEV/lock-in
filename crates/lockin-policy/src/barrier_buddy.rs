//! Buddy path. Distinct partner approvals inside the window pass it.

use lockin_proto::commitment::v1::BuddyPath;

use crate::barrier::BarrierStatus;

/// One verified approval. The caller has already checked the signature.
#[derive(Debug, Clone, Copy)]
pub struct BuddyApproval<'a> {
    pub path_id: &'a str,
    pub partnership_id: &'a str,
    pub starts_at_unix_ms: i64,
    pub ends_at_unix_ms: i64,
}

/// `None` when enough distinct approvals cover `path_id`.
///
/// `min_approvals` of 0 still requires one. An empty approval list never passes.
/// The same partnership id counts once. An empty partnership list accepts any id.
/// A non-empty list accepts only those ids. `now` must be inside
/// `[starts_at_unix_ms, ends_at_unix_ms)`.
#[must_use]
pub fn eval_buddy(
    path_id: &str,
    buddy: &BuddyPath,
    approvals: &[BuddyApproval<'_>],
    now_unix_ms: i64,
) -> Option<BarrierStatus> {
    let needed = if buddy.min_approvals > 0 {
        usize::try_from(buddy.min_approvals).unwrap_or(usize::MAX)
    } else {
        1
    };
    let mut seen = Vec::new();
    for approval in approvals {
        if approval.path_id != path_id || approval.partnership_id.is_empty() {
            continue;
        }
        if approval.starts_at_unix_ms > now_unix_ms || now_unix_ms >= approval.ends_at_unix_ms {
            continue;
        }
        if !buddy.partnership_ids.is_empty()
            && !buddy
                .partnership_ids
                .iter()
                .any(|id| id == approval.partnership_id)
        {
            continue;
        }
        if seen.contains(&approval.partnership_id) {
            continue;
        }
        seen.push(approval.partnership_id);
    }
    if seen.len() >= needed {
        None
    } else {
        Some(BarrierStatus::NeedBuddy {
            path_id: path_id.to_owned(),
        })
    }
}
