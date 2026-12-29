//! Several unlock ways. Any one route passes, and every step in that route has to pass.
//!
//! The level delay is the wait after the chosen way. An empty route is not stored.
//! A step policy would leave unresolved is not stored. `paths` stays the ordered AND
//! when this saver is not used.

use std::collections::HashMap;

use lockin_policy::raise;
use lockin_proto::commitment::v1::{
    BarrierStack, BiometricPath, BuddyPath, PasswordPath, PhrasePath, ProtectionUnlockPlan,
    SecretPlain, TrustedPersonPath, TypedTextPath, UnlockPath, UnlockRoute, WindowPath,
    unlock_path, window_path,
};
use prost::Message;

use crate::CoreError;
use crate::bundle_store::{store_commitment, stored_commitment};
use crate::protection::{
    BUDDY_PATH_ID, LOCKOUT_AFTER_FAILURES, LOCKOUT_MINUTES, MAX_DELAY_MINUTES, MAX_SENTENCE_CHARS,
    MAX_TYPED_LENGTH, MIN_PASSPHRASE_CHARS, MIN_SENTENCE_CHARS, MIN_TRUSTED_CHARS,
    MIN_TYPED_LENGTH, device_shaped, hash_secret, refused,
};
use crate::startup::DEMO_LEVEL_ID;
use crate::typed_challenge::clear_typed_challenge;

/// Raises to the device lock from an encoded [`ProtectionUnlockPlan`].
///
/// Each route is stored as an ordered AND. `lower_delay_minutes` is the wait after whichever
/// route passes. Passphrase and trusted text are hashed and dropped. A sentence is stored
/// as itself.
///
/// # Errors
///
/// Returns [`CoreError::Transition`] with `already_on`, `decode`, `empty_route`,
/// `unresolved_step`, `short_passphrase`, `short_trusted_secret`, `empty_sentence`,
/// `short_sentence`, `long_sentence`, `typed_length`, `no_barrier`, `mixed_qr`, or a raise
/// refusal.
/// Returns [`CoreError::Store`] when the bundle file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn turn_on_protection_ways(
    files_dir: String,
    plan: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let mut commitment = device_shaped(stored_commitment(&files_dir)?);
    if crate::flows::protection_active(Some(&commitment)) {
        return Err(refused("already_on"));
    }
    let decoded = ProtectionUnlockPlan::decode(plan.as_slice()).map_err(|_| refused("decode"))?;
    let delay = decoded.lower_delay_minutes.clamp(0, MAX_DELAY_MINUTES);
    let unlock = materialize(&decoded)?;
    if unlock.routes.is_empty() && delay == 0 {
        return Err(refused("no_barrier"));
    }
    for level in &mut commitment.levels {
        if level.id == DEMO_LEVEL_ID {
            level.unlock = Some(unlock.clone());
            level.lower_delay_minutes = delay;
        }
    }
    let raised =
        raise(&commitment, DEMO_LEVEL_ID, now_unix_ms).map_err(|error| refused(error.as_str()))?;
    clear_typed_challenge(&files_dir);
    store_commitment(&files_dir, raised.clone())?;
    Ok(raised.encode_to_vec())
}

pub(crate) fn materialize(plan: &ProtectionUnlockPlan) -> Result<BarrierStack, CoreError> {
    let secrets = secret_map(&plan.secrets);
    let source = plan.stack.as_ref();
    let mut routes = Vec::new();
    let no_routes: &[UnlockRoute] = &[];
    for route in source.map_or(no_routes, |stack| stack.routes.as_slice()) {
        if route.id.trim().is_empty() {
            return Err(refused("unresolved_step"));
        }
        if route.steps.is_empty() {
            return Err(refused("empty_route"));
        }
        let mut steps = Vec::with_capacity(route.steps.len());
        for step in &route.steps {
            steps.push(fill_step(step, &secrets)?);
        }
        if steps.is_empty() {
            return Err(refused("empty_route"));
        }
        let built = UnlockRoute {
            id: route.id.clone(),
            steps,
        };
        if crate::qr_key::route_mixes_qr(&built) {
            return Err(refused("mixed_qr"));
        }
        routes.push(built);
    }
    Ok(BarrierStack {
        routes,
        ..BarrierStack::default()
    })
}

fn secret_map(secrets: &[SecretPlain]) -> HashMap<&str, &str> {
    let mut map = HashMap::new();
    for secret in secrets {
        if secret.path_id.is_empty() {
            continue;
        }
        map.insert(secret.path_id.as_str(), secret.text.trim());
    }
    map
}

