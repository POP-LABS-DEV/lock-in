//! Pending device-owner removal, and a verified admin emergency generation.
//!
//! The removal record lives on the commitment. The applied generation lives in
//! `emergency-generation` beside the bundle, so a later commitment rewrite cannot
//! replay the same reset. The pinned admin key is `admin.ed25519.pub`, 32 raw
//! bytes. No pin means the reset is not applied.

use std::path::Path;

use lockin_crypto::open_emergency;
use lockin_policy::{
    DecommissionError, DecommissionStep, cancel_decommission, complete_decommission,
    request_decommission,
};
use lockin_proto::commitment::v1::{BarrierStack, Commitment, ProtectionUnlockPlan};
use prost::Message;

use crate::CoreError;
use crate::alarm::AlarmUnlock;
use crate::bundle_store::{store_commitment, stored_commitment};
use crate::edit::read_bundle_bytes;
use crate::protection::{
    MAX_DELAY_MINUTES, protection_clock, protection_instant, prove_stack, refused,
};

const GENERATION_FILE: &str = "emergency-generation";
const ADMIN_PUB: &str = "admin.ed25519.pub";

fn empty_unlock(now_unix_ms: i64, utc_offset_minutes: i32) -> AlarmUnlock {
    AlarmUnlock {
        passphrase: String::new(),
        sentence: String::new(),
        grant: Vec::new(),
        buddy_linked: false,
        now_unix_ms,
        trusted_secret: String::new(),
        utc_offset_minutes,
        route_id: String::new(),
        typed: String::new(),
    }
}

/// Checks the active primary protection barrier without recording removal or clearing typed text.
///
/// Returns minutes still to wait on a route step, or `0` when the barrier passes.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read.
/// Returns [`CoreError::Transition`] when the active barrier refuses.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn verify_stored_barrier(files_dir: String, proof: AlarmUnlock) -> Result<i32, CoreError> {
    let current = stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) = protection_clock(
        &current,
        &files_dir,
        proof.now_unix_ms,
        proof.utc_offset_minutes,
    );
    let wait = crate::protection::prove_stack(
        &files_dir,
        crate::protection::active_unlock(&current),
        proof.passphrase.trim(),
        proof.sentence.trim(),
        &proof.grant,
        proof.buddy_linked,
        now,
        proof.trusted_secret.trim(),
        utc_offset_minutes,
        proof.route_id.trim(),
        proof.typed.trim(),
        "",
        false,
    )?;
    Ok(wait.unwrap_or(0))
}

/// Stores a pending removal after the active unlock barrier passes.
///
/// Returns minutes still to wait on a route step. 0 means the pending record is
/// written. Does not remove device owner. Cancel stays ungated: it keeps DO.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
/// Returns [`CoreError::Transition`] when the active level is missing or the
/// barrier refuses (same tokens as turn-off / alarm disarm).
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn request_stored_decommission(
    files_dir: String,
    proof: AlarmUnlock,
) -> Result<i32, CoreError> {
    let empty = empty_unlock(proof.now_unix_ms, proof.utc_offset_minutes);
    request_stored_decommission_layered(files_dir, proof, empty)
}

