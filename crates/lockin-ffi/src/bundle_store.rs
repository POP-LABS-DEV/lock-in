//! On-disk bundle edits that are not a single flow.
//!
//! Night plans live on the policy bundle. Alarm plans live beside it in
//! `policy_alarms.pb`, because [`AlarmPlans`] is not a bundle field.
//! Commitment transitions reuse [`crate::commitment`] and write the result back.

use std::path::Path;

use prost::Message;

use lockin_proto::alarm::v1::AlarmPlans;
use lockin_proto::commitment::v1::Commitment;
use lockin_proto::night::v1::NightPlan;
use lockin_proto::sync::v1::PolicyBundle;

use crate::flow_edit::{self, FlowEditError};
use crate::{CoreError, decode_error};

const ALARMS_NAME: &str = "policy_alarms.pb";

/// Encoded policy bundle from the device files directory.
///
/// A missing file is an empty bundle.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the directory cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_bundle(files_dir: String) -> Result<Vec<u8>, CoreError> {
    flow_edit::read_bundle(Path::new(&files_dir)).map_err(|err| store_error(&err))
}

/// Merges one encoded [`NightPlan`] into the bundle file and returns that bundle.
///
/// The same plan id is replaced. Compile still happens when the bundle is evaluated.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `plan` is not a night plan.
/// Returns [`CoreError::Store`] when the id is empty or the file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_night_plan(files_dir: String, plan: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let incoming =
        NightPlan::decode(plan.as_slice()).map_err(|error| decode_error("NightPlan", &error))?;
    if incoming.id.is_empty() {
        return Err(CoreError::Store {
            reason: "empty_id".to_owned(),
        });
    }
    let dir = Path::new(&files_dir);
    let mut bundle = decode_bundle(&flow_edit::read_bundle(dir).map_err(|err| store_error(&err))?)?;
    let mut found = false;
    for stored in &mut bundle.night_plans {
        if stored.id == incoming.id {
            *stored = incoming.clone();
            found = true;
            break;
        }
    }
    if !found {
        bundle.night_plans.push(incoming.clone());
    }
    bundle.revision += 1;
    let encoded = flow_edit::write_local_bundle(dir, &bundle.encode_to_vec())
        .map_err(|err| store_error(&err))?;
    crate::bundle_edit::record(dir, |edits| {
        edits.night_plans.retain(|plan| plan.id != incoming.id);
        edits.night_plans.push(incoming);
    })?;
    Ok(encoded)
}

/// Replaces `policy_alarms.pb` with `plans` and returns those bytes.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `plans` is not [`AlarmPlans`].
/// Returns [`CoreError::Store`] when the file cannot be written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_alarm_plans(files_dir: String, plans: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let decoded =
        AlarmPlans::decode(plans.as_slice()).map_err(|error| decode_error("AlarmPlans", &error))?;
    let encoded = decoded.encode_to_vec();
    let path = Path::new(&files_dir).join(ALARMS_NAME);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| CoreError::Store {
            reason: err.to_string(),
        })?;
    }
    std::fs::write(&path, &encoded).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    Ok(encoded)
}

/// Encoded [`AlarmPlans`] from `policy_alarms.pb`. A missing file is an empty list.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when the file is not alarm plans.
/// Returns [`CoreError::Store`] when the file cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_alarm_plans(files_dir: String) -> Result<Vec<u8>, CoreError> {
    let path = Path::new(&files_dir).join(ALARMS_NAME);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AlarmPlans::default().encode_to_vec());
        }
        Err(err) => {
            return Err(CoreError::Store {
                reason: err.to_string(),
            });
        }
    };
    if bytes.is_empty() {
        return Ok(AlarmPlans::default().encode_to_vec());
    }
    AlarmPlans::decode(bytes.as_slice()).map_err(|error| decode_error("AlarmPlans", &error))?;
    Ok(bytes)
}

/// Encoded [`Commitment`] currently stored on the bundle. Missing is the default.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle file cannot be read.
/// Returns [`CoreError::Decode`] when the file is not a bundle.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn read_commitment(files_dir: String) -> Result<Vec<u8>, CoreError> {
    let bundle = decode_bundle(&read_bundle(files_dir)?)?;
    Ok(bundle.commitment.unwrap_or_default().encode_to_vec())
}

