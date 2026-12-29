//! Device-owner removal wait.
//!
//! The request records a pending removal. It does not mean the owner is gone.
//! The clock is an argument. This module does not read one and does not do IO.

use lockin_proto::commitment::v1::{Commitment, CommitmentLevel, PendingDecommission};

const MINUTE_MS: i64 = 60_000;

/// Why a decommission step was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecommissionError {
    /// The active level is missing.
    UnknownLevel,
    /// [`complete_decommission`] was called with no pending removal.
    NothingPending,
    /// `now_unix_ms` is still before `eligible_at_unix_ms`.
    NotYetEligible,
}

impl DecommissionError {
    /// Stable token the FFI logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownLevel => "unknown_level",
            Self::NothingPending => "nothing_pending",
            Self::NotYetEligible => "not_eligible",
        }
    }
}

/// The pending removal has reached its deadline. The owner is still in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecommissionStep {
    /// Eligible to call `clearDeviceOwnerApp`. This step does not call it.
    Fire,
}

/// Record a pending removal using the active level's protection wait
/// (`lower_delay_minutes` + optional extra `decommission_delay_minutes`).
///
/// A delay of 0 is eligible at `now_unix_ms`. The returned commitment still has
/// the same active level. A second call replaces the pending record.
///
/// # Errors
///
/// [`DecommissionError::UnknownLevel`] when the active level is missing.
pub fn request_decommission(
    commitment: &Commitment,
    now_unix_ms: i64,
) -> Result<Commitment, DecommissionError> {
    let active = level(commitment, &commitment.active_level_id)?;
    let minutes = active
        .lower_delay_minutes
        .max(0)
        .saturating_add(active.decommission_delay_minutes.max(0));
    let delay_ms = i64::from(minutes).saturating_mul(MINUTE_MS);
    let mut next = commitment.clone();
    next.pending_decommission = Some(PendingDecommission {
        requested_at_unix_ms: now_unix_ms,
        eligible_at_unix_ms: now_unix_ms.saturating_add(delay_ms),
    });
    Ok(next)
}

/// Drop a pending removal. The active level stays.
#[must_use]
pub fn cancel_decommission(commitment: &Commitment) -> Commitment {
    let mut next = commitment.clone();
    next.pending_decommission = None;
    next
}

/// Say whether the pending removal may fire.
///
/// # Errors
///
/// [`DecommissionError::NothingPending`] when no removal is waiting.
/// [`DecommissionError::NotYetEligible`] when `now_unix_ms` is still before
/// `eligible_at_unix_ms`.
pub fn complete_decommission(
    commitment: &Commitment,
    now_unix_ms: i64,
) -> Result<DecommissionStep, DecommissionError> {
    let Some(pending) = commitment.pending_decommission.as_ref() else {
        return Err(DecommissionError::NothingPending);
    };
    if now_unix_ms < pending.eligible_at_unix_ms {
        return Err(DecommissionError::NotYetEligible);
    }
    Ok(DecommissionStep::Fire)
}

fn level<'a>(
    commitment: &'a Commitment,
    id: &str,
) -> Result<&'a CommitmentLevel, DecommissionError> {
    if id.is_empty() {
        return Err(DecommissionError::UnknownLevel);
    }
    commitment
        .levels
        .iter()
        .find(|candidate| candidate.id == id)
        .ok_or(DecommissionError::UnknownLevel)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000_000;

    fn level_of(id: &str, rank: i32, decommission_delay_minutes: i32) -> CommitmentLevel {
        CommitmentLevel {
            id: id.to_owned(),
            rank,
            decommission_delay_minutes,
            ..CommitmentLevel::default()
        }
    }

    fn locked(minutes: i32) -> Commitment {
        Commitment {
            active_level_id: "device-lock".to_owned(),
            levels: vec![level_of("off", 0, 0), level_of("device-lock", 1, minutes)],
            ..Commitment::default()
        }
    }

    #[test]
    fn a_sixty_minute_level_fires_at_the_deadline() {
        let pending = request_decommission(&locked(60), NOW).expect("request");
        let eligible = pending
            .pending_decommission
            .as_ref()
            .expect("pending")
            .eligible_at_unix_ms;
        assert_eq!(eligible, NOW + 60 * MINUTE_MS);
        assert_eq!(
            complete_decommission(&pending, eligible - 1),
            Err(DecommissionError::NotYetEligible)
        );
        assert_eq!(
            complete_decommission(&pending, eligible).expect("deadline"),
            DecommissionStep::Fire
        );
    }

    #[test]
    fn cancel_leaves_no_pending_record() {
        let pending = request_decommission(&locked(60), NOW).expect("request");
        let cleared = cancel_decommission(&pending);
        assert!(cleared.pending_decommission.is_none());
        assert_eq!(cleared.active_level_id, "device-lock");
        assert_eq!(
            complete_decommission(&cleared, NOW + 60 * MINUTE_MS),
            Err(DecommissionError::NothingPending)
        );
    }

    #[test]
    fn a_second_request_replaces_the_first() {
        let first = request_decommission(&locked(60), NOW).expect("first");
        let second = request_decommission(&first, NOW + 5_000).expect("second");
        let pending = second.pending_decommission.expect("replaced");
        assert_eq!(pending.requested_at_unix_ms, NOW + 5_000);
        assert_eq!(pending.eligible_at_unix_ms, NOW + 5_000 + 60 * MINUTE_MS);
    }

    #[test]
    fn a_zero_delay_is_eligible_at_the_request_and_is_not_already_removed() {
        let pending = request_decommission(&locked(0), NOW).expect("request");
        assert_eq!(pending.active_level_id, "device-lock");
        let record = pending.pending_decommission.expect("still pending");
        assert_eq!(record.requested_at_unix_ms, NOW);
        assert_eq!(record.eligible_at_unix_ms, NOW);
        assert_eq!(
            complete_decommission(&pending, NOW).expect("eligible"),
            DecommissionStep::Fire
        );
    }

    #[test]
    fn decommission_wait_adds_general_lower_delay_and_extra_decommission_delay() {
        let mut base = locked(15);
        base.levels[1].lower_delay_minutes = 60;
        let pending = request_decommission(&base, NOW).expect("request");
        assert_eq!(
            pending
                .pending_decommission
                .expect("pending")
                .eligible_at_unix_ms,
            NOW + 75 * MINUTE_MS
        );
    }
}