/// Stores a pending removal after the active unlock barrier and optional dedicated DO layer pass.
///
/// Returns minutes still to wait on a route step. 0 means the pending record is
/// written. Does not remove device owner. Cancel stays ungated: it keeps DO.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
/// Returns [`CoreError::Transition`] when the active level is missing or either
/// barrier refuses.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn request_stored_decommission_layered(
    files_dir: String,
    proof: AlarmUnlock,
    extra_proof: AlarmUnlock,
) -> Result<i32, CoreError> {
    let current = stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) = protection_clock(
        &current,
        &files_dir,
        proof.now_unix_ms,
        proof.utc_offset_minutes,
    );
    let wait = prove_stack(
        &files_dir,
        crate::protection::active_unlock(&current),
        proof.passphrase.trim(),
        proof.sentence.trim(),
        &proof.grant,
        proof.buddy_linked,
        now,
        proof.trusted_secret.trim(),
        utc_offset_minutes,
        proof.route_id.trim(),
        proof.typed.trim(),
        "",
        false,
    )?;
    if let Some(minutes) = wait
        && minutes > 0
    {
        return Ok(minutes);
    }
    if let Some(extra_stack) = active_decommission_unlock(&current) {
        let extra_now_in = if extra_proof.now_unix_ms > 0 {
            extra_proof.now_unix_ms
        } else {
            now
        };
        let extra_wait = prove_stack(
            &files_dir,
            Some(extra_stack),
            extra_proof.passphrase.trim(),
            extra_proof.sentence.trim(),
            &extra_proof.grant,
            extra_proof.buddy_linked,
            extra_now_in,
            extra_proof.trusted_secret.trim(),
            extra_proof.utc_offset_minutes,
            extra_proof.route_id.trim(),
            extra_proof.typed.trim(),
            crate::typed_challenge::DECOMMISSION_SLOT,
            false,
        )?;
        if let Some(minutes) = extra_wait
            && minutes > 0
        {
            return Ok(minutes);
        }
    }
    let next = request_decommission(&current, now).map_err(transition)?;
    store_commitment(&files_dir, next)?;
    crate::typed_challenge::clear_typed_challenge(&files_dir);
    crate::typed_challenge::clear_typed_challenge_slot(
        &files_dir,
        crate::typed_challenge::DECOMMISSION_SLOT,
    );
    Ok(0)
}

