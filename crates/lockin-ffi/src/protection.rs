//! Turning device protection on and off from the app.
//!
//! On raises the stored commitment to the device lock with the unlock the user picked. The
//! passphrase and a trusted person's secret are hashed here with Argon2id under a random
//! salt. A sentence is stored as the phrase itself. Off accepts that secret on its own, or
//! the passphrase, then the sentence, then the buddy path. A buddy path passes only for a
//! signed protection approval. A grant that exists only in the phone ledger does not.
//! With no linked buddy that path is skipped. Strikes are saved. A
//! trusted-person miss and a sentence miss do not count as a passphrase failure.

use prost::Message;

use lockin_policy::{UnlockProgress, stacked_route_delay};
use lockin_proto::commitment::v1::{BarrierStack, UnlockPath, UnlockRoute, WaitPath, unlock_path};

use crate::CoreError;
use crate::bundle_store::{store_commitment, stored_commitment};
use crate::startup::DEMO_LEVEL_ID;

#[path = "protection_off.rs"]
mod protection_off;
#[path = "protection_prove.rs"]
mod protection_prove;
#[path = "protection_stack.rs"]
mod protection_stack;
#[path = "protection_status.rs"]
mod protection_status;

pub use protection_off::{
    prove_barrier, release_held_app, release_held_nfc, release_held_qr, request_protection_off,
};
pub(crate) use protection_prove::{
    blocks_generic_lower, needs_passphrase, needs_trusted_secret, prove_stack, qr_is_alone,
};
pub(crate) use protection_stack::{
    Line, Phrase, active_level, active_unlock, buddy_needed, device_shaped, hash_secret,
    lower_target_id, protection_clock, protection_instant,
};
#[cfg(test)]
pub(crate) use protection_stack::{date_time_locked, password_unlock};
pub(crate) use protection_status::{
    load_strikes, passphrase_status, phrase_status, refused, save_strikes,
};

use protection_stack::{buddy_proof_passes, has_buddy, take_route, unlock_stack};
use protection_status::{SecretMatch, trusted_paths, trusted_secret_status};

#[cfg(test)]
pub(crate) use crate::startup::OFF_LEVEL_ID;
#[cfg(test)]
pub(crate) use lockin_proto::commitment::v1::{Commitment, TypedTextPath, window_path};
#[cfg(test)]
pub(crate) use protection_stack::password_paths;
#[cfg(test)]
pub(crate) use protection_status::decode_strikes;

/// Unlock path id for the passphrase.
pub const PASSPHRASE_PATH_ID: &str = "passphrase";

/// Unlock path id for the custom sentence.
pub const PHRASE_PATH_ID: &str = "phrase";

/// Unlock path id for a trusted person's secret.
pub const TRUSTED_PERSON_PATH_ID: &str = "trusted-person";

/// Unlock path id for buddy approval.
pub const BUDDY_PATH_ID: &str = "buddy";
const TYPED_TEXT_PATH_ID: &str = "typed-text";

/// Unlock path id for a wait step on a protection route.
pub const WAIT_PATH_ID: &str = "wait";

/// Minutes the relay must stay down before the offline stack replaces a linked buddy.
const OFFLINE_AFTER_MINUTES: i32 = 15;

/// Wait on that offline stack, after the passphrase when one was set.
const OFFLINE_WAIT_MINUTES: i32 = 60;

const OFFLINE_WAIT_PATH_ID: &str = "offline-wait";

/// Route id for a protection wait. One route, ordered steps, not a second combinator.
pub const WAIT_ROUTE_ID: &str = "wait";

pub(crate) const MIN_PASSPHRASE_CHARS: usize = 8;
pub(crate) const MIN_SENTENCE_CHARS: usize = 12;
pub(crate) const MAX_SENTENCE_CHARS: usize = 3000;
pub(crate) const MIN_TRUSTED_CHARS: usize = 8;
pub(crate) const MIN_TYPED_LENGTH: i32 = 64;
pub(crate) const MAX_TYPED_LENGTH: i32 = 3072;
pub(crate) const MAX_DELAY_MINUTES: i32 = 7 * 24 * 60;
pub(crate) const LOCKOUT_AFTER_FAILURES: i32 = 5;
pub(crate) const LOCKOUT_MINUTES: i32 = 15;
const STRIKES_NAME: &str = "policy_passphrase_strikes";

