//! NFC tag enrollment and unlock.
//!
//! The phone writes a version byte and 32 random bytes onto the tag. This module stores
//! only the SHA-256 of that payload. The payload, the tag UID, and a backup code are not
//! written to the commitment or to a log line.

use prost::Message;

use lockin_policy::{BarrierStatus, PathAttempt, SecretAttempt, UnlockProgress, evaluate_barrier};
use lockin_proto::commitment::v1::{
    BarrierStack, Commitment, CommitmentLevel, NfcKeyPath, UnlockPath, unlock_path,
};

use crate::CoreError;
use crate::bundle_store::{store_commitment, stored_commitment};
use crate::startup::{DEMO_LEVEL_ID, OFF_LEVEL_ID, device_commitment};

/// Unlock path id for the NFC tag.
pub const NFC_PATH_ID: &str = "nfc";

const NFC_VERSION: u8 = 0x01;

/// A fresh tag payload: version `0x01` and 32 random bytes.
///
/// The caller writes this onto the tag. It is not stored.
#[uniffi::export]
#[must_use]
pub fn fresh_nfc_payload() -> Vec<u8> {
    let mut payload = Vec::with_capacity(33);
    payload.push(NFC_VERSION);
    payload.extend_from_slice(&lockin_crypto::random_bytes::<32>());
    payload
}

/// Hashes `payload` and raises protection with that one NFC path and delay 0.
///
/// Protection must be off, and the device-lock level must not already have another
/// unlock path. A refusal leaves the stored commitment unchanged.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on` or `other_unlock`.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_nfc_key(
    files_dir: String,
    payload: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let mut commitment = device_shaped(stored_commitment(&files_dir)?);
    if crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_on"));
    }
    let Some(level) = commitment
        .levels
        .iter_mut()
        .find(|level| level.id == DEMO_LEVEL_ID)
    else {
        return Err(refused("other_unlock"));
    };
    if foreign_unlock(level) {
        return Err(refused("other_unlock"));
    }
    let hash = lockin_crypto::nfc_tag_hash(&payload);
    level.lower_delay_minutes = 0;
    level.unlock = Some(nfc_stack(&hash));
    let raised = lockin_policy::raise(&commitment, DEMO_LEVEL_ID, now_unix_ms)
        .map_err(|error| refused(error.as_str()))?;
    store_commitment(&files_dir, raised.clone())?;
    Ok(raised.encode_to_vec())
}

/// Hashes a tag read and, on a match, lowers protection.
///
/// A missing read stays at `need_secret` and does not change the phone. A mismatch or an
/// empty stored hash is `rejected` and does not count a passphrase strike. Another unlock
/// path on the level is `other_unlock` and does not lower. An empty
/// `target_level_id` is the lowest rank.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_off`, `other_unlock`, `need_secret`,
/// `rejected`, or a lowering refusal.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn present_nfc_key(
    files_dir: String,
    payload: Vec<u8>,
    now_unix_ms: i64,
    target_level_id: String,
) -> Result<Vec<u8>, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    confirm_nfc(&commitment, &payload, now_unix_ms)?;
    let target = crate::protection::lower_target_id(&commitment, &target_level_id);
    let pending = lockin_policy::request_lower(&commitment, &target, now_unix_ms)
        .map_err(|error| refused(error.as_str()))?;
    let lowered = lockin_policy::complete_lower(&pending, now_unix_ms)
        .map_err(|error| refused(error.as_str()))?;
    store_commitment(&files_dir, lowered.clone())?;
    Ok(lowered.encode_to_vec())
}

pub(crate) fn confirm_nfc(
    commitment: &Commitment,
    payload: &[u8],
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    if !crate::flows::protection_active(Some(commitment)) {
        return Err(refused("already_off"));
    }
    let Some(stack) = active_unlock(commitment) else {
        return Err(refused("other_unlock"));
    };
    if !stack.routes.is_empty() || !only_nfc(stack) {
        return Err(refused("other_unlock"));
    }
    let digest = lockin_crypto::nfc_tag_hash(payload);
    let attempt = if payload.is_empty() {
        None
    } else {
        Some(PathAttempt::Secret(SecretAttempt {
            path_id: NFC_PATH_ID,
            digest: &digest,
        }))
    };
    let mut progress = UnlockProgress::default();
    let status = evaluate_barrier(stack, &[], &mut progress, now_unix_ms, 0, attempt, &[]);
    match status {
        BarrierStatus::Passed => Ok(()),
        BarrierStatus::NeedSecret { .. } => Err(refused("need_secret")),
        BarrierStatus::Rejected { .. }
        | BarrierStatus::Waiting { .. }
        | BarrierStatus::LockedOut { .. }
        | BarrierStatus::NeedPhrase { .. }
        | BarrierStatus::NeedText { .. }
        | BarrierStatus::NeedBuddy { .. }
        | BarrierStatus::Unresolved { .. }
        | BarrierStatus::Choose { .. }
        | BarrierStatus::Unavailable { .. } => Err(refused("rejected")),
    }
}

