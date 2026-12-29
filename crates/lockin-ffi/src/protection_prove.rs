//! Proving a protection stack or one named route without changing the saved unlock.
//!
//! A route wait is returned in minutes. Lowering writes the pending delay, or
//! finishes it in the same write when that delay is already over.

use lockin_policy::{UnlockProgress, stacked_route_delay};
use lockin_proto::commitment::v1::{
    BarrierStack, Commitment, UnlockPath, UnlockRoute, unlock_path,
};
use prost::Message;

use crate::CoreError;
use crate::bundle_store::store_commitment;

use super::protection_stack::{active_unlock, lower_target_id, password_paths};
use super::protection_status::{
    SecretMatch, accept_offline, accept_trusted_or_passphrase, armed_protection_offline,
    load_strikes, refused, save_strikes, trusted_paths, trusted_secret_status,
};

/// Evaluates any [`BarrierStack`] without altering the active level.
///
/// Used both for primary protection barriers and the dedicated Device Owner barrier.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn prove_stack(
    files_dir: &str,
    stack: Option<&BarrierStack>,
    passphrase: &str,
    sentence: &str,
    grant: &[u8],
    buddy_linked: bool,
    now_unix_ms: i64,
    trusted_secret: &str,
    utc_offset_minutes: i32,
    route_id: &str,
    typed: &str,
    typed_slot: &str,
    consume_typed: bool,
) -> Result<Option<i32>, CoreError> {
    if !route_id.is_empty() {
        return prove_stack_route(
            files_dir,
            stack,
            passphrase,
            sentence,
            grant,
            buddy_linked,
            now_unix_ms,
            trusted_secret,
            utc_offset_minutes,
            route_id,
            typed,
            typed_slot,
            consume_typed,
        );
    }
    if let Some(stack) = stack {
        match stack.routes.as_slice() {
            [only] => {
                let id = only.id.clone();
                return prove_stack_route(
                    files_dir,
                    Some(stack),
                    passphrase,
                    sentence,
                    grant,
                    buddy_linked,
                    now_unix_ms,
                    trusted_secret,
                    utc_offset_minutes,
                    &id,
                    typed,
                    typed_slot,
                    consume_typed,
                );
            }
            [_, ..] => return Err(refused("choose_route")),
            [] => {}
        }
    }
    if let Some(stack) = stack {
        if crate::qr_key::qr_routes_all_mixed(stack) {
            return Err(refused("mixed_qr"));
        }
        if qr_is_alone(stack) {
            return Err(refused("qr_required"));
        }
        if crate::nfc_key::nfc_refuses_passphrase_off(stack) {
            return Err(refused("nfc_required"));
        }
        let mut progress = load_strikes(files_dir);
        let lost = crate::relay_note::lost_at(files_dir)?;
        let offline = armed_protection_offline(stack, buddy_linked, lost, now_unix_ms);
        let gate = if let Some(offline) = offline {
            accept_offline(
                files_dir,
                offline,
                passphrase,
                trusted_secret,
                stack,
                now_unix_ms,
                utc_offset_minutes,
                lost,
                &mut progress,
            )
        } else {
            accept_trusted_or_passphrase(
                files_dir,
                stack,
                passphrase,
                sentence,
                trusted_secret,
                grant,
                buddy_linked,
                false,
                now_unix_ms,
                utc_offset_minutes,
                &mut progress,
            )
        };
        save_strikes(files_dir, &progress)?;
        gate?;
        let trusted_hit = !trusted_secret.is_empty()
            && matches!(
                trusted_secret_status(
                    stack,
                    trusted_secret,
                    now_unix_ms,
                    utc_offset_minutes,
                    &mut UnlockProgress::default(),
                ),
                SecretMatch::Hit
            );
        if offline.is_none() && !trusted_hit {
            crate::typed_challenge::require_typed_slot(
                files_dir,
                stack,
                typed,
                now_unix_ms,
                utc_offset_minutes,
                typed_slot,
                consume_typed,
            )?;
        }
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn prove_stack_route(
    files_dir: &str,
    stack: Option<&BarrierStack>,
    passphrase: &str,
    sentence: &str,
    grant: &[u8],
    buddy_linked: bool,
    now_unix_ms: i64,
    trusted_secret: &str,
    utc_offset_minutes: i32,
    route_id: &str,
    typed: &str,
    typed_slot: &str,
    consume_typed: bool,
) -> Result<Option<i32>, CoreError> {
    let stack = stack.ok_or_else(|| refused("unknown_route"))?;
    let route = stack
        .routes
        .iter()
        .find(|route| route.id == route_id)
        .ok_or_else(|| refused("unknown_route"))?;
    if crate::qr_key::route_mixes_qr(route) {
        return Err(refused("mixed_qr"));
    }
    if crate::qr_key::route_is_only_qr(route) {
        return Err(refused("qr_required"));
    }
    if route_has_nfc(route) {
        return Err(refused("nfc_required"));
    }
    if route.steps.is_empty()
        || route
            .steps
            .iter()
            .any(crate::protection_routes::step_unresolved)
    {
        return Err(refused("unresolved_step"));
    }
    let wait_minutes = route_wait_minutes(route);
    let chosen = BarrierStack {
        paths: steps_except_wait(route),
        escalation_minutes: stack.escalation_minutes,
        escalation_window_days: stack.escalation_window_days,
        ..BarrierStack::default()
    };
    let mut progress = load_strikes(files_dir);
    let gate = accept_trusted_or_passphrase(
        files_dir,
        &chosen,
        passphrase,
        sentence,
        trusted_secret,
        grant,
        buddy_linked,
        true,
        now_unix_ms,
        utc_offset_minutes,
        &mut progress,
    );
    save_strikes(files_dir, &progress)?;
    gate?;
    let trusted_hit = !trusted_secret.is_empty()
        && matches!(
            trusted_secret_status(
                &chosen,
                trusted_secret,
                now_unix_ms,
                utc_offset_minutes,
                &mut UnlockProgress::default(),
            ),
            SecretMatch::Hit
        );
    if !trusted_hit {
        crate::typed_challenge::require_typed_slot(
            files_dir,
            &chosen,
            typed,
            now_unix_ms,
            utc_offset_minutes,
            typed_slot,
            consume_typed,
        )?;
    }
    Ok(wait_minutes)
}

/// Turns protection off through one named route. That route's steps are an ordered AND.
#[allow(clippy::too_many_arguments)]
pub(crate) fn route_off(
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
    target_level_id: &str,
) -> Result<Vec<u8>, CoreError> {
    let stack = active_unlock(commitment).ok_or_else(|| refused("unknown_route"))?;
    let route = stack
        .routes
        .iter()
        .find(|route| route.id == route_id)
        .ok_or_else(|| refused("unknown_route"))?;
    if crate::qr_key::route_mixes_qr(route) {
        return Err(refused("mixed_qr"));
    }
    if crate::qr_key::route_is_only_qr(route) {
        return Err(refused("qr_required"));
    }
    if route_has_nfc(route) {
        return Err(refused("nfc_required"));
    }
    if route.steps.is_empty()
        || route
            .steps
            .iter()
            .any(crate::protection_routes::step_unresolved)
    {
        return Err(refused("unresolved_step"));
    }
    let wait_minutes = route_wait_minutes(route);
    let chosen = BarrierStack {
        paths: steps_except_wait(route),
        escalation_minutes: stack.escalation_minutes,
        escalation_window_days: stack.escalation_window_days,
        ..BarrierStack::default()
    };
    let mut progress = load_strikes(files_dir);
    let gate = accept_trusted_or_passphrase(
        files_dir,
        &chosen,
        passphrase,
        sentence,
        trusted_secret,
        grant,
        buddy_linked,
        true,
        now_unix_ms,
        utc_offset_minutes,
        &mut progress,
    );
    save_strikes(files_dir, &progress)?;
    gate?;
    let trusted_hit = !trusted_secret.is_empty()
        && matches!(
            trusted_secret_status(
                &chosen,
                trusted_secret,
                now_unix_ms,
                utc_offset_minutes,
                &mut UnlockProgress::default(),
            ),
            SecretMatch::Hit
        );
    if !trusted_hit {
        crate::typed_challenge::require_typed(
            files_dir,
            &chosen,
            typed,
            now_unix_ms,
            utc_offset_minutes,
        )?;
    }
    let target = lower_target_id(commitment, target_level_id);
    let lowered = if let Some(minutes) = wait_minutes {
        let delay = commitment
            .levels
            .iter()
            .find(|level| level.id == commitment.active_level_id)
            .map_or(0, |level| level.lower_delay_minutes);
        stacked_route_delay(stack, delay).map_err(|error| refused(error.as_str()))?;
        lockin_policy::request_lower_after(commitment, &target, now_unix_ms, Some(minutes))
            .map_err(|error| refused(error.as_str()))?
    } else {
        lockin_policy::request_lower(commitment, &target, now_unix_ms)
            .map_err(|error| refused(error.as_str()))?
    };
    commit_lowered(files_dir, lowered, now_unix_ms)
}

/// Stores a lowering. A delay that is already over is applied in this same write.
///
/// A wait of zero minutes is eligible at the stamp, so it never sits on disk as a
/// pending lower. A positive delay stays pending until `complete_stored_lower`.
pub(crate) fn commit_lowered(
    files_dir: &str,
    lowered: Commitment,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let finished = match lowered.pending.as_ref() {
        Some(pending) if now_unix_ms >= pending.eligible_at_unix_ms => {
            lockin_policy::complete_lower(&lowered, now_unix_ms)
                .map_err(|error| refused(error.as_str()))?
        }
        _ => lowered,
    };
    store_commitment(files_dir, finished.clone())?;
    Ok(finished.encode_to_vec())
}

fn route_wait_minutes(route: &UnlockRoute) -> Option<i32> {
    route.steps.iter().find_map(|step| match &step.kind {
        Some(unlock_path::Kind::Wait(wait)) => Some(wait.minutes.max(0)),
        _ => None,
    })
}

/// Every non-wait step, including steps configured after a wait.
fn steps_except_wait(route: &UnlockRoute) -> Vec<UnlockPath> {
    route
        .steps
        .iter()
        .filter(|step| !matches!(step.kind, Some(unlock_path::Kind::Wait(_))))
        .cloned()
        .collect()
}

fn route_has_nfc(route: &UnlockRoute) -> bool {
    route
        .steps
        .iter()
        .any(|step| matches!(step.kind, Some(unlock_path::Kind::NfcKey(_))))
}

/// A stored route wait blocks the generic lower, which would use the level delay instead.
pub(crate) fn blocks_generic_lower(commitment: &Commitment) -> Option<&'static str> {
    let wait = active_unlock(commitment).is_some_and(|stack| {
        stack.routes.iter().any(|route| {
            route
                .steps
                .iter()
                .any(|step| matches!(step.kind, Some(unlock_path::Kind::Wait(_))))
        })
    });
    wait.then_some("route_wait")
}

/// True when the only live unlock is a QR key, so an empty passphrase must not clear it.
pub(crate) fn qr_is_alone(stack: &BarrierStack) -> bool {
    if !stack.routes.is_empty() {
        let mut saw = false;
        for route in &stack.routes {
            if crate::qr_key::route_mixes_qr(route) {
                continue;
            }
            if !crate::qr_key::route_is_only_qr(route) {
                return false;
            }
            saw = true;
        }
        return saw;
    }
    crate::qr_key::paths_are_only_qr(&stack.paths)
}

/// True when the active level asks for a passphrase before it can be lowered.
pub(crate) fn needs_passphrase(commitment: &Commitment) -> bool {
    active_unlock(commitment).is_some_and(|stack| password_paths(stack).next().is_some())
}

/// True when the active level stores a trusted person's secret.
pub(crate) fn needs_trusted_secret(commitment: &Commitment) -> bool {
    active_unlock(commitment).is_some_and(|stack| trusted_paths(stack).next().is_some())
}
