//! A one-time turn-on. The unlock is hashed now. The level stays off until the time.

use lockin_policy::raise;
use lockin_proto::commitment::v1::{Commitment, PendingActivation};
use prost::Message;

use crate::CoreError;
use crate::bundle_store::{store_commitment, stored_commitment};
use crate::protection::{device_shaped, refused};
use crate::protection_routes::materialize;
use crate::startup::DEMO_LEVEL_ID;

/// The commitment after a schedule call, and whether this call raised protection.
#[derive(uniffi::Record)]
pub struct ScheduledProtection {
    pub commitment: Vec<u8>,
    pub raised: bool,
}

/// Stores a turn-on for `activate_at_unix_ms` without raising the level.
///
/// `plan` is a [`ProtectionUnlockPlan`](lockin_proto::commitment::v1::ProtectionUnlockPlan).
/// Passphrase and trusted text are hashed and dropped. A time that is not after
/// `now_unix_ms` is refused.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on`, `not_future`, `decode`,
/// `no_barrier`, or the same plan refusals as turn-on.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn schedule_protection(
    files_dir: String,
    plan: Vec<u8>,
    activate_at_unix_ms: i64,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let mut commitment = device_shaped(stored_commitment(&files_dir)?);
    if crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_on"));
    }
    if activate_at_unix_ms <= now_unix_ms {
        return Err(refused("not_future"));
    }
    let decoded = lockin_proto::commitment::v1::ProtectionUnlockPlan::decode(plan.as_slice())
        .map_err(|_| refused("decode"))?;
    let delay = decoded
        .lower_delay_minutes
        .clamp(0, crate::protection::MAX_DELAY_MINUTES);
    let unlock = materialize(&decoded)?;
    if unlock.routes.is_empty() && delay == 0 {
        return Err(refused("no_barrier"));
    }
    commitment.pending_activation = Some(PendingActivation {
        activate_at_unix_ms,
        unlock: Some(unlock),
        lower_delay_minutes: delay,
        updated_at_unix_ms: now_unix_ms,
    });
    store_commitment(&files_dir, commitment.clone())?;
    Ok(commitment.encode_to_vec())
}

/// Moves the stored time. The hashed unlock stays.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on`, `nothing_pending`, or `not_future`.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn reschedule_protection(
    files_dir: String,
    activate_at_unix_ms: i64,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let mut commitment = device_shaped(stored_commitment(&files_dir)?);
    if crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_on"));
    }
    if activate_at_unix_ms <= now_unix_ms {
        return Err(refused("not_future"));
    }
    let Some(pending) = commitment.pending_activation.as_mut() else {
        return Err(refused("nothing_pending"));
    };
    if pending.activate_at_unix_ms <= 0 {
        return Err(refused("nothing_pending"));
    }
    pending.activate_at_unix_ms = activate_at_unix_ms;
    pending.updated_at_unix_ms = now_unix_ms;
    store_commitment(&files_dir, commitment.clone())?;
    Ok(commitment.encode_to_vec())
}

/// Clears a waiting turn-on. A later sync of this write beats an older schedule.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on`.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn cancel_scheduled_protection(
    files_dir: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let mut commitment = device_shaped(stored_commitment(&files_dir)?);
    if crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_on"));
    }
    commitment.pending_activation = Some(PendingActivation {
        activate_at_unix_ms: 0,
        unlock: None,
        lower_delay_minutes: 0,
        updated_at_unix_ms: now_unix_ms,
    });
    store_commitment(&files_dir, commitment.clone())?;
    Ok(commitment.encode_to_vec())
}