/// An NFC path with no passphrase, sentence, trusted secret, or window would otherwise
/// pass an empty passphrase. Those other gates keep their own checks.
pub(crate) fn nfc_refuses_passphrase_off(stack: &BarrierStack) -> bool {
    let has_nfc = stack
        .paths
        .iter()
        .any(|path| matches!(path.kind, Some(unlock_path::Kind::NfcKey(_))))
        || stack.routes.iter().any(|route| {
            route
                .steps
                .iter()
                .any(|step| matches!(step.kind, Some(unlock_path::Kind::NfcKey(_))))
        });
    if !has_nfc {
        return false;
    }
    let passphrase_like = |kind: &Option<unlock_path::Kind>| {
        matches!(
            kind,
            Some(
                unlock_path::Kind::Password(_)
                    | unlock_path::Kind::Phrase(_)
                    | unlock_path::Kind::TrustedPerson(_)
                    | unlock_path::Kind::Window(_)
            )
        )
    };
    !stack.paths.iter().any(|path| passphrase_like(&path.kind))
        && !stack
            .routes
            .iter()
            .any(|route| route.steps.iter().any(|step| passphrase_like(&step.kind)))
}

fn nfc_stack(hash: &[u8; 32]) -> BarrierStack {
    BarrierStack {
        paths: vec![UnlockPath {
            id: NFC_PATH_ID.to_owned(),
            kind: Some(unlock_path::Kind::NfcKey(NfcKeyPath {
                tag_hash: hash.to_vec(),
            })),
        }],
        ..BarrierStack::default()
    }
}

fn only_nfc(stack: &BarrierStack) -> bool {
    let mut saw = false;
    for path in &stack.paths {
        if !matches!(path.kind, Some(unlock_path::Kind::NfcKey(_))) {
            return false;
        }
        saw = true;
    }
    saw
}

fn foreign_unlock(level: &CommitmentLevel) -> bool {
    let Some(stack) = level.unlock.as_ref() else {
        return false;
    };
    if !stack.routes.is_empty() {
        return true;
    }
    if stack.paths.is_empty() {
        return false;
    }
    !only_nfc(stack)
}

fn device_shaped(stored: Commitment) -> Commitment {
    let has = |id: &str| stored.levels.iter().any(|level| level.id == id);
    if !has(OFF_LEVEL_ID) || !has(DEMO_LEVEL_ID) {
        return device_commitment();
    }
    let mut kept = stored;
    if kept.active_level_id.is_empty() {
        OFF_LEVEL_ID.clone_into(&mut kept.active_level_id);
    }
    kept
}

fn active_unlock(commitment: &Commitment) -> Option<&BarrierStack> {
    commitment
        .levels
        .iter()
        .find(|level| !level.id.is_empty() && level.id == commitment.active_level_id)
        .and_then(|level| level.unlock.as_ref())
}

