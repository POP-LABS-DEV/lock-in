//! Insert, rename, rank, and delete commitment levels.
//!
//! The active level and its protections stay put. Raising and lowering live in
//! [`crate::commitment`]. This module does not read a clock and does not do IO.

use lockin_proto::commitment::v1::{Commitment, CommitmentLevel};

const OFF: &str = "off";
const DEVICE_LOCK: &str = "device-lock";

/// Why a level edit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelEditError {
    /// The id is empty.
    EmptyId,
    /// The id is `off` or `device-lock` where those rows are fixed.
    ReservedId,
    /// The id is already in the commitment.
    DuplicateId,
    /// The id is not `level-` plus 8 lowercase hex characters.
    BadId,
    /// The title is empty.
    EmptyTitle,
    /// The id, or the device lock to copy, is not in the commitment.
    UnknownLevel,
    /// Off would leave rank 0.
    OffPinned,
    /// The active level would become rank 0.
    ActiveRank,
    /// The order is not a permutation of the stored ids.
    Incomplete,
    /// Off, the device lock, or the active level cannot be deleted.
    Kept,
    /// Two levels would share a rank.
    SharedRank,
}

impl LevelEditError {
    /// Stable token the FFI logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyId => "empty_id",
            Self::ReservedId => "reserved_id",
            Self::DuplicateId => "duplicate_id",
            Self::BadId => "bad_id",
            Self::EmptyTitle => "empty_title",
            Self::UnknownLevel => "unknown_level",
            Self::OffPinned => "off_pinned",
            Self::ActiveRank => "active_rank",
            Self::Incomplete => "incomplete",
            Self::Kept => "kept",
            Self::SharedRank => "shared_rank",
        }
    }
}

/// Default extra delay (beyond general protection's `lower_delay_minutes`) before DO removal.
/// Zero means Device Owner removal uses the active general protection settings by default.
pub const DEFAULT_DECOMMISSION_DELAY_MINUTES: i32 = 0;

/// Append one level copied from `device-lock`.
///
/// The id has to be `level-` plus 8 lowercase hex characters. The rank is one
/// above the current maximum. `active_level_id` and `pending` are left as they
/// are. `decommission_delay_minutes` follows `device-lock`, or
/// [`DEFAULT_DECOMMISSION_DELAY_MINUTES`] when that template still has 0.
///
/// # Errors
///
/// [`LevelEditError::EmptyId`], [`LevelEditError::ReservedId`],
/// [`LevelEditError::BadId`], [`LevelEditError::DuplicateId`],
/// [`LevelEditError::EmptyTitle`] when the title is blank,
/// [`LevelEditError::UnknownLevel`] when `device-lock` is missing, and
/// [`LevelEditError::SharedRank`] when the next rank is already taken.
pub fn insert_level(
    commitment: &Commitment,
    id: &str,
    title: &str,
    summary: &str,
) -> Result<Commitment, LevelEditError> {
    let id = id.trim();
    if id.is_empty() {
        return Err(LevelEditError::EmptyId);
    }
    if id == OFF || id == DEVICE_LOCK {
        return Err(LevelEditError::ReservedId);
    }
    if !custom_id(id) {
        return Err(LevelEditError::BadId);
    }
    if commitment.levels.iter().any(|level| level.id == id) {
        return Err(LevelEditError::DuplicateId);
    }
    let title = title.trim();
    if title.is_empty() {
        return Err(LevelEditError::EmptyTitle);
    }
    let template = commitment
        .levels
        .iter()
        .find(|level| level.id == DEVICE_LOCK)
        .ok_or(LevelEditError::UnknownLevel)?;
    let rank = commitment
        .levels
        .iter()
        .map(|level| level.rank)
        .max()
        .unwrap_or(0);
    let Some(rank) = rank.checked_add(1) else {
        return Err(LevelEditError::SharedRank);
    };
    if commitment.levels.iter().any(|level| level.rank == rank) {
        return Err(LevelEditError::SharedRank);
    }
    let mut next = commitment.clone();
    next.levels.push(CommitmentLevel {
        id: id.to_owned(),
        title: title.to_owned(),
        summary: summary.trim().to_owned(),
        rank,
        protections: template.protections.clone(),
        unlock: template.unlock.clone(),
        lower_delay_minutes: template.lower_delay_minutes,
        decommission_delay_minutes: if template.decommission_delay_minutes > 0 {
            template.decommission_delay_minutes
        } else {
            DEFAULT_DECOMMISSION_DELAY_MINUTES
        },
        decommission_unlock: template.decommission_unlock.clone(),
    });
    Ok(next)
}

