//! Byte exports of the commitment rank transitions.

use prost::Message;

use lockin_policy::{CommitmentError, complete_lower, raise, request_lower};
use lockin_proto::commitment::v1::Commitment;

use crate::{CoreError, decode_error};

/// Encoded [`Commitment`] after an instant raise to a strictly higher level.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `commitment` is not valid protobuf.
/// Returns [`CoreError::Transition`] when the target is unknown or not higher.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn raise_commitment(
    commitment: Vec<u8>,
    to_level_id: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let decoded = decode_commitment(&commitment)?;
    raise(&decoded, &to_level_id, now_unix_ms)
        .map(|next| next.encode_to_vec())
        .map_err(transition_error)
}

/// Encoded [`Commitment`] with a pending lowering. The active level is unchanged.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `commitment` is not valid protobuf.
/// Returns [`CoreError::Transition`] when the target is unknown or not lower.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn request_lower_commitment(
    commitment: Vec<u8>,
    to_level_id: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let decoded = decode_commitment(&commitment)?;
    request_lower(&decoded, &to_level_id, now_unix_ms)
        .map(|next| next.encode_to_vec())
        .map_err(transition_error)
}

/// Encoded [`Commitment`] after the pending lowering is applied.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `commitment` is not valid protobuf.
/// Returns [`CoreError::Transition`] when nothing is pending or `now_unix_ms`
/// is still before `eligible_at_unix_ms`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn complete_lower_commitment(
    commitment: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let decoded = decode_commitment(&commitment)?;
    complete_lower(&decoded, now_unix_ms)
        .map(|next| next.encode_to_vec())
        .map_err(transition_error)
}

fn decode_commitment(bytes: &[u8]) -> Result<Commitment, CoreError> {
    Commitment::decode(bytes).map_err(|error| decode_error("Commitment", &error))
}

fn transition_error(error: CommitmentError) -> CoreError {
    CoreError::Transition {
        reason: error.as_str().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::CommitmentLevel;

    const NOW: i64 = 1_700_000_000_000;

    fn level(id: &str, rank: i32, lower_delay_minutes: i32) -> CommitmentLevel {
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
                level("loose", 1, 1),
                level("mid", 2, 5),
                level("high", 3, 10),
            ],
            ..Commitment::default()
        }
    }

    fn decode_ok(bytes: &[u8]) -> Commitment {
        Commitment::decode(bytes).expect("commitment bytes")
    }

    #[test]
    fn bytes_round_trip_the_three_transitions() {
        let encoded = sample().encode_to_vec();
        let waiting = request_lower_commitment(encoded, "loose".to_owned(), NOW).expect("lower");
        let waiting_commitment = decode_ok(&waiting);
        assert_eq!(waiting_commitment.active_level_id, "mid");
        assert_eq!(
            waiting_commitment
                .pending
                .expect("pending")
                .eligible_at_unix_ms,
            NOW + 5 * 60_000,
        );

        let raised = raise_commitment(waiting, "high".to_owned(), NOW).expect("raise");
        let raised_commitment = decode_ok(&raised);
        assert_eq!(raised_commitment.active_level_id, "high");
        assert!(raised_commitment.pending.is_none());

        let again = request_lower_commitment(raised, "mid".to_owned(), NOW).expect("lower again");
        let eligible = NOW + 10 * 60_000;
        assert!(matches!(
            complete_lower_commitment(again.clone(), eligible - 1),
            Err(CoreError::Transition { reason }) if reason == "not_eligible",
        ));
        let lowered = complete_lower_commitment(again, eligible).expect("complete");
        let lowered_commitment = decode_ok(&lowered);
        assert_eq!(lowered_commitment.active_level_id, "mid");
        assert!(lowered_commitment.pending.is_none());
    }

    #[test]
    fn garbage_commitment_bytes_are_rejected() {
        assert!(matches!(
            raise_commitment(vec![0xff, 0xff], "high".to_owned(), NOW),
            Err(CoreError::Decode { kind, .. }) if kind == "Commitment"
        ));
    }
}
