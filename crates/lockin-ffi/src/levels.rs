//! Stored edits for custom commitment levels.
//!
//! The level that is already on wins over anything an edit would write into
//! `active_level_id`. These calls do not raise, lower, or apply shields.

use prost::Message;

use lockin_policy::{LevelEditError, delete_level, insert_level, rename_level, reorder_levels};
use lockin_proto::commitment::v1::Commitment;

use crate::CoreError;
use crate::bundle_store::{store_commitment, stored_commitment};

/// Insert one custom level. The active level stays.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] when the id, title, or device lock is refused.
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn insert_stored_level(
    files_dir: String,
    id: String,
    title: String,
    summary: String,
) -> Result<Vec<u8>, CoreError> {
    edit(&files_dir, |stored| {
        insert_level(stored, &id, &title, &summary)
    })
}

/// Rename one level. Off is refused. Protections stay.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] when the id or title is refused.
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn rename_stored_level(
    files_dir: String,
    id: String,
    title: String,
    summary: String,
) -> Result<Vec<u8>, CoreError> {
    edit(&files_dir, |stored| {
        rename_level(stored, &id, &title, &summary)
    })
}

/// Write dense ranks in `order`. The first id is Off. Shields are not applied.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] when the order is refused.
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn reorder_stored_levels(files_dir: String, order: Vec<String>) -> Result<Vec<u8>, CoreError> {
    edit(&files_dir, |stored| reorder_levels(stored, &order))
}

/// Delete a custom level that is not the one that is on.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] when the id is Off, the device lock, or active.
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn delete_stored_level(files_dir: String, id: String) -> Result<Vec<u8>, CoreError> {
    edit(&files_dir, |stored| delete_level(stored, &id))
}

fn edit(
    files_dir: &str,
    change: impl FnOnce(&Commitment) -> Result<Commitment, LevelEditError>,
) -> Result<Vec<u8>, CoreError> {
    let stored = stored_commitment(files_dir)?;
    let active = stored.active_level_id.clone();
    let mut next = change(&stored).map_err(|error| CoreError::Transition {
        reason: error.as_str().to_owned(),
    })?;
    active.clone_into(&mut next.active_level_id);
    store_commitment(files_dir, next.clone())?;
    Ok(next.encode_to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::Commitment;
    use lockin_proto::sync::v1::PolicyBundle;
    use prost::Message;
    use std::path::Path;

    use crate::bundle_store::raise_stored_commitment;
    use crate::protection;
    use crate::startup::{DEMO_LEVEL_ID, OFF_LEVEL_ID};

    const NOW: i64 = 1_700_000_000_000;
    const CUSTOM: &str = "level-abcdef01";

    fn seeded(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lockin-levels-{name}-{}", std::process::id()));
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
        crate::flow_edit::write_bundle(Path::new(&path), &bundle).expect("seed");
        path
    }

    fn commitment_of(path: &str) -> Commitment {
        stored_commitment(path).expect("stored")
    }

    fn bundle_of(path: &str) -> PolicyBundle {
        let bytes = crate::flow_edit::read_bundle(Path::new(path)).expect("read");
        PolicyBundle::decode(bytes.as_slice()).expect("bundle")
    }

    fn insert_custom(path: &str) -> Commitment {
        let encoded = insert_stored_level(
            path.to_owned(),
            CUSTOM.to_owned(),
            "Night".to_owned(),
            "After dark".to_owned(),
        )
        .expect("insert");
        Commitment::decode(encoded.as_slice()).expect("commitment")
    }

    #[test]
    fn a_third_level_round_trips_and_device_shaped_keeps_it() {
        let path = seeded("round");
        let inserted = insert_custom(&path);
        assert_eq!(inserted.levels.len(), 3);
        let stored = commitment_of(&path);
        assert!(stored.levels.iter().any(|level| level.id == CUSTOM));
        assert_eq!(stored.active_level_id, OFF_LEVEL_ID);
        let shaped = protection::device_shaped(stored);
        assert!(shaped.levels.iter().any(|level| level.id == CUSTOM));
        assert!(shaped.levels.iter().any(|level| level.id == OFF_LEVEL_ID));
        assert!(shaped.levels.iter().any(|level| level.id == DEMO_LEVEL_ID));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn raise_makes_the_custom_level_what_the_schedule_reads() {
        let path = seeded("raise");
        insert_custom(&path);
        let mut stored = commitment_of(&path);
        let custom = stored
            .levels
            .iter_mut()
            .find(|level| level.id == CUSTOM)
            .expect("custom");
        custom
            .protections
            .as_mut()
            .and_then(|protections| protections.android.as_mut())
            .expect("android")
            .lock_date_time = true;
        store_commitment(&path, stored).expect("store");
        raise_stored_commitment(path.clone(), CUSTOM.to_owned(), NOW).expect("raise");
        let bundle = bundle_of(&path);
        let commitment = bundle.commitment.as_ref().expect("commitment");
        assert_eq!(commitment.active_level_id, CUSTOM);
        assert!(protection::date_time_locked(commitment));
        let active = commitment
            .levels
            .iter()
            .find(|level| level.id == commitment.active_level_id)
            .expect("active");
        let android = active
            .protections
            .as_ref()
            .and_then(|protections| protections.android.as_ref())
            .expect("android");
        assert!(android.lock_date_time);
        assert!(
            !android.freeze_installs,
            "device lock seeds freeze_installs off; Hold new installs is the toggle"
        );
        let device = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("device");
        let device_clock = device
            .protections
            .as_ref()
            .and_then(|protections| protections.android.as_ref())
            .is_some_and(|android| android.lock_date_time);
        assert!(device_clock);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_empty_off_target_lands_on_off_and_a_middle_id_waits() {
        let path = seeded("lower");
        insert_custom(&path);
        raise_stored_commitment(path.clone(), CUSTOM.to_owned(), NOW).expect("raise");
        let encoded = protection::request_protection_off(
            path.clone(),
            String::new(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            String::new(),
        )
        .expect("off");
        let done = Commitment::decode(encoded.as_slice()).expect("commitment");
        assert_eq!(done.active_level_id, OFF_LEVEL_ID);
        assert!(done.pending.is_none());
        let _ = std::fs::remove_dir_all(&path);

        let path = seeded("lower-wait");
        insert_custom(&path);
        let mut stored = commitment_of(&path);
        for level in &mut stored.levels {
            if level.id == CUSTOM {
                level.lower_delay_minutes = 15;
            }
        }
        store_commitment(&path, stored).expect("delay");
        raise_stored_commitment(path.clone(), CUSTOM.to_owned(), NOW).expect("raise");
        let encoded = protection::request_protection_off(
            path.clone(),
            String::new(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            String::new(),
            String::new(),
            DEMO_LEVEL_ID.to_owned(),
        )
        .expect("middle");
        let waiting = Commitment::decode(encoded.as_slice()).expect("commitment");
        assert_eq!(waiting.active_level_id, CUSTOM);
        assert_eq!(
            waiting.pending.as_ref().map(|row| row.to_level_id.as_str()),
            Some(DEMO_LEVEL_ID)
        );
        let finished = crate::bundle_store::complete_stored_lower(path.clone(), NOW + 15 * 60_000)
            .expect("done");
        let lowered = Commitment::decode(finished.as_slice()).expect("commitment");
        assert_eq!(lowered.active_level_id, DEMO_LEVEL_ID);
        assert!(lowered.pending.is_none());
        let _ = std::fs::remove_dir_all(&path);
    }
}