/// Raises the device lock once `now_unix_ms` has reached the stored time.
///
/// Before that time the file is left as it is. When protection is already on, a
/// leftover schedule is cleared and this does not raise again.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] when the raise is refused.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_scheduled_protection(
    files_dir: String,
    now_unix_ms: i64,
) -> Result<ScheduledProtection, CoreError> {
    let mut commitment = device_shaped(stored_commitment(&files_dir)?);
    if crate::flows::protection_active(Some(&commitment)) {
        if commitment.pending_activation.is_some() {
            commitment.pending_activation = None;
            store_commitment(&files_dir, commitment.clone())?;
        }
        return Ok(done(&commitment, false));
    }
    let Some(pending) = commitment.pending_activation.clone() else {
        return Ok(done(&commitment, false));
    };
    if pending.activate_at_unix_ms <= 0 || now_unix_ms < pending.activate_at_unix_ms {
        return Ok(done(&commitment, false));
    }
    for level in &mut commitment.levels {
        if level.id == DEMO_LEVEL_ID {
            level.unlock.clone_from(&pending.unlock);
            level.lower_delay_minutes = pending.lower_delay_minutes;
        }
    }
    let raised =
        raise(&commitment, DEMO_LEVEL_ID, now_unix_ms).map_err(|error| refused(error.as_str()))?;
    crate::typed_challenge::clear_typed_challenge(&files_dir);
    store_commitment(&files_dir, raised.clone())?;
    Ok(done(&raised, true))
}