/// Raises the stored commitment and writes it back. Returns the new commitment.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the file cannot be read or written.
/// Returns [`CoreError::Transition`] when the target is unknown or not higher.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn raise_stored_commitment(
    files_dir: String,
    to_level_id: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let current = read_commitment(files_dir.clone())?;
    let next = crate::commitment::raise_commitment(current, to_level_id, now_unix_ms)?;
    write_commitment(&files_dir, &next)?;
    Ok(next)
}

/// Records a pending lowering on the stored commitment. The active level stays.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the file cannot be read or written.
/// Returns [`CoreError::Transition`] when the target is unknown or not lower.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn request_stored_lower(
    files_dir: String,
    to_level_id: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    if let Some(reason) = crate::protection::blocks_generic_lower(&stored_commitment(&files_dir)?) {
        return Err(CoreError::Transition {
            reason: reason.to_owned(),
        });
    }
    let commitment = stored_commitment(&files_dir)?;
    if crate::protection::needs_trusted_secret(&commitment) {
        return Err(CoreError::Transition {
            reason: "trusted_secret_required".to_owned(),
        });
    }
    if crate::protection::needs_passphrase(&commitment) {
        return Err(CoreError::Transition {
            reason: "passphrase_required".to_owned(),
        });
    }
    let current = read_commitment(files_dir.clone())?;
    let next = crate::commitment::request_lower_commitment(current, to_level_id, now_unix_ms)?;
    write_commitment(&files_dir, &next)?;
    Ok(next)
}

/// Applies a pending lowering once `now_unix_ms` is eligible.
///
/// A second call after protection is already off returns the stored commitment.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the file cannot be read or written.
/// Returns [`CoreError::Transition`] when protection is still on and nothing is
/// pending, or the delay has not elapsed.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn complete_stored_lower(files_dir: String, now_unix_ms: i64) -> Result<Vec<u8>, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    let mut now = crate::protection::protection_instant(&commitment, &files_dir, now_unix_ms);
    let Some(pending) = commitment.pending.as_ref() else {
        // The lower already landed. A second tap is the same result.
        if !crate::flows::protection_active(Some(&commitment)) {
            return Ok(commitment.encode_to_vec());
        }
        return Err(CoreError::Transition {
            reason: "nothing_pending".to_owned(),
        });
    };
    // A zero-length lower was eligible when it was stamped. Finish it on the
    // caller's clock when the protection clock is still behind that stamp.
    if pending.eligible_at_unix_ms <= pending.requested_at_unix_ms && now_unix_ms > now {
        now = now_unix_ms;
    }
    let next = crate::commitment::complete_lower_commitment(commitment.encode_to_vec(), now)?;
    write_commitment(&files_dir, &next)?;
    Ok(next)
}

fn write_commitment(files_dir: &str, commitment: &[u8]) -> Result<(), CoreError> {
    let decoded =
        Commitment::decode(commitment).map_err(|error| decode_error("Commitment", &error))?;
    store_commitment(files_dir, decoded)
}

/// The commitment on the bundle file. Missing is the default.
pub(crate) fn stored_commitment(files_dir: &str) -> Result<Commitment, CoreError> {
    let bundle = decode_bundle(&read_bundle(files_dir.to_owned())?)?;
    Ok(bundle.commitment.unwrap_or_default())
}

/// Writes `commitment` onto the bundle file and turns the guard flows on or off to match it.
pub(crate) fn store_commitment(files_dir: &str, commitment: Commitment) -> Result<(), CoreError> {
    let dir = Path::new(files_dir);
    let mut bundle = decode_bundle(&flow_edit::read_bundle(dir).map_err(|err| store_error(&err))?)?;
    bundle.commitment = Some(commitment);
    crate::flows::sync_guard_flows(&mut bundle);
    bundle.revision += 1;
    flow_edit::write_local_bundle(dir, &bundle.encode_to_vec())
        .map(|_| ())
        .map_err(|err| store_error(&err))
}

fn decode_bundle(bytes: &[u8]) -> Result<PolicyBundle, CoreError> {
    PolicyBundle::decode(bytes).map_err(|error| decode_error("PolicyBundle", &error))
}

