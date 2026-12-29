//! QR enrollment and unlock.
//!
//! The phone shows `lockin:qr:v1:` plus the base64url key once. This module stores
//! only the SHA-256 of that 32-byte key. The key text is not written to the commitment.

use prost::Message;

use lockin_policy::{BarrierStatus, PathAttempt, SecretAttempt, UnlockProgress, evaluate_barrier};
use lockin_proto::commitment::v1::{
    BarrierStack, Commitment, CommitmentLevel, QrKeyPath, UnlockPath, UnlockRoute, unlock_path,
};

use crate::CoreError;
use crate::bundle_store::{store_commitment, stored_commitment};
use crate::startup::{DEMO_LEVEL_ID, OFF_LEVEL_ID, device_commitment};

/// Unlock path id for the QR key.
pub const QR_PATH_ID: &str = "qr";

/// A fresh display string. It is not stored.
#[uniffi::export]
#[must_use]
pub fn mint_qr_text() -> String {
    lockin_crypto::mint_qr_key().text
}

/// Stores the SHA-256 of the key in `payload` and raises protection on that path alone.
///
/// The path id is [`QR_PATH_ID`]. The wait is 0. Protection must be off, and the
/// device-lock level must not already have another unlock path or any route.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on`, `other_unlock`, or `rejected`.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn commit_qr_key(
    files_dir: String,
    payload: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let Some(hash) = lockin_crypto::qr_payload_digest(&payload) else {
        return Err(refused("rejected"));
    };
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
    level.lower_delay_minutes = 0;
    level.unlock = Some(qr_stack(&hash));
    let raised = lockin_policy::raise(&commitment, DEMO_LEVEL_ID, now_unix_ms)
        .map_err(|error| refused(error.as_str()))?;
    store_commitment(&files_dir, raised.clone())?;
    Ok(raised.encode_to_vec())
}

/// Hashes a scanned code and, on a match, lowers protection with no wait.
///
/// A QR-only route may sit beside other routes. A route that mixes QR with another
/// step does not pass. A miss does not count a passphrase strike. A QR payload does
/// not satisfy an NFC path. An empty `target_level_id` is the lowest rank.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_off`, `other_unlock`, `mixed_qr`,
/// `rejected`, or a lowering refusal.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn present_qr_key(
    files_dir: String,
    payload: String,
    now_unix_ms: i64,
    target_level_id: String,
) -> Result<Vec<u8>, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    confirm_qr(&commitment, &payload, now_unix_ms)?;
    let target = crate::protection::lower_target_id(&commitment, &target_level_id);
    let pending = lockin_policy::request_lower_after(&commitment, &target, now_unix_ms, Some(0))
        .map_err(|error| refused(error.as_str()))?;
    let lowered = lockin_policy::complete_lower(&pending, now_unix_ms)
        .map_err(|error| refused(error.as_str()))?;
    store_commitment(&files_dir, lowered.clone())?;
    Ok(lowered.encode_to_vec())
}

pub(crate) fn confirm_qr(
    commitment: &Commitment,
    payload: &str,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    if !crate::flows::protection_active(Some(commitment)) {
        return Err(refused("already_off"));
    }
    let Some(stack) = active_unlock(commitment) else {
        return Err(refused("other_unlock"));
    };
    if qr_routes_all_mixed(stack) {
        return Err(refused("mixed_qr"));
    }
    let Some(digest) = lockin_crypto::qr_payload_digest(payload) else {
        return Err(refused("rejected"));
    };
    let attempt = PathAttempt::Secret(SecretAttempt {
        path_id: QR_PATH_ID,
        digest: &digest,
    });
    let mut progress = UnlockProgress::default();
    if let Some(route) = stack.routes.iter().find(|route| route_is_only_qr(route)) {
        progress.choose_route(&route.id);
    }
    let status = evaluate_barrier(
        stack,
        &[],
        &mut progress,
        now_unix_ms,
        0,
        Some(attempt),
        &[],
    );
    if progress.password_failures() != 0 || !progress.strikes().is_empty() {
        return Err(refused("rejected"));
    }
    if !matches!(status, BarrierStatus::Passed) {
        return Err(refused("rejected"));
    }
    Ok(())
}

pub(crate) fn route_mixes_qr(route: &UnlockRoute) -> bool {
    let qr = route.steps.iter().any(step_is_qr);
    let other = route.steps.iter().any(|step| !step_is_qr(step));
    qr && other
}