fn fill_step(step: &UnlockPath, secrets: &HashMap<&str, &str>) -> Result<UnlockPath, CoreError> {
    if step.id.is_empty() || step_unresolved(step) {
        return Err(refused("unresolved_step"));
    }
    match &step.kind {
        Some(unlock_path::Kind::Password(_)) => password_step(&step.id, secrets),
        Some(unlock_path::Kind::TrustedPerson(_)) => trusted_step(&step.id, secrets),
        Some(unlock_path::Kind::Phrase(phrase)) => phrase_step(&step.id, &phrase.phrase),
        Some(unlock_path::Kind::TypedText(text)) => typed_step(&step.id, text),
        Some(unlock_path::Kind::Buddy(buddy)) => Ok(buddy_step(buddy)),
        Some(unlock_path::Kind::Window(window)) => window_step(&step.id, window, secrets),
        Some(unlock_path::Kind::Wait(wait)) => Ok(UnlockPath {
            id: step.id.clone(),
            kind: Some(unlock_path::Kind::Wait(*wait)),
        }),
        Some(unlock_path::Kind::QrKey(qr)) => Ok(UnlockPath {
            id: step.id.clone(),
            kind: Some(unlock_path::Kind::QrKey(qr.clone())),
        }),
        Some(unlock_path::Kind::NfcKey(nfc)) => Ok(UnlockPath {
            id: step.id.clone(),
            kind: Some(unlock_path::Kind::NfcKey(nfc.clone())),
        }),
        Some(unlock_path::Kind::Biometric(_)) => Ok(UnlockPath {
            id: step.id.clone(),
            kind: Some(unlock_path::Kind::Biometric(BiometricPath::default())),
        }),
        Some(unlock_path::Kind::Signal(_)) | None => Err(refused("unresolved_step")),
    }
}

fn password_step(id: &str, secrets: &HashMap<&str, &str>) -> Result<UnlockPath, CoreError> {
    let text = require_secret(id, secrets)?;
    if text.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(refused("short_passphrase"));
    }
    let (salt, hash) = hash_secret(text)?;
    Ok(UnlockPath {
        id: id.to_owned(),
        kind: Some(unlock_path::Kind::Password(PasswordPath {
            salt: salt.to_vec(),
            hash: hash.to_vec(),
            lockout_after_failures: LOCKOUT_AFTER_FAILURES,
            lockout_minutes: LOCKOUT_MINUTES,
        })),
    })
}

fn trusted_step(id: &str, secrets: &HashMap<&str, &str>) -> Result<UnlockPath, CoreError> {
    let text = require_secret(id, secrets)?;
    if text.chars().count() < MIN_TRUSTED_CHARS {
        return Err(refused("short_trusted_secret"));
    }
    let (salt, hash) = hash_secret(text)?;
    Ok(UnlockPath {
        id: id.to_owned(),
        kind: Some(unlock_path::Kind::TrustedPerson(TrustedPersonPath {
            salt: salt.to_vec(),
            hash: hash.to_vec(),
        })),
    })
}

fn phrase_step(id: &str, phrase: &str) -> Result<UnlockPath, CoreError> {
    let trimmed = phrase.trim();
    if trimmed.is_empty() {
        return Err(refused("empty_sentence"));
    }
    let chars = trimmed.chars().count();
    if chars < MIN_SENTENCE_CHARS {
        return Err(refused("short_sentence"));
    }
    if chars > MAX_SENTENCE_CHARS {
        return Err(refused("long_sentence"));
    }
    Ok(UnlockPath {
        id: id.to_owned(),
        kind: Some(unlock_path::Kind::Phrase(PhrasePath {
            phrase: trimmed.to_owned(),
        })),
    })
}

fn typed_step(id: &str, text: &TypedTextPath) -> Result<UnlockPath, CoreError> {
    if !text.random
        || !text.custom.is_empty()
        || !(MIN_TYPED_LENGTH..=MAX_TYPED_LENGTH).contains(&text.length)
    {
        return Err(refused("unresolved_step"));
    }
    Ok(UnlockPath {
        id: id.to_owned(),
        kind: Some(unlock_path::Kind::TypedText(text.clone())),
    })
}

/// Buddy grants look up this path id. Every buddy step uses it.
fn buddy_step(buddy: &BuddyPath) -> UnlockPath {
    let min_approvals = if buddy.min_approvals > 0 {
        buddy.min_approvals
    } else {
        1
    };
    UnlockPath {
        id: BUDDY_PATH_ID.to_owned(),
        kind: Some(unlock_path::Kind::Buddy(BuddyPath {
            partnership_ids: buddy.partnership_ids.clone(),
            min_approvals,
        })),
    }
}