/// Change the title and summary. Off is refused. Protections and the barrier stay.
///
/// # Errors
///
/// [`LevelEditError::OffPinned`] for `off`. [`LevelEditError::EmptyTitle`] when
/// the title is blank. [`LevelEditError::UnknownLevel`] when the id is missing.
pub fn rename_level(
    commitment: &Commitment,
    id: &str,
    title: &str,
    summary: &str,
) -> Result<Commitment, LevelEditError> {
    if id == OFF {
        return Err(LevelEditError::OffPinned);
    }
    let title = title.trim();
    if title.is_empty() {
        return Err(LevelEditError::EmptyTitle);
    }
    if !commitment.levels.iter().any(|level| level.id == id) {
        return Err(LevelEditError::UnknownLevel);
    }
    let mut next = commitment.clone();
    let Some(level) = next.levels.iter_mut().find(|level| level.id == id) else {
        return Err(LevelEditError::UnknownLevel);
    };
    title.clone_into(&mut level.title);
    summary.trim().clone_into(&mut level.summary);
    Ok(next)
}

/// Write dense ranks. `order` is every stored id, and the first one is Off.
///
/// List position is not the rank. Protections, unlock, and `active_level_id`
/// stay. A pending target that is no longer strictly below the active rank is
/// cleared. The active id stays.
///
/// # Errors
///
/// [`LevelEditError::Incomplete`] when `order` is not a permutation.
/// [`LevelEditError::DuplicateId`] when an id is repeated.
/// [`LevelEditError::UnknownLevel`] when an id is not stored.
/// [`LevelEditError::ActiveRank`] when the active level would be rank 0.
/// [`LevelEditError::OffPinned`] when Off would leave rank 0.
/// [`LevelEditError::SharedRank`] when a rank does not fit in `i32`.
pub fn reorder_levels(
    commitment: &Commitment,
    order: &[String],
) -> Result<Commitment, LevelEditError> {
    if order.len() != commitment.levels.len() || order.is_empty() {
        return Err(LevelEditError::Incomplete);
    }
    let mut seen = std::collections::BTreeSet::new();
    for id in order {
        if !seen.insert(id.as_str()) {
            return Err(LevelEditError::DuplicateId);
        }
        if !commitment.levels.iter().any(|level| level.id == *id) {
            return Err(LevelEditError::UnknownLevel);
        }
    }
    let Some(first) = order.first().map(String::as_str) else {
        return Err(LevelEditError::Incomplete);
    };
    if first != OFF && first == commitment.active_level_id {
        return Err(LevelEditError::ActiveRank);
    }
    if first != OFF {
        return Err(LevelEditError::OffPinned);
    }
    let mut next = commitment.clone();
    for (index, id) in order.iter().enumerate() {
        let rank = i32::try_from(index).map_err(|_| LevelEditError::SharedRank)?;
        let Some(level) = next.levels.iter_mut().find(|level| level.id == *id) else {
            return Err(LevelEditError::UnknownLevel);
        };
        level.rank = rank;
    }
    let pending_id = next
        .pending
        .as_ref()
        .map(|pending| pending.to_level_id.clone());
    if let Some(pending_id) = pending_id {
        let active_rank = rank_of(&next, &next.active_level_id);
        let target_rank = rank_of(&next, &pending_id);
        let still_lower = matches!(
            (active_rank, target_rank),
            (Some(active), Some(target)) if target < active
        );
        if !still_lower {
            next.pending = None;
        }
    }
    Ok(next)
}