/// Saves or clears the dedicated Device Owner protection layer from an encoded [`ProtectionUnlockPlan`].
///
/// Only editable while general protection is off (matching Turn On Protection setup).
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on`, `decode`, `empty_route`,
/// `unresolved_step`, `short_passphrase`, `short_trusted_secret`, `empty_sentence`,
/// `short_sentence`, `long_sentence`, `typed_length`, or `mixed_qr`.
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn save_decommission_protection_plan(
    files_dir: String,
    plan: Vec<u8>,
    clear: bool,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let _ = now_unix_ms;
    let dir = Path::new(&files_dir);
    let mut commitment = stored_commitment(&files_dir)?;
    if crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_on"));
    }
    if clear {
        apply_decommission_fields(&mut commitment, 0, None);
    } else {
        let decoded =
            ProtectionUnlockPlan::decode(plan.as_slice()).map_err(|_| refused("decode"))?;
        let delay = decoded.lower_delay_minutes.clamp(0, MAX_DELAY_MINUTES);
        let unlock = crate::protection_routes::materialize(&decoded)?;
        let extra = (!unlock.routes.is_empty() || !unlock.paths.is_empty()).then_some(unlock);
        apply_decommission_fields(&mut commitment, delay, extra.as_ref());
    }
    crate::typed_challenge::clear_typed_challenge_slot(
        &files_dir,
        crate::typed_challenge::DECOMMISSION_SLOT,
    );
    store_commitment(&files_dir, commitment)?;
    read_bundle_bytes(dir)
}

fn apply_decommission_fields(
    commitment: &mut Commitment,
    extra_delay: i32,
    extra_unlock: Option<&BarrierStack>,
) {
    for level in &mut commitment.levels {
        level.decommission_delay_minutes = extra_delay;
        level.decommission_unlock = extra_unlock.cloned();
    }
}

pub(crate) fn active_decommission_unlock(commitment: &Commitment) -> Option<&BarrierStack> {
    commitment
        .levels
        .iter()
        .find(|level| level.id == commitment.active_level_id)
        .and_then(|level| level.decommission_unlock.as_ref())
        .filter(|stack| !stack.paths.is_empty() || !stack.routes.is_empty())
}

/// Deletes a pending removal. The owner stays.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn cancel_stored_decommission(files_dir: String) -> Result<Vec<u8>, CoreError> {
    let current = stored_commitment(&files_dir)?;
    let next = cancel_decommission(&current);
    store_commitment(&files_dir, next.clone())?;
    Ok(next.encode_to_vec())
}

/// `idle`, `waiting`, or `fire`. Fire does not clear the record.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn decommission_verdict(files_dir: String, now_unix_ms: i64) -> Result<String, CoreError> {
    let current = stored_commitment(&files_dir)?;
    let now = protection_instant(&current, &files_dir, now_unix_ms);
    let word = match complete_decommission(&current, now) {
        Ok(DecommissionStep::Fire) => "fire",
        Err(DecommissionError::NothingPending) => "idle",
        Err(DecommissionError::NotYetEligible) => "waiting",
        Err(error) => return Err(transition(error)),
    };
    Ok(word.to_owned())
}

/// Stored `eligible_at_unix_ms`, or 0 when nothing is pending.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn decommission_eligible_at(files_dir: String) -> Result<i64, CoreError> {
    let current = stored_commitment(&files_dir)?;
    Ok(current
        .pending_decommission
        .map_or(0, |pending| pending.eligible_at_unix_ms))
}

/// Applies a verified emergency generation.
///
/// `signed_reset` is the 64-byte signature followed by the `lockin-emergency-v1`
/// message. The generation inside that message has to be strictly newer than
/// the one stored beside the bundle. Generation 0, an empty blob, a bad
/// signature, and a missing pin do nothing. The active level becomes the
/// lowest rank. Pending lowering and pending removal are cleared. Flows stay.
/// This does not call `DevicePolicyManager`.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle or the generation file cannot
/// be written after a signature has already matched.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn apply_emergency(files_dir: String, signed_reset: Vec<u8>) -> Result<bool, CoreError> {
    let Some(claim_generation) = verified_generation(&files_dir, &signed_reset) else {
        return Ok(false);
    };
    if claim_generation <= read_generation(&files_dir) {
        return Ok(false);
    }
    let mut commitment = stored_commitment(&files_dir)?;
    let Some(lowest) = lowest_level(&commitment) else {
        return Ok(false);
    };
    lowest.clone_into(&mut commitment.active_level_id);
    commitment.pending = None;
    commitment.pending_decommission = None;
    store_commitment(&files_dir, commitment)?;
    write_generation(&files_dir, claim_generation)?;
    Ok(true)
}

fn verified_generation(files_dir: &str, blob: &[u8]) -> Option<i64> {
    if blob.len() < 64 {
        return None;
    }
    let public = read_pin(files_dir)?;
    let (signature, message) = blob.split_at(64);
    let claim = open_emergency(&public, message, signature).ok()?;
    if claim.generation <= 0 {
        return None;
    }
    Some(claim.generation)
}

fn lowest_level(commitment: &Commitment) -> Option<String> {
    commitment
        .levels
        .iter()
        .filter(|level| !level.id.is_empty())
        .min_by_key(|level| level.rank)
        .map(|level| level.id.clone())
}

fn read_pin(files_dir: &str) -> Option<[u8; 32]> {
    let bytes = std::fs::read(Path::new(files_dir).join(ADMIN_PUB)).ok()?;
    bytes.try_into().ok()
}

fn read_generation(files_dir: &str) -> i64 {
    let Ok(bytes) = std::fs::read(Path::new(files_dir).join(GENERATION_FILE)) else {
        return 0;
    };
    let Ok(wide) = <[u8; 8]>::try_from(bytes) else {
        return 0;
    };
    i64::from_be_bytes(wide)
}

fn write_generation(files_dir: &str, generation: i64) -> Result<(), CoreError> {
    let path = Path::new(files_dir).join(GENERATION_FILE);
    std::fs::write(&path, generation.to_be_bytes()).map_err(|error| CoreError::Store {
        reason: error.to_string(),
    })
}

fn transition(error: DecommissionError) -> CoreError {
    CoreError::Transition {
        reason: error.as_str().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_crypto::{RelayKey, emergency_message};
    use lockin_proto::commitment::v1::{CommitmentLevel, PendingLowering};
    use lockin_proto::policy::v1::Flow;
    use lockin_proto::sync::v1::PolicyBundle;

    use crate::startup::{DEMO_LEVEL_ID, OFF_LEVEL_ID, device_startup_bundle};

    const NOW: i64 = 1_700_000_000_000;

    fn dir(name: &str) -> String {
        let path =
            std::env::temp_dir().join(format!("lockin-decommission-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("dir");
        path.to_str().expect("utf8").to_owned()
    }

    fn level(id: &str, rank: i32, minutes: i32) -> CommitmentLevel {
        CommitmentLevel {
            id: id.to_owned(),
            rank,
            decommission_delay_minutes: minutes,
            ..CommitmentLevel::default()
        }
    }

    fn seed(path: &str, commitment: Commitment, flow_id: &str) {
        let bundle = PolicyBundle {
            flows: vec![Flow {
                id: flow_id.to_owned(),
                enabled: true,
                ..Flow::default()
            }],
            commitment: Some(commitment),
            ..PolicyBundle::default()
        };
        crate::flow_edit::write_bundle(Path::new(path), &bundle.encode_to_vec()).expect("seed");
    }

    fn phone(minutes: i32) -> Commitment {
        Commitment {
            active_level_id: DEMO_LEVEL_ID.to_owned(),
            levels: vec![level(OFF_LEVEL_ID, 0, 0), level(DEMO_LEVEL_ID, 1, minutes)],
            pending: Some(PendingLowering {
                to_level_id: OFF_LEVEL_ID.to_owned(),
                requested_at_unix_ms: NOW,
                eligible_at_unix_ms: NOW + 60_000,
            }),
            ..Commitment::default()
        }
    }

    fn decode_file(path: &str) -> Commitment {
        let bytes = crate::flow_edit::read_bundle(Path::new(path)).expect("file");
        PolicyBundle::decode(bytes.as_slice())
            .expect("bundle")
            .commitment
            .unwrap_or_default()
    }

    fn empty_proof(now: i64) -> AlarmUnlock {
        AlarmUnlock {
            passphrase: String::new(),
            sentence: String::new(),
            grant: Vec::new(),
            buddy_linked: false,
            now_unix_ms: now,
            trusted_secret: String::new(),
            utc_offset_minutes: 0,
            route_id: String::new(),
            typed: String::new(),
        }
    }

    #[test]
    fn the_pending_record_survives_a_fresh_decode_and_startup() {
        let path = dir("keep");
        seed(&path, phone(60), "notes");
        assert_eq!(
            request_stored_decommission(path.clone(), empty_proof(NOW)).expect("request"),
            0
        );
        let from_file = decode_file(&path);
        let pending = from_file.pending_decommission.expect("on disk");
        assert_eq!(pending.eligible_at_unix_ms, NOW + 60 * 60_000);
        assert_eq!(from_file.active_level_id, DEMO_LEVEL_ID);

        let started = device_startup_bundle(
            path.clone(),
            "Google".to_owned(),
            "Pixel 9".to_owned(),
            "com.android.settings".to_owned(),
            NOW,
        )
        .expect("startup");
        let kept = PolicyBundle::decode(started.as_slice())
            .expect("startup bundle")
            .commitment
            .expect("commitment");
        assert_eq!(
            kept.pending_decommission.expect("kept").eligible_at_unix_ms,
            pending.eligible_at_unix_ms
        );
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_wrong_passphrase_does_not_record_removal() {
        use lockin_proto::commitment::v1::{BarrierStack, PasswordPath, UnlockPath, unlock_path};

        let path = dir("barrier");
        let salt = [7_u8; 16];
        let hash = lockin_crypto::hash_password(b"secret", &salt).expect("hash");
        let mut locked = phone(60);
        for level in &mut locked.levels {
            if level.id == DEMO_LEVEL_ID {
                level.unlock = Some(BarrierStack {
                    paths: vec![UnlockPath {
                        id: "passphrase".to_owned(),
                        kind: Some(unlock_path::Kind::Password(PasswordPath {
                            salt: salt.to_vec(),
                            hash: hash.to_vec(),
                            lockout_after_failures: 5,
                            lockout_minutes: 15,
                        })),
                    }],
                    ..BarrierStack::default()
                });
            }
        }
        seed(&path, locked, "notes");
        let err = request_stored_decommission(path.clone(), empty_proof(NOW)).expect_err("refused");
        assert!(matches!(
            err,
            CoreError::Transition { reason } if reason == "passphrase_required" || reason == "wrong_passphrase"
        ));
        assert!(decode_file(&path).pending_decommission.is_none());
        let mut ok = empty_proof(NOW);
        ok.passphrase = "secret".to_owned();
        assert_eq!(
            request_stored_decommission(path.clone(), ok).expect("ok"),
            0
        );
        assert!(decode_file(&path).pending_decommission.is_some());
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn emergency_apply_drops_the_level_and_ignores_a_repeat() {
        let path = dir("reset");
        seed(&path, phone(60), "notes");
        let key = RelayKey::generate();
        std::fs::write(Path::new(&path).join(ADMIN_PUB), key.public_key()).expect("pin");
        let message = emergency_message(4, "482913", 9);
        let mut blob = key.sign(&message).to_vec();
        blob.extend_from_slice(&message);

        assert!(apply_emergency(path.clone(), blob.clone()).expect("apply"));
        let bundle = PolicyBundle::decode(
            crate::flow_edit::read_bundle(Path::new(&path))
                .expect("file")
                .as_slice(),
        )
        .expect("bundle");
        let commitment = bundle.commitment.expect("commitment");
        assert_eq!(commitment.active_level_id, OFF_LEVEL_ID);
        assert!(commitment.pending.is_none());
        assert!(commitment.pending_decommission.is_none());
        assert_eq!(bundle.flows.len(), 1);
        assert_eq!(bundle.flows[0].id, "notes");

        let raised = Commitment {
            active_level_id: DEMO_LEVEL_ID.to_owned(),
            ..commitment
        };
        store_commitment(&path, raised).expect("raise");
        assert!(!apply_emergency(path.clone(), blob).expect("repeat"));
        assert_eq!(decode_file(&path).active_level_id, DEMO_LEVEL_ID);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn a_bad_signature_leaves_the_active_level_alone() {
        let path = dir("bad");
        seed(&path, phone(15), "notes");
        let key = RelayKey::generate();
        std::fs::write(Path::new(&path).join(ADMIN_PUB), key.public_key()).expect("pin");
        let message = emergency_message(2, "111111", 9);
        let mut blob = vec![0_u8; 64];
        blob.extend_from_slice(&message);
        assert!(!apply_emergency(path.clone(), blob).expect("bad"));
        assert!(!apply_emergency(path.clone(), Vec::new()).expect("empty"));
        assert_eq!(decode_file(&path).active_level_id, DEMO_LEVEL_ID);

        let zero = emergency_message(0, "111111", 9);
        let mut zero_blob = key.sign(&zero).to_vec();
        zero_blob.extend_from_slice(&zero);
        assert!(!apply_emergency(path.clone(), zero_blob).expect("zero"));
        assert_eq!(decode_file(&path).active_level_id, DEMO_LEVEL_ID);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn no_pin_does_not_apply() {
        let path = dir("nopin");
        seed(&path, phone(15), "notes");
        let key = RelayKey::generate();
        let message = emergency_message(2, "111111", 9);
        let mut blob = key.sign(&message).to_vec();
        blob.extend_from_slice(&message);
        assert!(!apply_emergency(path.clone(), blob).expect("no pin"));
        assert_eq!(decode_file(&path).active_level_id, DEMO_LEVEL_ID);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn extra_decommission_layer_edits_only_when_off_and_enforces_multi_way_routes() {
        use lockin_proto::commitment::v1::{
            PasswordPath, PhrasePath, SecretPlain, UnlockPath, UnlockRoute, unlock_path,
        };

        let path = dir("extra-layer");
        let mut off_commitment = phone(0);
        off_commitment.active_level_id = OFF_LEVEL_ID.to_owned();
        seed(&path, off_commitment, "notes");

        // Build a 2-way (OR) DO unlock plan while protection is off.
        let plan = ProtectionUnlockPlan {
            lower_delay_minutes: 30,
            stack: Some(BarrierStack {
                routes: vec![
                    UnlockRoute {
                        id: "way-1".to_owned(),
                        steps: vec![UnlockPath {
                            id: "way-1.passphrase".to_owned(),
                            kind: Some(unlock_path::Kind::Password(PasswordPath::default())),
                        }],
                    },
                    UnlockRoute {
                        id: "way-2".to_owned(),
                        steps: vec![UnlockPath {
                            id: "way-2.phrase".to_owned(),
                            kind: Some(unlock_path::Kind::Phrase(PhrasePath {
                                phrase: "device owner stays locked".to_owned(),
                            })),
                        }],
                    },
                ],
                ..BarrierStack::default()
            }),
            secrets: vec![SecretPlain {
                path_id: "way-1.passphrase".to_owned(),
                text: "extra-pass-1234".to_owned(),
            }],
        };

        save_decommission_protection_plan(path.clone(), plan.encode_to_vec(), false, NOW)
            .expect("save while off");
        let saved = decode_file(&path);
        let level = saved.levels.iter().find(|l| l.id == OFF_LEVEL_ID).unwrap();
        assert_eq!(level.decommission_delay_minutes, 30);
        assert_eq!(level.decommission_unlock.as_ref().unwrap().routes.len(), 2);

        // Raises to active general protection: now editing DO protection is refused with already_on.
        let mut raised = saved;
        raised.active_level_id = DEMO_LEVEL_ID.to_owned();
        for lvl in &mut raised.levels {
            if lvl.id == DEMO_LEVEL_ID {
                lvl.lower_delay_minutes = 15;
                lvl.unlock = Some(BarrierStack {
                    paths: vec![UnlockPath {
                        id: "primary-pass".to_owned(),
                        kind: Some(unlock_path::Kind::Password(
                            crate::protection::password_unlock("primary-secret-1")
                                .unwrap()
                                .kind
                                .and_then(|k| match k {
                                    unlock_path::Kind::Password(p) => Some(p),
                                    _ => None,
                                })
                                .unwrap(),
                        )),
                    }],
                    ..BarrierStack::default()
                });
            }
        }
        store_commitment(&path, raised).expect("raise");

        let refused_edit =
            save_decommission_protection_plan(path.clone(), Vec::new(), true, NOW + 10)
                .expect_err("cannot edit while protection is on");
        assert!(matches!(refused_edit, CoreError::Transition { reason } if reason == "already_on"));

        // Stage 1 verification checks primary proof cleanly before Stage 2.
        let mut primary = empty_proof(NOW);
        primary.passphrase = "primary-secret-1".to_owned();
        assert_eq!(
            verify_stored_barrier(path.clone(), primary.clone()).expect("stage 1"),
            0
        );

        // Missing Stage 2 extra proof fails.
        let missing = request_stored_decommission_layered(
            path.clone(),
            primary.clone(),
            empty_unlock(NOW, 0),
        )
        .expect_err("requires extra route");
        assert!(matches!(missing, CoreError::Transition { reason } if reason == "choose_route"));

        // Way 2 (custom phrase) passes Stage 2 and stamps primary 15 + extra 30 = 45 minute wait.
        let mut extra = empty_unlock(NOW, 0);
        extra.route_id = "way-2".to_owned();
        extra.sentence = "device owner stays locked".to_owned();
        assert_eq!(
            request_stored_decommission_layered(path.clone(), primary, extra).expect("passes"),
            0
        );
        assert_eq!(
            decode_file(&path)
                .pending_decommission
                .unwrap()
                .eligible_at_unix_ms,
            NOW + 45 * 60_000
        );

        // Turn primary off and clear extra DO protection.
        let mut back_off = decode_file(&path);
        back_off.pending_decommission = None;
        back_off.active_level_id = OFF_LEVEL_ID.to_owned();
        store_commitment(&path, back_off).expect("off");
        save_decommission_protection_plan(path.clone(), Vec::new(), true, NOW + 20)
            .expect("clear while off");
        let cleared = decode_file(&path);
        assert!(
            cleared
                .levels
                .iter()
                .all(|l| l.decommission_delay_minutes == 0 && l.decommission_unlock.is_none())
        );
        let _ = std::fs::remove_dir_all(&path);
    }
}
