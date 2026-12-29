//! Synced App Overwrite Protection toggle (`Protections.protect_app_overwrite`).
//!
//! Turning it on writes immediately with no barrier. Turning it off while Device
//! Protection is active queues a `PendingEdit` gated by the active level's barrier.
//! When Device Protection is off, turning it on or off writes immediately (and mirrors
//! onto `device-lock` so turning protection on preserves the toggle).

use std::path::Path;

use prost::Message;

use lockin_proto::commitment::v1::{Commitment, Protections};
use lockin_proto::sync::v1::PolicyBundle;

use crate::{CoreError, decode_error, flow_edit};

const OFF_LEVEL: &str = "off";
const DEVICE_LOCK_LEVEL: &str = "device-lock";

/// Returns whether `protect_app_overwrite` is active on the current commitment level.
#[must_use]
pub fn protect_app_overwrite_active(commitment: Option<&Commitment>) -> bool {
    let Some(commitment) = commitment else {
        return false;
    };
    let level_id = active_id(commitment);
    protect_of(commitment, &level_id)
}

/// Writes `protect_app_overwrite` on the active commitment level and returns the bundle.
///
/// Turning it on writes immediately. Turning it off while Device Protection is active
/// queues a pending edit gated by the active level's barrier and returns
/// `CoreError::Transition` with `EDIT_CHALLENGE`.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `EDIT_CHALLENGE` when loosening under active protection.
/// Returns [`CoreError::Store`] when the bundle cannot be read or persisted.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_protect_app_overwrite(
    files_dir: String,
    protect: bool,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let dir = Path::new(&files_dir);
    let mut bundle = read_bundle(dir)?;
    let commitment = bundle
        .commitment
        .get_or_insert_with(crate::startup::device_commitment);
    let level_id = active_id(commitment);
    let currently = protect_of(commitment, &level_id);

    if currently && !protect && crate::flows::protection_active(Some(commitment)) {
        let draft = lockin_policy::pending_app_overwrite_off(&level_id);
        let edit = crate::edit::queue_one(dir, draft, now_unix_ms)?;
        return Err(crate::edit::edit_challenge(&edit));
    }

    set_protect(commitment, &level_id, protect);
    let commitment = commitment.clone();
    crate::bundle_store::store_commitment(&files_dir, commitment)?;
    read_bundle(dir).map(|b| b.encode_to_vec())
}

fn active_id(commitment: &Commitment) -> String {
    if commitment
        .levels
        .iter()
        .any(|level| !level.id.is_empty() && level.id == commitment.active_level_id)
    {
        return commitment.active_level_id.clone();
    }
    commitment
        .levels
        .iter()
        .find(|level| !level.id.is_empty())
        .map(|level| level.id.clone())
        .unwrap_or_default()
}

fn protect_of(commitment: &Commitment, level_id: &str) -> bool {
    commitment
        .levels
        .iter()
        .find(|level| level.id == level_id)
        .and_then(|level| level.protections.as_ref())
        .is_some_and(|protections| protections.protect_app_overwrite)
}

fn set_protect(commitment: &mut Commitment, level_id: &str, protect: bool) {
    if commitment.levels.is_empty() {
        *commitment = crate::startup::device_commitment();
    }
    let id = if level_id.is_empty() {
        active_id(commitment)
    } else {
        level_id.to_owned()
    };
    if commitment.active_level_id.is_empty() {
        commitment.active_level_id.clone_from(&id);
    }
    set_level_flag(commitment, &id, protect);
    if id == OFF_LEVEL {
        set_level_flag(commitment, DEVICE_LOCK_LEVEL, protect);
    } else if !protect {
        set_level_flag(commitment, OFF_LEVEL, false);
    }
}

fn set_level_flag(commitment: &mut Commitment, level_id: &str, protect: bool) {
    if let Some(level) = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == level_id)
    {
        let protections = level.protections.get_or_insert_with(Protections::default);
        protections.protect_app_overwrite = protect;
    }
}

