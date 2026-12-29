//! Turning protection off and releasing a held app.
//!
//! Off accepts a trusted secret on its own, or the passphrase, then the sentence,
//! then the buddy path. A held-app release proves the same barrier and leaves the
//! active level where it is.

use prost::Message;

use lockin_policy::UnlockProgress;
use lockin_proto::commitment::v1::{AppReleaseGrant, Commitment, Grant, GrantScope, grant_scope};

use crate::CoreError;
use crate::bundle_store::stored_commitment;

use super::protection_prove::{commit_lowered, prove_stack, qr_is_alone, route_off};
use super::protection_stack::{active_level, active_unlock, lower_target_id, protection_clock};
use super::protection_status::{
    SecretMatch, accept_offline, accept_trusted_or_passphrase, armed_protection_offline,
    load_strikes, refused, save_strikes, trusted_secret_status,
};

/// Checks a trusted person's secret, or the buddy grant and the passphrase, then starts the
/// wait down to the lowest level.
///
/// A non-empty `trusted_secret` that matches is enough. The passphrase, the sentence, and
/// the buddy grant are not required. A non-empty secret that does not match is
/// `wrong_trusted_secret` and does not also report a passphrase miss. An empty secret leaves
/// today's passphrase, sentence, and buddy checks. The sentence is checked after the
/// passphrase. A sentence miss is `wrong_sentence` and does not lock out. `grant` is a
/// signed buddy proof. A grant encoded by the phone ledger does not pass, and neither
/// does a night-pass approval. Empty is no approval. `buddy_linked` is false when no
/// buddy is paired, and then a required buddy path is skipped.
///
/// A linked buddy whose relay has been down for `offline_after_minutes` uses the armed
/// offline stack instead: the passphrase, when one was stored, then its wait. A buddy
/// proof does not replace that stack. The level wait still runs after the offline wait.
/// An unarmed clone, including a passphrase-only copy with minutes 0, leaves the buddy
/// check in place. An empty `target_level_id` is the lowest rank. A named id lowers
/// toward that level.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_off`, `buddy_required`, `wrong_passphrase`,
/// `wrong_sentence`, `wrong_typed`, `wrong_trusted_secret`, `locked_out`, `outside_window`,
/// `nfc_required`, or a lowering refusal.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    clippy::too_many_lines
)]
pub fn request_protection_off(
    files_dir: String,
    passphrase: String,
    sentence: String,
    grant: Vec<u8>,
    buddy_linked: bool,
    now_unix_ms: i64,
    trusted_secret: String,
    utc_offset_minutes: i32,
    route_id: String,
    typed: String,
    target_level_id: String,
) -> Result<Vec<u8>, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) =
        protection_clock(&commitment, &files_dir, now_unix_ms, utc_offset_minutes);
    if !crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_off"));
    }
    let picked = route_id.trim();
    if !picked.is_empty() {
        return route_off(
            &files_dir,
            &commitment,
            passphrase.trim(),
            sentence.trim(),
            &grant,
            buddy_linked,
            now,
            trusted_secret.trim(),
            utc_offset_minutes,
            picked,
            typed.trim(),
            target_level_id.trim(),
        );
    }
    if let Some(stack) = active_unlock(&commitment) {
        match stack.routes.as_slice() {
            [only] => {
                let id = only.id.clone();
                return route_off(
                    &files_dir,
                    &commitment,
                    passphrase.trim(),
                    sentence.trim(),
                    &grant,
                    buddy_linked,
                    now,
                    trusted_secret.trim(),
                    utc_offset_minutes,
                    &id,
                    typed.trim(),
                    target_level_id.trim(),
                );
            }
            [_, ..] => return Err(refused("choose_route")),
            [] => {}
        }
    }
    if let Some(stack) = active_unlock(&commitment) {
        if crate::qr_key::qr_routes_all_mixed(stack) {
            return Err(refused("mixed_qr"));
        }
        if qr_is_alone(stack) {
            return Err(refused("qr_required"));
        }
        if crate::nfc_key::nfc_refuses_passphrase_off(stack) {
            return Err(refused("nfc_required"));
        }
        let mut progress = load_strikes(&files_dir);
        let lost = crate::relay_note::lost_at(&files_dir)?;
        let offline = armed_protection_offline(stack, buddy_linked, lost, now);
        let gate = if let Some(offline) = offline {
            accept_offline(
                &files_dir,
                offline,
                passphrase.trim(),
                trusted_secret.trim(),
                stack,
                now,
                utc_offset_minutes,
                lost,
                &mut progress,
            )
        } else {
            accept_trusted_or_passphrase(
                &files_dir,
                stack,
                passphrase.trim(),
                sentence.trim(),
                trusted_secret.trim(),
                &grant,
                buddy_linked,
                false,
                now,
                utc_offset_minutes,
                &mut progress,
            )
        };
        save_strikes(&files_dir, &progress)?;
        gate?;
        let trusted_hit = !trusted_secret.trim().is_empty()
            && matches!(
                trusted_secret_status(
                    stack,
                    trusted_secret.trim(),
                    now,
                    utc_offset_minutes,
                    &mut UnlockProgress::default(),
                ),
                SecretMatch::Hit
            );
        if offline.is_none() && !trusted_hit {
            crate::typed_challenge::require_typed(
                &files_dir,
                stack,
                &typed,
                now,
                utc_offset_minutes,
            )?;
        }
    }
    let target = lower_target_id(&commitment, &target_level_id);
    let lowered = lockin_policy::request_lower(&commitment, &target, now)
        .map_err(|error| refused(error.as_str()))?;
    commit_lowered(&files_dir, lowered, now)
}

