//! Commitment rank transitions.
//!
//! Raising is instant. Lowering records a pending target and leaves the active
//! level in place until [`complete_lower`]. The clock is an argument. This
//! module does not read one and does not do IO.

use lockin_proto::commitment::v1::{
    BarrierStack, Commitment, CommitmentLevel, PendingLowering, unlock_path,
};

const MINUTE_MS: i64 = 60_000;

/// Why a commitment transition was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitmentError {
    /// `to_level_id` or the active level is not in the commitment.
    UnknownLevel,
    /// The target rank is not strictly greater than the active rank.
    NotHigher,
    /// The target rank is not strictly less than the active rank.
    NotLower,
    /// [`complete_lower`] was called with no pending lowering.
    NothingPending,
    /// `now_unix_ms` is still before `eligible_at_unix_ms`.
    NotYetEligible,
    /// A route contains a wait and `lower_delay_minutes` is not 0.
    StackedDelay,
}

impl CommitmentError {
    /// Stable token the FFI and the harness log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownLevel => "unknown_level",
            Self::NotHigher => "not_higher",
            Self::NotLower => "not_lower",
            Self::NothingPending => "nothing_pending",
            Self::NotYetEligible => "not_eligible",
            Self::StackedDelay => "stacked_delay",
        }
    }
}

/// Switch to a strictly higher level and drop any pending lowering or scheduled turn-on.
///
/// # Errors
///
/// [`CommitmentError::UnknownLevel`] when `to_level_id` or the active level is
/// missing. [`CommitmentError::NotHigher`] when the target rank is not strictly
/// greater than the active rank.
pub fn raise(
    commitment: &Commitment,
    to_level_id: &str,
    now_unix_ms: i64,
) -> Result<Commitment, CommitmentError> {
    // Raising does not consult the clock. The argument keeps the three calls aligned.
    let _ = now_unix_ms;
    let active = level(commitment, &commitment.active_level_id)?;
    let target = level(commitment, to_level_id)?;
    if target.rank <= active.rank {
        return Err(CommitmentError::NotHigher);
    }
    let mut next = commitment.clone();
    to_level_id.clone_into(&mut next.active_level_id);
    next.pending = None;
    next.pending_activation = None;
    Ok(next)
}

/// Record a strictly lower target. The active level stays until [`complete_lower`].
///
/// `eligible_at_unix_ms` is `now_unix_ms` plus the active level's
/// `lower_delay_minutes` times `60_000`. A delay of 0 is eligible at `now_unix_ms`.
/// A second call replaces the pending lowering.
///
/// # Errors
///
/// [`CommitmentError::UnknownLevel`] when `to_level_id` or the active level is
/// missing. [`CommitmentError::NotLower`] when the target rank is not strictly
/// less than the active rank.
pub fn request_lower(
    commitment: &Commitment,
    to_level_id: &str,
    now_unix_ms: i64,
) -> Result<Commitment, CommitmentError> {
    request_lower_after(commitment, to_level_id, now_unix_ms, None)
}

/// Same as [`request_lower`], with an explicit delay.
///
/// `None` uses the active level's `lower_delay_minutes`. `Some` stamps that many
/// minutes and leaves the stored level delay where it was.
///
/// # Errors
///
/// Same as [`request_lower`].
pub fn request_lower_after(
    commitment: &Commitment,
    to_level_id: &str,
    now_unix_ms: i64,
    delay_minutes: Option<i32>,
) -> Result<Commitment, CommitmentError> {
    let active = level(commitment, &commitment.active_level_id)?;
    let target = level(commitment, to_level_id)?;
    if target.rank >= active.rank {
        return Err(CommitmentError::NotLower);
    }
    let minutes = delay_minutes.unwrap_or(active.lower_delay_minutes).max(0);
    let delay_ms = i64::from(minutes).saturating_mul(MINUTE_MS);
    let mut next = commitment.clone();
    next.pending = Some(PendingLowering {
        to_level_id: to_level_id.to_owned(),
        requested_at_unix_ms: now_unix_ms,
        eligible_at_unix_ms: now_unix_ms.saturating_add(delay_ms),
    });
    Ok(next)
}

/// Refuse a route wait stored beside a nonzero level delay.
///
/// Empty routes are unchanged. A route with no wait does not trip this.
///
/// # Errors
///
/// [`CommitmentError::StackedDelay`] when some route step is a wait and
/// `lower_delay_minutes` is not 0.
pub fn stacked_route_delay(
    stack: &BarrierStack,
    lower_delay_minutes: i32,
) -> Result<(), CommitmentError> {
    if lower_delay_minutes == 0 || stack.routes.is_empty() {
        return Ok(());
    }
    let wait = stack.routes.iter().any(|route| {
        route
            .steps
            .iter()
            .any(|step| matches!(step.kind, Some(unlock_path::Kind::Wait(_))))
    });
    if wait {
        return Err(CommitmentError::StackedDelay);
    }
    Ok(())
}