fn done(commitment: &Commitment, raised: bool) -> ScheduledProtection {
    ScheduledProtection {
        commitment: commitment.encode_to_vec(),
        raised,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::{
        BarrierStack, PasswordPath, ProtectionUnlockPlan, SecretPlain, UnlockPath, UnlockRoute,
        unlock_path,
    };
    use lockin_proto::sync::v1::PolicyBundle;

    const NOW: i64 = 1_700_000_000_000;
    const LATER: i64 = NOW + 3_600_000;

    fn seeded(name: &str) -> String {
        let dir =
            std::env::temp_dir().join(format!("lockin-schedule-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.to_str().expect("utf8").to_owned();
        let bundle = crate::startup::device_startup_bundle(
            path.clone(),
            "Google".to_owned(),
            "Pixel 9".to_owned(),
            "com.android.settings".to_owned(),
            1,
        )
        .expect("startup");
        crate::flow_edit::write_bundle(std::path::Path::new(&path), &bundle).expect("seed");
        path
    }

    fn plan() -> Vec<u8> {
        ProtectionUnlockPlan {
            lower_delay_minutes: 15,
            stack: Some(BarrierStack {
                routes: vec![UnlockRoute {
                    id: "way-1".to_owned(),
                    steps: vec![UnlockPath {
                        id: "way-1.passphrase".to_owned(),
                        kind: Some(unlock_path::Kind::Password(PasswordPath::default())),
                    }],
                }],
                ..BarrierStack::default()
            }),
            secrets: vec![SecretPlain {
                path_id: "way-1.passphrase".to_owned(),
                text: "correct horse".to_owned(),
            }],
        }
        .encode_to_vec()
    }

    fn commitment(bytes: &[u8]) -> Commitment {
        Commitment::decode(bytes).expect("commitment")
    }

    fn stored(path: &str) -> Commitment {
        let bytes = crate::flow_edit::read_bundle(std::path::Path::new(path)).expect("read");
        PolicyBundle::decode(bytes.as_slice())
            .expect("bundle")
            .commitment
            .unwrap_or_default()
    }

    fn password_hash(stack: &BarrierStack) -> Vec<u8> {
        let step = &stack.routes[0].steps[0];
        match &step.kind {
            Some(unlock_path::Kind::Password(password)) => password.hash.clone(),
            other => panic!("password step, got {other:?}"),
        }
    }

    #[test]
    fn schedule_stores_the_unlock_and_leaves_protection_off() {
        let path = seeded("off");
        let saved = schedule_protection(path.clone(), plan(), LATER, NOW).expect("schedule");
        let commitment = commitment(&saved);
        assert_eq!(commitment.active_level_id, crate::startup::OFF_LEVEL_ID);
        let pending = commitment.pending_activation.expect("pending");
        assert_eq!(pending.activate_at_unix_ms, LATER);
        assert_eq!(pending.lower_delay_minutes, 15);
        let hash = password_hash(pending.unlock.as_ref().expect("unlock"));
        assert_eq!(hash.len(), 32);
        assert_ne!(hash, b"correct horse".to_vec());
        let level = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("level");
        assert!(level.unlock.is_none());
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn apply_before_the_time_does_not_raise() {
        let path = seeded("early");
        schedule_protection(path.clone(), plan(), LATER, NOW).expect("schedule");
        let before = stored(&path);
        let outcome = apply_scheduled_protection(path.clone(), LATER - 1).expect("apply");
        assert!(!outcome.raised);
        assert_eq!(stored(&path).active_level_id, before.active_level_id);
        assert_eq!(
            stored(&path)
                .pending_activation
                .expect("still")
                .activate_at_unix_ms,
            LATER
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn apply_at_the_time_raises_and_clears_the_schedule() {
        let path = seeded("due");
        schedule_protection(path.clone(), plan(), LATER, NOW).expect("schedule");
        let outcome = apply_scheduled_protection(path.clone(), LATER).expect("apply");
        assert!(outcome.raised);
        let commitment = commitment(&outcome.commitment);
        assert_eq!(commitment.active_level_id, DEMO_LEVEL_ID);
        assert!(commitment.pending_activation.is_none());
        let level = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("level");
        assert_eq!(level.lower_delay_minutes, 15);
        assert_eq!(
            password_hash(level.unlock.as_ref().expect("unlock")).len(),
            32
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn cancel_and_reschedule() {
        let path = seeded("move");
        schedule_protection(path.clone(), plan(), LATER, NOW).expect("schedule");
        let moved = reschedule_protection(path.clone(), LATER + 60_000, NOW).expect("move");
        let pending = commitment(&moved).pending_activation.expect("pending");
        assert_eq!(pending.activate_at_unix_ms, LATER + 60_000);
        assert_eq!(
            password_hash(pending.unlock.as_ref().expect("unlock")).len(),
            32
        );
        let cancelled = cancel_scheduled_protection(path.clone(), NOW + 1).expect("cancel");
        let tomb = commitment(&cancelled).pending_activation.expect("tomb");
        assert_eq!(tomb.activate_at_unix_ms, 0);
        assert!(tomb.unlock.is_none());
        assert!(
            reschedule_protection(path.clone(), LATER, NOW + 2)
                .unwrap_err()
                .to_string()
                .contains("nothing_pending")
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_past_time_and_an_active_level_are_refused() {
        let path = seeded("refuse");
        let past = schedule_protection(path.clone(), plan(), NOW, NOW).unwrap_err();
        assert!(past.to_string().contains("not_future"));
        schedule_protection(path.clone(), plan(), LATER, NOW).expect("schedule");
        crate::protection::turn_on_protection(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            false,
            5,
            NOW,
            String::new(),
            0,
            -1,
            0,
            0,
            -1,
            0,
            0,
            0,
        )
        .expect("on");
        assert!(stored(&path).pending_activation.is_none());
        let again = schedule_protection(path.clone(), plan(), LATER, NOW).unwrap_err();
        assert!(again.to_string().contains("already_on"));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn apply_when_already_on_clears_a_leftover_schedule() {
        let path = seeded("leftover");
        schedule_protection(path.clone(), plan(), LATER, NOW).expect("schedule");
        let mut commitment = stored(&path);
        commitment.active_level_id = DEMO_LEVEL_ID.to_owned();
        store_commitment(&path, commitment).expect("store");
        let outcome = apply_scheduled_protection(path.clone(), LATER).expect("apply");
        assert!(!outcome.raised);
        assert!(stored(&path).pending_activation.is_none());
        assert_eq!(stored(&path).active_level_id, DEMO_LEVEL_ID);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_empty_plan_with_no_wait_is_refused() {
        let path = seeded("empty");
        let empty = ProtectionUnlockPlan::default().encode_to_vec();
        let err = schedule_protection(path.clone(), empty, LATER, NOW).unwrap_err();
        assert!(err.to_string().contains("no_barrier"));
        let _ = std::fs::remove_dir_all(&path);
    }
}