/// Raises the stored commitment to the device lock with this unlock and returns it.
///
/// An empty `passphrase` adds no passphrase path. An empty `sentence` adds no phrase path.
/// An empty `trusted_secret` adds no trusted-person path. `delay_minutes` is clamped to a week.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on`, `short_passphrase` or
/// `short_trusted_secret` (under eight characters), `empty_sentence`, `short_sentence` (under
/// twelve characters), `long_sentence` (over 3000), `typed_length` (not 0 and outside 64 to
/// 3072), `no_barrier` (no passphrase, no sentence, no random line, no trusted secret, no
/// buddy, no wait), or a raise refusal.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
#[allow(clippy::too_many_arguments)]
pub fn turn_on_protection(
    files_dir: String,
    passphrase: String,
    sentence: String,
    buddy: bool,
    delay_minutes: i32,
    now_unix_ms: i64,
    trusted_secret: String,
    utc_offset_minutes: i32,
    passphrase_window_start: i32,
    passphrase_window_end: i32,
    passphrase_window_days: i32,
    buddy_window_start: i32,
    buddy_window_end: i32,
    buddy_window_days: i32,
    typed_length: i32,
) -> Result<Vec<u8>, CoreError> {
    let mut commitment = device_shaped(stored_commitment(&files_dir)?);
    if crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_on"));
    }
    let delay = delay_minutes.clamp(0, MAX_DELAY_MINUTES);
    let _ = utc_offset_minutes;
    if typed_length != 0 && !(MIN_TYPED_LENGTH..=MAX_TYPED_LENGTH).contains(&typed_length) {
        return Err(refused("typed_length"));
    }
    let unlock = unlock_stack(
        passphrase.trim(),
        &sentence,
        buddy,
        trusted_secret.trim(),
        passphrase_window_start,
        passphrase_window_end,
        passphrase_window_days,
        buddy_window_start,
        buddy_window_end,
        buddy_window_days,
        typed_length,
    )?;
    if unlock.paths.is_empty() && delay == 0 {
        return Err(refused("no_barrier"));
    }
    for level in &mut commitment.levels {
        if level.id == DEMO_LEVEL_ID {
            level.unlock = Some(unlock.clone());
            level.lower_delay_minutes = delay;
        }
    }
    let raised = lockin_policy::raise(&commitment, DEMO_LEVEL_ID, now_unix_ms)
        .map_err(|error| refused(error.as_str()))?;
    crate::typed_challenge::clear_typed_challenge(&files_dir);
    store_commitment(&files_dir, raised.clone())?;
    Ok(raised.encode_to_vec())
}