/// Drop a custom level that is not the one that is on, then renumber.
///
/// Off, `device-lock`, and the active id are refused. If the dropped id is
/// `pending.to_level_id`, pending is cleared and the active id stays.
///
/// # Errors
///
/// [`LevelEditError::Kept`] for Off, the device lock, or the active id.
/// [`LevelEditError::UnknownLevel`] when the id is missing.
pub fn delete_level(commitment: &Commitment, id: &str) -> Result<Commitment, LevelEditError> {
    if id == OFF || id == DEVICE_LOCK || id == commitment.active_level_id {
        return Err(LevelEditError::Kept);
    }
    if !commitment.levels.iter().any(|level| level.id == id) {
        return Err(LevelEditError::UnknownLevel);
    }
    let mut next = commitment.clone();
    next.levels.retain(|level| level.id != id);
    if next
        .pending
        .as_ref()
        .is_some_and(|pending| pending.to_level_id == id)
    {
        next.pending = None;
    }
    renumber(&mut next);
    Ok(next)
}

fn custom_id(id: &str) -> bool {
    let Some(hex) = id.strip_prefix("level-") else {
        return false;
    };
    hex.len() == 8
        && hex
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn rank_of(commitment: &Commitment, id: &str) -> Option<i32> {
    commitment
        .levels
        .iter()
        .find(|level| level.id == id)
        .map(|level| level.rank)
}

fn renumber(commitment: &mut Commitment) {
    let mut positive: Vec<usize> = commitment
        .levels
        .iter()
        .enumerate()
        .filter(|(_, level)| level.id != OFF)
        .map(|(index, _)| index)
        .collect();
    positive.sort_by(|&left, &right| {
        commitment.levels[left]
            .rank
            .cmp(&commitment.levels[right].rank)
            .then(left.cmp(&right))
    });
    for (offset, index) in positive.into_iter().enumerate() {
        if let Ok(rank) = i32::try_from(offset + 1) {
            commitment.levels[index].rank = rank;
        }
    }
    if let Some(off) = commitment.levels.iter_mut().find(|level| level.id == OFF) {
        off.rank = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::{
        AndroidProtections, BarrierStack, PendingLowering, Protections,
    };

    fn protections() -> Protections {
        Protections {
            android: Some(AndroidProtections {
                freeze_installs: true,
                lock_date_time: true,
                ..AndroidProtections::default()
            }),
            ..Protections::default()
        }
    }

    fn row(id: &str, rank: i32) -> CommitmentLevel {
        CommitmentLevel {
            id: id.to_owned(),
            title: id.to_owned(),
            rank,
            lower_delay_minutes: 10,
            protections: Some(protections()),
            unlock: Some(BarrierStack {
                escalation_minutes: 4,
                ..BarrierStack::default()
            }),
            decommission_delay_minutes: 8,
            ..CommitmentLevel::default()
        }
    }

    fn sample() -> Commitment {
        Commitment {
            active_level_id: "mid".to_owned(),
            levels: vec![
                row("off", 0),
                row("device-lock", 1),
                row("loose", 2),
                row("mid", 3),
                row("high", 4),
            ],
            pending: Some(PendingLowering {
                to_level_id: "loose".to_owned(),
                requested_at_unix_ms: 10,
                eligible_at_unix_ms: 20,
            }),
            ..Commitment::default()
        }
    }

    fn order(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn ranks_unique(commitment: &Commitment) {
        let mut ranks: Vec<i32> = commitment.levels.iter().map(|level| level.rank).collect();
        let count = ranks.len();
        ranks.sort_unstable();
        ranks.dedup();
        assert_eq!(ranks.len(), count);
    }

    #[test]
    fn insert_keeps_the_active_level_and_takes_the_next_rank() {
        let commitment = sample();
        let next =
            insert_level(&commitment, "level-abcdef01", "Night", "After dark").expect("insert");
        assert_eq!(next.active_level_id, commitment.active_level_id);
        assert_eq!(next.pending, commitment.pending);
        let added = next
            .levels
            .iter()
            .find(|level| level.id == "level-abcdef01")
            .expect("added");
        assert_eq!(added.rank, 5);
        assert_eq!(added.title, "Night");
        assert_eq!(added.summary, "After dark");
        assert_eq!(added.decommission_delay_minutes, 8);
        assert_eq!(added.lower_delay_minutes, 10);
        assert_eq!(added.protections, Some(protections()));
        assert_eq!(
            added.unlock.as_ref().map(|stack| stack.escalation_minutes),
            Some(4)
        );
        ranks_unique(&next);
    }

    #[test]
    fn insert_fills_a_zero_template_delay() {
        let mut commitment = sample();
        for level in &mut commitment.levels {
            if level.id == "device-lock" {
                level.decommission_delay_minutes = 0;
            }
        }
        let next = insert_level(&commitment, "level-abcdef02", "Day", "").expect("insert");
        let added = next
            .levels
            .iter()
            .find(|level| level.id == "level-abcdef02")
            .expect("added");
        assert_eq!(
            added.decommission_delay_minutes,
            DEFAULT_DECOMMISSION_DELAY_MINUTES
        );
    }

    #[test]
    fn reorder_writes_dense_ranks_and_leaves_protections() {
        let commitment = sample();
        let next = reorder_levels(
            &commitment,
            &order(&["off", "loose", "device-lock", "mid", "high"]),
        )
        .expect("reorder");
        assert_eq!(next.active_level_id, "mid");
        assert!(next.pending.is_some());
        let ranks: Vec<(&str, i32)> = ["off", "loose", "device-lock", "mid", "high"]
            .into_iter()
            .map(|id| {
                let level = next.levels.iter().find(|level| level.id == id).expect(id);
                (id, level.rank)
            })
            .collect();
        assert_eq!(
            ranks,
            vec![
                ("off", 0),
                ("loose", 1),
                ("device-lock", 2),
                ("mid", 3),
                ("high", 4),
            ]
        );
        for before in &commitment.levels {
            let after = next
                .levels
                .iter()
                .find(|level| level.id == before.id)
                .expect("kept");
            assert_eq!(after.protections, before.protections);
            assert_eq!(after.unlock, before.unlock);
        }
        ranks_unique(&next);
    }

    #[test]
    fn reorder_clears_a_pending_target_that_is_no_longer_lower() {
        let commitment = sample();
        let next = reorder_levels(
            &commitment,
            &order(&["off", "device-lock", "mid", "high", "loose"]),
        )
        .expect("reorder");
        assert!(next.pending.is_none());
        assert_eq!(next.active_level_id, "mid");
        let loose = next
            .levels
            .iter()
            .find(|level| level.id == "loose")
            .expect("loose");
        let mid = next
            .levels
            .iter()
            .find(|level| level.id == "mid")
            .expect("mid");
        assert!(loose.rank > mid.rank);
    }

    #[test]
    fn delete_refuses_the_active_level_off_and_the_device_lock() {
        let commitment = sample();
        assert_eq!(delete_level(&commitment, "mid"), Err(LevelEditError::Kept));
        assert_eq!(delete_level(&commitment, "off"), Err(LevelEditError::Kept));
        assert_eq!(
            delete_level(&commitment, "device-lock"),
            Err(LevelEditError::Kept)
        );
    }

    #[test]
    fn delete_of_a_pending_target_clears_pending_and_stays() {
        let commitment = sample();
        let next = delete_level(&commitment, "loose").expect("delete");
        assert!(next.pending.is_none());
        assert_eq!(next.active_level_id, "mid");
        assert!(next.levels.iter().all(|level| level.id != "loose"));
        let mid = next
            .levels
            .iter()
            .find(|level| level.id == "mid")
            .expect("mid");
        assert_eq!(mid.rank, 2);
        assert_eq!(mid.protections, Some(protections()));
        let off = next
            .levels
            .iter()
            .find(|level| level.id == "off")
            .expect("off");
        assert_eq!(off.rank, 0);
        ranks_unique(&next);
    }

    #[test]
    fn two_ids_cannot_share_a_rank_and_off_cannot_leave_zero() {
        let commitment = sample();
        assert_eq!(
            reorder_levels(
                &commitment,
                &order(&["off", "off", "mid", "high", "device-lock"]),
            ),
            Err(LevelEditError::DuplicateId)
        );
        assert_eq!(
            reorder_levels(
                &commitment,
                &order(&["device-lock", "off", "loose", "mid", "high"]),
            ),
            Err(LevelEditError::OffPinned)
        );
        assert_eq!(
            reorder_levels(
                &commitment,
                &order(&["mid", "off", "loose", "device-lock", "high"]),
            ),
            Err(LevelEditError::ActiveRank)
        );
        let next = reorder_levels(
            &commitment,
            &order(&["off", "device-lock", "loose", "mid", "high"]),
        )
        .expect("reorder");
        let off = next
            .levels
            .iter()
            .find(|level| level.id == "off")
            .expect("off");
        assert_eq!(off.rank, 0);
        ranks_unique(&next);
    }
}