/// Apply the pending lowering once `now_unix_ms` has reached `eligible_at_unix_ms`.
///
/// Passing the clock is not enough. The caller is the stand-in for the unlock stack.
///
/// # Errors
///
/// [`CommitmentError::NothingPending`] when no lowering is waiting.
/// [`CommitmentError::NotYetEligible`] when `now_unix_ms` is still before
/// `eligible_at_unix_ms`.
pub fn complete_lower(
    commitment: &Commitment,
    now_unix_ms: i64,
) -> Result<Commitment, CommitmentError> {
    let Some(pending) = commitment.pending.as_ref() else {
        return Err(CommitmentError::NothingPending);
    };
    if now_unix_ms < pending.eligible_at_unix_ms {
        return Err(CommitmentError::NotYetEligible);
    }
    let mut next = commitment.clone();
    next.active_level_id.clone_from(&pending.to_level_id);
    next.pending = None;
    Ok(next)
}

fn level<'a>(commitment: &'a Commitment, id: &str) -> Result<&'a CommitmentLevel, CommitmentError> {
    if id.is_empty() {
        return Err(CommitmentError::UnknownLevel);
    }
    commitment
        .levels
        .iter()
        .find(|candidate| candidate.id == id)
        .ok_or(CommitmentError::UnknownLevel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::{UnlockPath, UnlockRoute, WaitPath};

    const NOW: i64 = 1_700_000_000_000;

    fn level_of(id: &str, rank: i32, lower_delay_minutes: i32) -> CommitmentLevel {
        CommitmentLevel {
            id: id.to_owned(),
            rank,
            lower_delay_minutes,
            ..CommitmentLevel::default()
        }
    }

    fn sample() -> Commitment {
        Commitment {
            active_level_id: "mid".to_owned(),
            levels: vec![
                level_of("loose", 1, 1),
                level_of("mid", 2, 5),
                level_of("high", 3, 10),
            ],
            ..Commitment::default()
        }
    }

    fn at_high() -> Commitment {
        let mut commitment = sample();
        commitment.active_level_id = "high".to_owned();
        commitment
    }

    #[test]
    fn raise_to_a_higher_level_clears_a_pending_lower() {
        let waiting = request_lower(&sample(), "loose", NOW).expect("lower");
        assert!(waiting.pending.is_some());

        let raised = raise(&waiting, "high", NOW).expect("raise");

        assert_eq!(raised.active_level_id, "high");
        assert!(raised.pending.is_none());
        assert!(waiting.pending.is_some());
    }

    #[test]
    fn request_lower_keeps_the_active_level_until_eligible() {
        let waiting = request_lower(&sample(), "loose", NOW).expect("lower");
        let pending = waiting.pending.expect("pending");

        assert_eq!(waiting.active_level_id, "mid");
        assert_eq!(pending.to_level_id, "loose");
        assert_eq!(pending.requested_at_unix_ms, NOW);
        assert_eq!(pending.eligible_at_unix_ms, NOW + 5 * 60_000);
    }

    #[test]
    fn complete_lower_fails_before_eligible_and_succeeds_at_eligible() {
        let waiting = request_lower(&at_high(), "mid", NOW).expect("lower");
        let eligible = NOW + 10 * 60_000;
        assert_eq!(
            waiting
                .pending
                .as_ref()
                .expect("pending")
                .eligible_at_unix_ms,
            eligible,
        );

        assert_eq!(
            complete_lower(&waiting, eligible - 1),
            Err(CommitmentError::NotYetEligible),
        );
        assert_eq!(waiting.active_level_id, "high");
        assert!(waiting.pending.is_some());

        let lowered = complete_lower(&waiting, eligible).expect("eligible");
        assert_eq!(lowered.active_level_id, "mid");
        assert!(lowered.pending.is_none());
    }

    #[test]
    fn a_zero_delay_is_eligible_now_and_does_not_change_the_active_level() {
        let commitment = Commitment {
            active_level_id: "high".to_owned(),
            levels: vec![level_of("low", 1, 99), level_of("high", 2, 0)],
            ..Commitment::default()
        };
        let waiting = request_lower(&commitment, "low", NOW).expect("lower");
        let pending = waiting.pending.as_ref().expect("pending");

        assert_eq!(waiting.active_level_id, "high");
        assert_eq!(pending.eligible_at_unix_ms, NOW);

        assert_eq!(
            complete_lower(&waiting, NOW - 1),
            Err(CommitmentError::NotYetEligible),
        );
        let lowered = complete_lower(&waiting, NOW).expect("eligible at now");
        assert_eq!(lowered.active_level_id, "low");
        assert!(lowered.pending.is_none());
    }

    #[test]
    fn a_second_lower_request_replaces_the_pending_one() {
        let first = request_lower(&at_high(), "loose", NOW).expect("first");
        let second = request_lower(&first, "mid", NOW + 5_000).expect("second");
        let pending = second.pending.expect("pending");

        assert_eq!(second.active_level_id, "high");
        assert_eq!(pending.to_level_id, "mid");
        assert_eq!(pending.requested_at_unix_ms, NOW + 5_000);
        assert_eq!(pending.eligible_at_unix_ms, NOW + 5_000 + 10 * 60_000);
    }

    #[test]
    fn unknown_or_not_strictly_ordered_ranks_are_refused() {
        let commitment = sample();
        assert_eq!(
            raise(&commitment, "missing", NOW),
            Err(CommitmentError::UnknownLevel),
        );
        assert_eq!(
            raise(&commitment, "loose", NOW),
            Err(CommitmentError::NotHigher),
        );
        assert_eq!(
            raise(&commitment, "mid", NOW),
            Err(CommitmentError::NotHigher),
        );
        assert_eq!(
            request_lower(&commitment, "missing", NOW),
            Err(CommitmentError::UnknownLevel),
        );
        assert_eq!(
            request_lower(&commitment, "high", NOW),
            Err(CommitmentError::NotLower),
        );

        let mut broken = commitment;
        broken.active_level_id = "gone".to_owned();
        assert_eq!(
            raise(&broken, "high", NOW),
            Err(CommitmentError::UnknownLevel),
        );
    }

    #[test]
    fn complete_lower_without_a_pending_lowering_is_an_error() {
        assert_eq!(
            complete_lower(&sample(), NOW),
            Err(CommitmentError::NothingPending),
        );
    }

    #[test]
    fn a_15_minute_route_wait_is_one_millisecond_early_then_eligible() {
        let commitment = Commitment {
            active_level_id: "high".to_owned(),
            levels: vec![level_of("low", 1, 0), level_of("high", 2, 60)],
            ..Commitment::default()
        };
        let waiting = request_lower_after(&commitment, "low", NOW, Some(15)).expect("stamp");
        let pending = waiting.pending.as_ref().expect("pending");
        let eligible = NOW + 15 * 60_000;

        assert_eq!(pending.eligible_at_unix_ms, eligible);
        assert_eq!(
            waiting
                .levels
                .iter()
                .find(|item| item.id == "high")
                .expect("level")
                .lower_delay_minutes,
            60,
        );
        assert_eq!(
            complete_lower(&waiting, eligible - 1),
            Err(CommitmentError::NotYetEligible),
        );
        let lowered = complete_lower(&waiting, eligible).expect("eligible");
        assert_eq!(lowered.active_level_id, "low");
        assert!(lowered.pending.is_none());
    }

    #[test]
    fn setup_wait_chips_stamp_their_minutes() {
        for minutes in [0, 5, 15, 30, 60, 120, 240, 720, 1440] {
            let commitment = Commitment {
                active_level_id: "high".to_owned(),
                levels: vec![level_of("low", 1, 0), level_of("high", 2, minutes)],
                ..Commitment::default()
            };
            let waiting = request_lower(&commitment, "low", NOW).expect("lower");
            let pending = waiting.pending.expect("pending");
            assert_eq!(
                pending.eligible_at_unix_ms,
                NOW + i64::from(minutes) * 60_000
            );
            assert_eq!(
                waiting
                    .levels
                    .iter()
                    .find(|item| item.id == "high")
                    .expect("level")
                    .lower_delay_minutes,
                minutes,
            );
        }
    }

    #[test]
    fn a_route_wait_with_a_nonzero_level_delay_is_refused() {
        let stack = BarrierStack {
            routes: vec![UnlockRoute {
                id: "wait".to_owned(),
                steps: vec![UnlockPath {
                    id: "wait".to_owned(),
                    kind: Some(unlock_path::Kind::Wait(WaitPath { minutes: 15 })),
                }],
            }],
            ..BarrierStack::default()
        };
        assert_eq!(
            stacked_route_delay(&stack, 15),
            Err(CommitmentError::StackedDelay),
        );
        assert_eq!(stacked_route_delay(&stack, 0), Ok(()));
        assert_eq!(stacked_route_delay(&BarrierStack::default(), 15), Ok(()),);
    }
}