/// Raises to the device lock with one route whose last step is a wait.
///
/// `alone` stores only that wait. Otherwise the passphrase, sentence, trusted secret, and
/// buddy path are the earlier steps, in that order. `lower_delay_minutes` stays 0 so the
/// route wait is not added on top of the level delay. The setup chips stay on
/// [`turn_on_protection`].
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on`, `no_wait`, `wait_alone`, or the same
/// passphrase, sentence, and trusted refusals as [`turn_on_protection`].
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
#[allow(clippy::too_many_arguments)]
pub fn turn_on_protection_route(
    files_dir: String,
    passphrase: String,
    sentence: String,
    buddy: bool,
    wait_minutes: i32,
    now_unix_ms: i64,
    trusted_secret: String,
    alone: bool,
    typed_length: i32,
) -> Result<Vec<u8>, CoreError> {
    let mut commitment = device_shaped(stored_commitment(&files_dir)?);
    if crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_on"));
    }
    let minutes = wait_minutes.clamp(0, MAX_DELAY_MINUTES);
    if minutes == 0 {
        return Err(refused("no_wait"));
    }
    if typed_length != 0 && !(MIN_TYPED_LENGTH..=MAX_TYPED_LENGTH).contains(&typed_length) {
        return Err(refused("typed_length"));
    }
    let passphrase = passphrase.trim();
    let trusted = trusted_secret.trim();
    if alone
        && (!passphrase.is_empty()
            || !sentence.trim().is_empty()
            || buddy
            || !trusted.is_empty()
            || typed_length != 0)
    {
        return Err(refused("wait_alone"));
    }
    let mut steps = if alone {
        Vec::new()
    } else {
        unlock_stack(
            passphrase,
            &sentence,
            buddy,
            trusted,
            -1,
            0,
            0,
            -1,
            0,
            0,
            typed_length,
        )?
        .paths
    };
    steps.push(UnlockPath {
        id: WAIT_PATH_ID.to_owned(),
        kind: Some(unlock_path::Kind::Wait(WaitPath { minutes })),
    });
    let unlock = BarrierStack {
        routes: vec![UnlockRoute {
            id: WAIT_ROUTE_ID.to_owned(),
            steps,
        }],
        ..BarrierStack::default()
    };
    stacked_route_delay(&unlock, 0).map_err(|error| refused(error.as_str()))?;
    for level in &mut commitment.levels {
        if level.id == DEMO_LEVEL_ID {
            level.unlock = Some(unlock.clone());
            level.lower_delay_minutes = 0;
        }
    }
    let raised = lockin_policy::raise(&commitment, DEMO_LEVEL_ID, now_unix_ms)
        .map_err(|error| refused(error.as_str()))?;
    crate::typed_challenge::clear_typed_challenge(&files_dir);
    store_commitment(&files_dir, raised.clone())?;
    Ok(raised.encode_to_vec())
}

/// True when `passphrase` passes every passphrase path on the active level, or there is none.
///
/// A wrong passphrase is counted and the count is saved. A lockout counts as not passing.
///
/// # Errors
///
/// Returns [`CoreError::Store`] or [`CoreError::Decode`] when the bundle cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn check_protection_passphrase(
    files_dir: String,
    passphrase: String,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    route_id: String,
) -> Result<bool, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) =
        protection_clock(&commitment, &files_dir, now_unix_ms, utc_offset_minutes);
    let Some(stack) = active_unlock(&commitment) else {
        return Ok(true);
    };
    let Some(stack) = take_route(stack, route_id.trim())? else {
        return Ok(false);
    };
    if crate::qr_key::qr_routes_all_mixed(&stack) {
        return Err(refused("mixed_qr"));
    }
    if qr_is_alone(&stack) {
        return Err(refused("qr_required"));
    }
    if crate::nfc_key::nfc_refuses_passphrase_off(&stack) {
        return Err(refused("nfc_required"));
    }
    let mut progress = load_strikes(&files_dir);
    let status = passphrase_status(
        &stack,
        passphrase.trim(),
        now,
        utc_offset_minutes,
        &mut progress,
    );
    save_strikes(&files_dir, &progress)?;
    Ok(matches!(status, Phrase::Pass))
}

/// True when the active level has no phrase path, or `sentence` matches it after trimming.
///
/// A wrong sentence is not stored and does not change passphrase failures.
///
/// # Errors
///
/// Returns [`CoreError::Store`] or [`CoreError::Decode`] when the bundle cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn check_protection_phrase(
    files_dir: String,
    sentence: String,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    route_id: String,
) -> Result<bool, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) =
        protection_clock(&commitment, &files_dir, now_unix_ms, utc_offset_minutes);
    let Some(stack) = active_unlock(&commitment) else {
        return Ok(true);
    };
    let Some(stack) = take_route(stack, route_id.trim())? else {
        return Ok(false);
    };
    Ok(matches!(
        phrase_status(&stack, sentence.trim(), now, utc_offset_minutes),
        Line::Pass
    ))
}

/// True when `secret` matches the trusted-person path on the active level, or there is none.
///
/// A miss is not stored and does not change passphrase failures.
///
/// # Errors
///
/// Returns [`CoreError::Store`] or [`CoreError::Decode`] when the bundle cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn check_trusted_secret(
    files_dir: String,
    secret: String,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    route_id: String,
) -> Result<bool, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) =
        protection_clock(&commitment, &files_dir, now_unix_ms, utc_offset_minutes);
    let Some(stack) = active_unlock(&commitment) else {
        return Ok(true);
    };
    let Some(stack) = take_route(stack, route_id.trim())? else {
        return Ok(false);
    };
    if trusted_paths(&stack).next().is_none() {
        return Ok(true);
    }
    let secret = secret.trim();
    if secret.is_empty() {
        return Ok(false);
    }
    let mut progress = UnlockProgress::default();
    Ok(matches!(
        trusted_secret_status(&stack, secret, now, utc_offset_minutes, &mut progress),
        SecretMatch::Hit
    ))
}

/// True when `proof` is a signed approval that covers the buddy path right now.
///
/// The signer list inside the proof is not trusted. Paired keys come from the
/// local signer file. A grant encoded by the phone ledger is false. A night-pass
/// approval is false. No buddy path on the active level is false.
#[uniffi::export]
#[must_use]
#[allow(clippy::needless_pass_by_value)]
pub fn check_buddy_proof(
    files_dir: String,
    proof: Vec<u8>,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> bool {
    let Ok(commitment) = stored_commitment(&files_dir) else {
        return false;
    };
    let (now, utc_offset_minutes) =
        protection_clock(&commitment, &files_dir, now_unix_ms, utc_offset_minutes);
    let Some(stack) = active_unlock(&commitment) else {
        return false;
    };
    has_buddy(stack, false)
        && buddy_proof_passes(&files_dir, stack, &proof, now, utc_offset_minutes)
}

#[cfg(test)]
#[path = "protection_tests.rs"]
pub(crate) mod tests;