pub(crate) fn route_is_only_qr(route: &UnlockRoute) -> bool {
    !route.steps.is_empty() && route.steps.iter().all(step_is_qr)
}

pub(crate) fn paths_are_only_qr(paths: &[UnlockPath]) -> bool {
    !paths.is_empty() && paths.iter().all(step_is_qr)
}

pub(crate) fn qr_routes_all_mixed(stack: &BarrierStack) -> bool {
    !stack.routes.is_empty() && stack.routes.iter().all(route_mixes_qr)
}

fn step_is_qr(path: &UnlockPath) -> bool {
    match &path.kind {
        Some(unlock_path::Kind::QrKey(_)) => true,
        Some(unlock_path::Kind::Window(window)) => {
            matches!(
                window.method,
                Some(lockin_proto::commitment::v1::window_path::Method::QrKey(_))
            )
        }
        _ => false,
    }
}

fn qr_stack(hash: &[u8; 32]) -> BarrierStack {
    BarrierStack {
        paths: vec![UnlockPath {
            id: QR_PATH_ID.to_owned(),
            kind: Some(unlock_path::Kind::QrKey(QrKeyPath {
                key_hash: hash.to_vec(),
            })),
        }],
        ..BarrierStack::default()
    }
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
    !paths_are_only_qr(&stack.paths)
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
    use super::{commit_qr_key, mint_qr_text, present_qr_key, store_commitment};
    use crate::flow_edit;
    use crate::nfc_key::{commit_nfc_key, present_nfc_key};
    use crate::protection::{request_protection_off, turn_on_protection};
    use crate::startup::DEMO_LEVEL_ID;
    use lockin_proto::commitment::v1::{
        BarrierStack, Commitment, PasswordPath, PhrasePath, UnlockPath, UnlockRoute, unlock_path,
    };
    use prost::Message;
    use std::path::Path;

    const NOW: i64 = 1_700_000_000_000;

    fn seeded(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lockin-qr-{name}-{}", std::process::id()));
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

    fn commitment_of(bytes: &[u8]) -> Commitment {
        Commitment::decode(bytes).expect("commitment")
    }

    fn qr_step(hash: &[u8]) -> UnlockPath {
        UnlockPath {
            id: "qr".to_owned(),
            kind: Some(unlock_path::Kind::QrKey(
                lockin_proto::commitment::v1::QrKeyPath {
                    key_hash: hash.to_vec(),
                },
            )),
        }
    }

    fn phrase_step() -> UnlockPath {
        UnlockPath {
            id: "phrase".to_owned(),
            kind: Some(unlock_path::Kind::Phrase(PhrasePath {
                phrase: "stay with me".to_owned(),
            })),
        }
    }

    fn password_step() -> UnlockPath {
        UnlockPath {
            id: "passphrase".to_owned(),
            kind: Some(unlock_path::Kind::Password(PasswordPath {
                hash: vec![3u8; 32],
                salt: vec![4u8; 16],
                lockout_after_failures: 5,
                lockout_minutes: 15,
            })),
        }
    }

    fn route(id: &str, steps: Vec<UnlockPath>) -> UnlockRoute {
        UnlockRoute {
            id: id.to_owned(),
            steps,
        }
    }

    fn raise_routes(path: &str, routes: Vec<UnlockRoute>, delay: i32) {
        let mut commitment = super::device_shaped(super::stored_commitment(path).expect("read"));
        for level in &mut commitment.levels {
            if level.id == DEMO_LEVEL_ID {
                level.unlock = Some(BarrierStack {
                    routes,
                    ..BarrierStack::default()
                });
                level.lower_delay_minutes = delay;
                break;
            }
        }
        let raised = lockin_policy::raise(&commitment, DEMO_LEVEL_ID, NOW).expect("raise");
        store_commitment(path, raised).expect("store");
    }

    #[test]
    fn commit_stores_the_hash_and_not_the_key() {
        let path = seeded("commit");
        let text = mint_qr_text();
        let raised = commit_qr_key(path.clone(), text.clone(), NOW).expect("commit");
        assert!(
            !raised
                .windows(text.len())
                .any(|window| window == text.as_bytes())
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
        assert_eq!(stack.routes, []);
        assert_eq!(stack.paths.len(), 1);
        assert_eq!(stack.paths[0].id, "qr");
        let unlock_path::Kind::QrKey(qr) = stack.paths[0].kind.as_ref().expect("kind") else {
            panic!("qr path");
        };
        let digest = lockin_crypto::qr_payload_digest(&text).expect("digest");
        assert_eq!(qr.key_hash, digest);
        assert_ne!(
            lockin_crypto::nfc_tag_hash(text.as_bytes()).as_slice(),
            digest.as_slice()
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_scan_turns_protection_off_and_a_wrong_code_does_not_strike() {
        let path = seeded("present");
        let text = mint_qr_text();
        commit_qr_key(path.clone(), text.clone(), NOW).expect("commit");
        assert!(matches!(
            present_qr_key(path.clone(), "lockin:qr:v1:!!!!".to_owned(), NOW, String::new()),
            Err(crate::CoreError::Transition { reason }) if reason == "rejected"
        ));
        assert!(matches!(
            present_qr_key(path.clone(), mint_qr_text(), NOW, String::new()),
            Err(crate::CoreError::Transition { reason }) if reason == "rejected"
        ));
        assert!(!Path::new(&path).join("policy_passphrase_strikes").exists());
        assert_eq!(
            super::stored_commitment(&path).expect("on").active_level_id,
            DEMO_LEVEL_ID
        );
        let lowered = present_qr_key(path.clone(), text, NOW, String::new()).expect("off");
        assert_ne!(commitment_of(&lowered).active_level_id, DEMO_LEVEL_ID);
        assert!(commitment_of(&lowered).pending.is_none());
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
        commit_qr_key(path.clone(), mint_qr_text(), NOW).expect("commit");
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
            Err(crate::CoreError::Transition { reason }) if reason == "qr_required"
        ));
        assert_eq!(
            super::stored_commitment(&path)
                .expect("still on")
                .active_level_id,
            DEMO_LEVEL_ID
        );
        assert!(!Path::new(&path).join("policy_passphrase_strikes").exists());
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_qr_only_route_beside_another_route_turns_off_with_no_wait() {
        let path = seeded("routes");
        let text = mint_qr_text();
        let hash = lockin_crypto::qr_payload_digest(&text).expect("digest");
        raise_routes(
            &path,
            vec![
                route("pass", vec![password_step()]),
                route("qr", vec![qr_step(&hash)]),
            ],
            60,
        );
        let lowered = present_qr_key(path.clone(), text, NOW, String::new()).expect("off");
        let commitment = commitment_of(&lowered);
        assert_ne!(commitment.active_level_id, DEMO_LEVEL_ID);
        assert!(commitment.pending.is_none());
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_mixed_qr_route_stays_refused() {
        let path = seeded("mixed");
        let text = mint_qr_text();
        let hash = lockin_crypto::qr_payload_digest(&text).expect("digest");
        raise_routes(
            &path,
            vec![route("mixed", vec![qr_step(&hash), phrase_step()])],
            0,
        );
        assert!(matches!(
            present_qr_key(path.clone(), text, NOW, String::new()),
            Err(crate::CoreError::Transition { reason }) if reason == "mixed_qr"
        ));
        assert_eq!(
            super::stored_commitment(&path).expect("on").active_level_id,
            DEMO_LEVEL_ID
        );
        assert!(!Path::new(&path).join("policy_passphrase_strikes").exists());
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_qr_payload_does_not_satisfy_an_nfc_path() {
        let path = seeded("nfc");
        let mut written = vec![0x01];
        written.extend_from_slice(&[9u8; 32]);
        commit_nfc_key(path.clone(), written, NOW).expect("nfc");
        let text = mint_qr_text();
        assert!(matches!(
            present_qr_key(path.clone(), text.clone(), NOW, String::new()),
            Err(crate::CoreError::Transition { reason }) if reason == "rejected"
        ));
        assert!(matches!(
            present_nfc_key(path.clone(), text.into_bytes(), NOW, String::new()),
            Err(crate::CoreError::Transition { reason }) if reason == "rejected"
        ));
        assert_eq!(
            super::stored_commitment(&path).expect("on").active_level_id,
            DEMO_LEVEL_ID
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn passphrase_setup_still_works_when_qr_is_off() {
        let path = seeded("pass");
        let raised = turn_on_protection(
            path.clone(),
            "correct horse".to_owned(),
            String::new(),
            false,
            15,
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
        .expect("passphrase");
        let commitment = commitment_of(&raised);
        let stack = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("level")
            .unlock
            .as_ref()
            .expect("unlock");
        assert_eq!(stack.routes, []);
        assert!(stack.paths.iter().any(|row| row.id == "passphrase"));
        assert!(stack.paths.iter().all(|row| row.id != "qr"));
        let _ = std::fs::remove_dir_all(&path);
    }
}