fn read_bundle(dir: &Path) -> Result<PolicyBundle, CoreError> {
    let bytes = flow_edit::read_bundle(dir).map_err(|error| CoreError::Store {
        reason: error.to_string(),
    })?;
    PolicyBundle::decode(bytes.as_slice()).map_err(|error| decode_error("PolicyBundle", &error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protection::turn_on_protection;
    use std::sync::atomic::{AtomicU64, Ordering};

    const NOW: i64 = 1_750_000_000_000;
    static NEXT: AtomicU64 = AtomicU64::new(1);

    fn temp_dir() -> String {
        let dir = std::env::temp_dir().join(format!(
            "lockin-overwrite-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.to_string_lossy().into_owned();
        let bytes = crate::startup::device_startup_bundle(
            path.clone(),
            "Google".to_owned(),
            "Pixel 9".to_owned(),
            String::new(),
            NOW,
        )
        .expect("seed bundle");
        flow_edit::write_bundle(&dir, &bytes).expect("write bundle");
        path
    }

    #[test]
    fn toggle_on_and_off_while_protection_off_writes_immediately() {
        let path = temp_dir();
        let on_bytes = apply_protect_app_overwrite(path.clone(), true, NOW).expect("on");
        let on_bundle = PolicyBundle::decode(on_bytes.as_slice()).expect("decode");
        assert!(protect_app_overwrite_active(on_bundle.commitment.as_ref()));
        // Also mirrored onto device-lock so enabling protection keeps it on.
        let lock_level = on_bundle
            .commitment
            .as_ref()
            .unwrap()
            .levels
            .iter()
            .find(|l| l.id == DEVICE_LOCK_LEVEL)
            .unwrap();
        assert!(
            lock_level
                .protections
                .as_ref()
                .unwrap()
                .protect_app_overwrite
        );

        let off_bytes = apply_protect_app_overwrite(path.clone(), false, NOW).expect("off");
        let off_bundle = PolicyBundle::decode(off_bytes.as_slice()).expect("decode");
        assert!(!protect_app_overwrite_active(
            off_bundle.commitment.as_ref()
        ));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn turning_off_while_protection_on_queues_edit_challenge() {
        let path = temp_dir();
        let _ = turn_on_protection(
            path.clone(),
            "secret-pass".to_owned(),
            String::new(),
            false,
            0,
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
        .expect("turn on");

        let on_bytes = apply_protect_app_overwrite(path.clone(), true, NOW).expect("on");
        let on_bundle = PolicyBundle::decode(on_bytes.as_slice()).expect("decode");
        assert!(protect_app_overwrite_active(on_bundle.commitment.as_ref()));

        let err = apply_protect_app_overwrite(path.clone(), false, NOW + 1_000)
            .expect_err("must challenge");
        let CoreError::Transition { reason } = err else {
            panic!("expected transition challenge, got {err:?}");
        };
        assert!(reason.starts_with("EDIT_CHALLENGE\n"), "got: {reason}");
        let edit_id = reason.lines().nth(1).expect("edit id").to_owned();

        // Still active until challenge completes.
        let still = read_bundle(Path::new(&path)).expect("read");
        assert!(protect_app_overwrite_active(still.commitment.as_ref()));

        // Completing the edit challenge with the active level's passphrase turns it off.
        let outcome = crate::edit::complete_edit(
            path.clone(),
            edit_id,
            "secret-pass".to_owned(),
            String::new(),
            Vec::new(),
            false,
            NOW + 2_000,
            String::new(),
            0,
            String::new(),
            String::new(),
        )
        .expect("complete");
        let after = PolicyBundle::decode(outcome.bundle.as_slice()).expect("decode");
        assert!(!protect_app_overwrite_active(after.commitment.as_ref()));
        let _ = std::fs::remove_dir_all(&path);
    }
}