/// Passes the active barrier for one held package. A route wait stamps and returns `waiting`.
///
/// The active level stays where it is. A later matching rule can still block the package.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `not_held`, `category`, `waiting`, `already_off`, or a barrier refusal.
#[uniffi::export]
#[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
pub fn release_held_app(
    files_dir: String,
    app_id: String,
    category: String,
    passphrase: String,
    sentence: String,
    grant: Vec<u8>,
    buddy_linked: bool,
    now_unix_ms: i64,
    trusted_secret: String,
    utc_offset_minutes: i32,
    route_id: String,
    typed: String,
) -> Result<Vec<u8>, CoreError> {
    let app_id = app_id.trim();
    let category = category.trim();
    let dir = std::path::Path::new(&files_dir);
    crate::hold::prepare_release(dir, app_id, category)?;
    let commitment = stored_commitment(&files_dir)?;
    let (now, utc_offset_minutes) =
        protection_clock(&commitment, &files_dir, now_unix_ms, utc_offset_minutes);
    if !crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_off"));
    }
    if let Some(eligible) = crate::hold::release_wait(dir, app_id)? {
        if now < eligible {
            return Err(refused("waiting"));
        }
        return finish_release(&files_dir, app_id, category, now);
    }
    let route_wait = prove_barrier(
        &files_dir,
        &commitment,
        passphrase.trim(),
        sentence.trim(),
        &grant,
        buddy_linked,
        now,
        trusted_secret.trim(),
        utc_offset_minutes,
        route_id.trim(),
        typed.trim(),
    )?;
    let level_wait = active_level(&commitment).map_or(0, |level| level.lower_delay_minutes.max(0));
    let wait_minutes = route_wait.unwrap_or(level_wait);
    if wait_minutes > 0 {
        let eligible = now.saturating_add(i64::from(wait_minutes) * 60_000);
        crate::hold::stamp_release_wait(dir, app_id, eligible)?;
        return Err(refused("waiting"));
    }
    finish_release(&files_dir, app_id, category, now)
}

/// Same release when the level's only path is the NFC tag. Does not lower the level.
///
/// # Errors
///
/// Returns the NFC refusals from [`present_nfc_key`](crate::nfc_key::present_nfc_key), or `not_held` and `category`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn release_held_nfc(
    files_dir: String,
    app_id: String,
    category: String,
    payload: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let app_id = app_id.trim();
    let category = category.trim();
    crate::hold::prepare_release(std::path::Path::new(&files_dir), app_id, category)?;
    let commitment = stored_commitment(&files_dir)?;
    let (now, _) = protection_clock(&commitment, &files_dir, now_unix_ms, 0);
    crate::nfc_key::confirm_nfc(&commitment, &payload, now)?;
    finish_release(&files_dir, app_id, category, now)
}

/// Same release when the level's only path is the QR code. Does not lower the level.
///
/// # Errors
///
/// Returns the QR refusals from [`present_qr_key`](crate::qr_key::present_qr_key), or `not_held` and `category`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn release_held_qr(
    files_dir: String,
    app_id: String,
    category: String,
    payload: String,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let app_id = app_id.trim();
    let category = category.trim();
    crate::hold::prepare_release(std::path::Path::new(&files_dir), app_id, category)?;
    let commitment = stored_commitment(&files_dir)?;
    let (now, _) = protection_clock(&commitment, &files_dir, now_unix_ms, 0);
    crate::qr_key::confirm_qr(&commitment, payload.trim(), now)?;
    finish_release(&files_dir, app_id, category, now)
}

fn finish_release(
    files_dir: &str,
    app_id: &str,
    category: &str,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    crate::hold::release_app(
        files_dir.to_owned(),
        app_id.to_owned(),
        app_release_grant(app_id, now_unix_ms),
        category.to_owned(),
        now_unix_ms,
    )
}

fn app_release_grant(app_id: &str, now_unix_ms: i64) -> Vec<u8> {
    Grant {
        id: format!("app-release-{app_id}"),
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::AppRelease(AppReleaseGrant {
                app_id: app_id.to_owned(),
            })),
        }),
        starts_at_unix_ms: now_unix_ms,
        ends_at_unix_ms: now_unix_ms.saturating_add(60_000),
        ..Grant::default()
    }
    .encode_to_vec()
}

/// The active barrier, without lowering the level. `Some` is a route's wait in minutes.
///
/// # Errors
/// Returns an error when the proof is refused or the saved unlock progress cannot be read.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn prove_barrier(
    files_dir: &str,
    commitment: &Commitment,
    passphrase: &str,
    sentence: &str,
    grant: &[u8],
    buddy_linked: bool,
    now_unix_ms: i64,
    trusted_secret: &str,
    utc_offset_minutes: i32,
    route_id: &str,
    typed: &str,
) -> Result<Option<i32>, CoreError> {
    prove_stack(
        files_dir,
        active_unlock(commitment),
        passphrase,
        sentence,
        grant,
        buddy_linked,
        now_unix_ms,
        trusted_secret,
        utc_offset_minutes,
        route_id,
        typed,
        "",
        true,
    )
}