fn store_error(error: &FlowEditError) -> CoreError {
    CoreError::Store {
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::alarm::v1::AlarmPlan;
    use lockin_proto::commitment::v1::CommitmentLevel;

    const NOW: i64 = 1_700_000_000_000;

    fn level(id: &str, rank: i32) -> CommitmentLevel {
        CommitmentLevel {
            id: id.to_owned(),
            rank,
            lower_delay_minutes: 5,
            ..CommitmentLevel::default()
        }
    }

    #[test]
    fn night_plan_replaces_the_same_id() {
        let dir = std::env::temp_dir().join(format!("lockin-bundle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.to_str().expect("utf8").to_owned();
        let first = NightPlan {
            id: "sleep".to_owned(),
            enabled: true,
            ..NightPlan::default()
        };
        let written = apply_night_plan(path.clone(), first.encode_to_vec()).expect("write");
        let bundle = PolicyBundle::decode(written.as_slice()).expect("bundle");
        assert_eq!(bundle.night_plans.len(), 1);
        let second = NightPlan {
            id: "sleep".to_owned(),
            enabled: false,
            lights_out_minute: 22 * 60,
            ..NightPlan::default()
        };
        let replaced = apply_night_plan(path.clone(), second.encode_to_vec()).expect("replace");
        let bundle = PolicyBundle::decode(replaced.as_slice()).expect("bundle");
        assert_eq!(bundle.night_plans.len(), 1);
        assert!(!bundle.night_plans[0].enabled);
        assert_eq!(bundle.night_plans[0].lights_out_minute, 22 * 60);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_alarm_plans_reloads_the_file() {
        let dir = std::env::temp_dir().join(format!("lockin-alarms-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.to_str().expect("utf8").to_owned();
        let plans = AlarmPlans {
            plans: vec![AlarmPlan {
                id: "morning".to_owned(),
                interval_ms: 5 * 60 * 1000,
                ..AlarmPlan::default()
            }],
        };
        apply_alarm_plans(path.clone(), plans.encode_to_vec()).expect("write");
        let loaded = read_alarm_plans(path).expect("read");
        let decoded = AlarmPlans::decode(loaded.as_slice()).expect("decode");
        assert_eq!(decoded.plans.len(), 1);
        assert_eq!(decoded.plans[0].id, "morning");
        assert_eq!(decoded.plans[0].interval_ms, 5 * 60 * 1000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn alarms_round_trip_beside_the_bundle() {
        let dir = std::env::temp_dir().join(format!("lockin-alarms-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.to_str().expect("utf8").to_owned();
        let plans = AlarmPlans::default();
        let written = apply_alarm_plans(path, plans.encode_to_vec()).expect("alarms");
        assert_eq!(
            AlarmPlans::decode(written.as_slice()).expect("decode"),
            AlarmPlans::default()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stored_raise_is_what_read_commitment_returns() {
        let dir = std::env::temp_dir().join(format!("lockin-commit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.to_str().expect("utf8").to_owned();
        let commitment = Commitment {
            active_level_id: "mid".to_owned(),
            levels: vec![level("mid", 2), level("high", 3)],
            ..Commitment::default()
        };
        let bundle = PolicyBundle {
            commitment: Some(commitment),
            ..PolicyBundle::default()
        };
        flow_edit::write_bundle(Path::new(&path), &bundle.encode_to_vec()).expect("seed");
        let raised = raise_stored_commitment(path.clone(), "high".to_owned(), NOW).expect("raise");
        let decoded = Commitment::decode(raised.as_slice()).expect("commitment");
        assert_eq!(decoded.active_level_id, "high");
        let read = read_commitment(path).expect("read");
        assert_eq!(
            Commitment::decode(read.as_slice())
                .expect("read commitment")
                .active_level_id,
            "high"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tamper_log_is_empty() {
        let dir = std::env::temp_dir().join(format!("lockin-tamper-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.to_str().expect("utf8").to_owned();
        let decoded = lockin_proto::activity::v1::TamperLog::decode(
            crate::tamper_log::tamper_log(path, 0)
                .expect("log")
                .as_slice(),
        )
        .expect("decode");
        assert_eq!(decoded.records, []);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