fn refused(reason: &str) -> CoreError {
    CoreError::Transition {
        reason: reason.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{commit_nfc_key, fresh_nfc_payload, present_nfc_key};
    use crate::flow_edit;
    use crate::protection::request_protection_off;
    use crate::startup::DEMO_LEVEL_ID;
    use lockin_proto::commitment::v1::{
        BarrierStack, Commitment, UnlockPath, WaitPath, unlock_path,
    };
    use prost::Message;
    use std::path::Path;

    const NOW: i64 = 1_700_000_000_000;

    fn seeded(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lockin-nfc-{name}-{}", std::process::id()));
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
        flow_edit::write_bundle(Path::new(&path), &bundle).expect("seed");
        path
    }

    fn payload() -> Vec<u8> {
        let mut bytes = vec![0x01];
        bytes.extend_from_slice(&[9u8; 32]);
        bytes
    }

    fn commitment_of(bytes: &[u8]) -> Commitment {
        Commitment::decode(bytes).expect("commitment")
    }

    #[test]
    fn commit_stores_the_hash_and_not_the_payload() {
        let path = seeded("commit");
        let written = payload();
        let raised = commit_nfc_key(path.clone(), written.clone(), NOW).expect("commit");
        assert!(
            !raised
                .windows(written.len())
                .any(|window| window == written)
        );
        let commitment = commitment_of(&raised);
        assert_eq!(commitment.active_level_id, DEMO_LEVEL_ID);
        let level = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("level");
        assert_eq!(level.lower_delay_minutes, 0);
        let stack = level.unlock.as_ref().expect("unlock");
        assert_eq!(stack.paths.len(), 1);
        assert_eq!(stack.routes, []);
        let path_row = &stack.paths[0];
        assert_eq!(path_row.id, "nfc");
        let unlock_path::Kind::NfcKey(nfc) = path_row.kind.as_ref().expect("kind") else {
            panic!("nfc path");
        };
        assert_eq!(nfc.tag_hash, lockin_crypto::nfc_tag_hash(&written));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn commit_refuses_already_on_and_another_path() {
        let path = seeded("refuse");
        let written = payload();
        commit_nfc_key(path.clone(), written.clone(), NOW).expect("first");
        assert!(matches!(
            commit_nfc_key(path.clone(), written.clone(), NOW),
            Err(crate::CoreError::Transition { reason }) if reason == "already_on"
        ));
        let _ = std::fs::remove_dir_all(&path);

        let path = seeded("other");
        let mut commitment = super::device_shaped(super::stored_commitment(&path).expect("read"));
        for level in &mut commitment.levels {
            if level.id == DEMO_LEVEL_ID {
                level.unlock = Some(BarrierStack {
                    paths: vec![UnlockPath {
                        id: "wait".to_owned(),
                        kind: Some(unlock_path::Kind::Wait(WaitPath { minutes: 15 })),
                    }],
                    ..BarrierStack::default()
                });
            }
        }
        super::store_commitment(&path, commitment).expect("store");
        assert!(matches!(
            commit_nfc_key(path.clone(), written, NOW),
            Err(crate::CoreError::Transition { reason }) if reason == "other_unlock"
        ));
        let still = super::stored_commitment(&path).expect("still");
        assert_ne!(still.active_level_id, DEMO_LEVEL_ID);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn present_lowers_on_a_match_and_refuses_a_mismatch() {
        let path = seeded("present");
        let written = payload();
        commit_nfc_key(path.clone(), written.clone(), NOW).expect("commit");
        let mut wrong = written.clone();
        wrong[1] ^= 0xff;
        assert!(matches!(
            present_nfc_key(path.clone(), wrong, NOW, String::new()),
            Err(crate::CoreError::Transition { reason }) if reason == "rejected"
        ));
        assert!(!Path::new(&path).join("policy_passphrase_strikes").exists());
        assert_eq!(
            super::stored_commitment(&path).expect("on").active_level_id,
            DEMO_LEVEL_ID
        );
        let lowered =
            present_nfc_key(path.clone(), written.clone(), NOW, String::new()).expect("off");
        assert_ne!(commitment_of(&lowered).active_level_id, DEMO_LEVEL_ID);
        assert!(matches!(
            request_protection_off(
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
                String::new(),),
            Err(crate::CoreError::Transition { reason }) if reason == "already_off"
        ));
        let _ = std::fs::remove_dir_all(&path);

        let path = seeded("hole");
        commit_nfc_key(path.clone(), written, NOW).expect("commit");
        assert!(matches!(
            request_protection_off(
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
                String::new(),),
            Err(crate::CoreError::Transition { reason }) if reason == "nfc_required"
        ));
        assert_eq!(
            super::stored_commitment(&path)
                .expect("still on")
                .active_level_id,
            DEMO_LEVEL_ID
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_fresh_payload_is_a_new_secret() {
        let first = fresh_nfc_payload();
        let second = fresh_nfc_payload();
        assert_eq!(first.len(), 33);
        assert_eq!(first[0], 0x01);
        assert_eq!(second.len(), 33);
        assert_ne!(first, second);
    }
}