fn window_step(
    id: &str,
    window: &WindowPath,
    secrets: &HashMap<&str, &str>,
) -> Result<UnlockPath, CoreError> {
    let Some(method) = window.method.as_ref() else {
        return Err(refused("unresolved_step"));
    };
    let inner = UnlockPath {
        id: id.to_owned(),
        kind: Some(method_kind(method)),
    };
    let filled = fill_step(&inner, secrets)?;
    let Some(kind) = filled.kind else {
        return Err(refused("unresolved_step"));
    };
    let method = match kind {
        unlock_path::Kind::Password(inner) => window_path::Method::Password(inner),
        unlock_path::Kind::Phrase(inner) => window_path::Method::Phrase(inner),
        unlock_path::Kind::TypedText(inner) => window_path::Method::TypedText(inner),
        unlock_path::Kind::QrKey(inner) => window_path::Method::QrKey(inner),
        unlock_path::Kind::NfcKey(inner) => window_path::Method::NfcKey(inner),
        unlock_path::Kind::Wait(inner) => window_path::Method::Wait(inner),
        unlock_path::Kind::Buddy(inner) => window_path::Method::Buddy(inner),
        unlock_path::Kind::TrustedPerson(inner) => window_path::Method::TrustedPerson(inner),
        unlock_path::Kind::Biometric(_) => window_path::Method::Biometric(BiometricPath::default()),
        unlock_path::Kind::Window(_) | unlock_path::Kind::Signal(_) => {
            return Err(refused("unresolved_step"));
        }
    };
    if window.windows.is_empty() {
        return Err(refused("window_days"));
    }
    Ok(UnlockPath {
        id: filled.id,
        kind: Some(unlock_path::Kind::Window(WindowPath {
            windows: window.windows.clone(),
            method: Some(method),
        })),
    })
}

fn method_kind(method: &window_path::Method) -> unlock_path::Kind {
    match method.clone() {
        window_path::Method::Password(inner) => unlock_path::Kind::Password(inner),
        window_path::Method::Phrase(inner) => unlock_path::Kind::Phrase(inner),
        window_path::Method::TypedText(inner) => unlock_path::Kind::TypedText(inner),
        window_path::Method::QrKey(inner) => unlock_path::Kind::QrKey(inner),
        window_path::Method::NfcKey(inner) => unlock_path::Kind::NfcKey(inner),
        window_path::Method::Wait(inner) => unlock_path::Kind::Wait(inner),
        window_path::Method::Signal(inner) => unlock_path::Kind::Signal(inner),
        window_path::Method::Buddy(inner) => unlock_path::Kind::Buddy(inner),
        window_path::Method::TrustedPerson(inner) => unlock_path::Kind::TrustedPerson(inner),
        window_path::Method::Biometric(_) => unlock_path::Kind::Biometric(BiometricPath::default()),
    }
}

fn require_secret<'a>(id: &str, secrets: &'a HashMap<&str, &str>) -> Result<&'a str, CoreError> {
    match secrets.get(id).copied() {
        Some(text) if !text.is_empty() => Ok(text),
        _ => Err(refused("unresolved_step")),
    }
}

/// Policy would stop on this step with [`lockin_policy::BarrierStatus::Unresolved`].
pub(crate) fn step_unresolved(path: &UnlockPath) -> bool {
    match &path.kind {
        None | Some(unlock_path::Kind::Signal(_)) => true,
        Some(unlock_path::Kind::TypedText(text)) => {
            !text.random
                || !text.custom.is_empty()
                || !(MIN_TYPED_LENGTH..=MAX_TYPED_LENGTH).contains(&text.length)
        }
        Some(unlock_path::Kind::Window(window)) => {
            window.method.is_none()
                || window.method.as_ref().is_some_and(|method| {
                    step_unresolved(&UnlockPath {
                        id: path.id.clone(),
                        kind: Some(method_kind(method)),
                    })
                })
        }
        Some(unlock_path::Kind::QrKey(qr)) => qr.key_hash.is_empty(),
        Some(unlock_path::Kind::NfcKey(nfc)) => nfc.tag_hash.is_empty(),
        Some(unlock_path::Kind::Phrase(phrase)) => phrase.phrase.trim().is_empty(),
        Some(
            unlock_path::Kind::Password(_)
            | unlock_path::Kind::Wait(_)
            | unlock_path::Kind::Buddy(_)
            | unlock_path::Kind::TrustedPerson(_)
            | unlock_path::Kind::Biometric(_),
        ) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protection::{needs_passphrase, request_protection_off};
    use crate::startup::OFF_LEVEL_ID;
    use lockin_proto::commitment::v1::Commitment;

    const NOW: i64 = 1_700_000_000_000;

    fn seeded(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lockin-ways-{name}-{}", std::process::id()));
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

    fn plan(routes: Vec<UnlockRoute>, secrets: Vec<SecretPlain>, delay: i32) -> Vec<u8> {
        ProtectionUnlockPlan {
            lower_delay_minutes: delay,
            stack: Some(BarrierStack {
                routes,
                ..BarrierStack::default()
            }),
            secrets,
        }
        .encode_to_vec()
    }

    fn password(id: &str) -> UnlockPath {
        UnlockPath {
            id: id.to_owned(),
            kind: Some(unlock_path::Kind::Password(PasswordPath::default())),
        }
    }

    fn buddy() -> UnlockPath {
        UnlockPath {
            id: "buddy".to_owned(),
            kind: Some(unlock_path::Kind::Buddy(BuddyPath {
                min_approvals: 1,
                ..BuddyPath::default()
            })),
        }
    }

    fn an_unpicked_way_does_not_stamp(path: &str) {
        assert!(stored_commitment(path).expect("still").pending.is_none());
        assert!(matches!(
            request_protection_off(
                path.to_owned(),
                "nope".to_owned(),
                String::new(),
                Vec::new(),
                false,
                NOW,
                String::new(),
                0,
                "way-1".to_owned(),
                String::new(),
                String::new(),
            ),
            Err(CoreError::Transition { reason }) if reason == "wrong_passphrase"
        ));
        assert!(stored_commitment(path).expect("no stamp").pending.is_none());
    }

    #[test]
    fn two_ways_store_routes_and_the_level_wait() {
        let path = seeded("two");
        let raised = turn_on_protection_ways(
            path.clone(),
            plan(
                vec![
                    UnlockRoute {
                        id: "way-1".to_owned(),
                        steps: vec![password("way-1.passphrase"), buddy()],
                    },
                    UnlockRoute {
                        id: "way-2".to_owned(),
                        steps: vec![buddy()],
                    },
                ],
                vec![SecretPlain {
                    path_id: "way-1.passphrase".to_owned(),
                    text: "correct horse".to_owned(),
                }],
                60,
            ),
            NOW,
        )
        .expect("on");
        let commitment = Commitment::decode(raised.as_slice()).expect("commitment");
        let level = commitment
            .levels
            .iter()
            .find(|level| level.id == DEMO_LEVEL_ID)
            .expect("level");
        assert_eq!(level.lower_delay_minutes, 60);
        let stack = level.unlock.as_ref().expect("unlock");
        assert_eq!(stack.paths, []);
        assert_eq!(stack.routes.len(), 2);
        assert_eq!(stack.routes[0].steps[0].id, "way-1.passphrase");
        match &stack.routes[0].steps[0].kind {
            Some(unlock_path::Kind::Password(stored)) => {
                assert_eq!(stored.salt.len(), 16);
                assert_eq!(stored.hash.len(), 32);
                assert_ne!(stored.hash, b"correct horse");
            }
            other => panic!("password, got {other:?}"),
        }
        assert_eq!(stack.routes[0].steps[1].id, BUDDY_PATH_ID);
        assert!(needs_passphrase(&commitment));
        assert!(matches!(
            crate::bundle_store::request_stored_lower(path.clone(), OFF_LEVEL_ID.to_owned(), NOW),
            Err(CoreError::Transition { reason }) if reason == "passphrase_required"
        ));
        let held = stored_commitment(&path).expect("held");
        assert!(held.pending.is_none());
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
            Err(CoreError::Transition { reason }) if reason == "choose_route"
        ));
        an_unpicked_way_does_not_stamp(&path);
        let waiting = request_protection_off(
            path.clone(),
            String::new(),
            String::new(),
            Vec::new(),
            false,
            NOW,
            String::new(),
            0,
            "way-2".to_owned(),
            String::new(),
            String::new(),
        )
        .expect("buddy way");
        let pending = Commitment::decode(waiting.as_slice())
            .expect("commitment")
            .pending
            .expect("pending");
        assert_eq!(pending.eligible_at_unix_ms, NOW + 60 * 60_000);
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn an_empty_route_or_a_signal_is_not_saved() {
        let path = seeded("empty");
        assert!(matches!(
            turn_on_protection_ways(
                path.clone(),
                plan(
                    vec![UnlockRoute {
                        id: "way-1".to_owned(),
                        steps: vec![],
                    }],
                    vec![],
                    15,
                ),
                NOW,
            ),
            Err(CoreError::Transition { reason }) if reason == "empty_route"
        ));
        assert!(matches!(
            turn_on_protection_ways(
                path.clone(),
                plan(
                    vec![UnlockRoute {
                        id: "way-1".to_owned(),
                        steps: vec![UnlockPath {
                            id: "signal".to_owned(),
                            kind: Some(unlock_path::Kind::Signal(
                                lockin_proto::commitment::v1::SignalPath::default(),
                            )),
                        }],
                    }],
                    vec![],
                    15,
                ),
                NOW,
            ),
            Err(CoreError::Transition { reason }) if reason == "unresolved_step"
        ));
        let _ = std::fs::remove_dir_all(&path);
    }
}
