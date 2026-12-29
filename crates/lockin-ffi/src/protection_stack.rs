//! Unlock path builders, protection clocks, and buddy helpers.
//!
//! Passphrase and trusted secrets are hashed here. A sentence is stored as the
//! phrase itself. Buddy approval counts paired signers, then each buddy path.

use lockin_policy::{BarrierStatus, BuddyApproval, UnlockProgress, evaluate_barrier};
use lockin_proto::commitment::v1::{
    BarrierStack, BuddyPath, Commitment, CommitmentLevel, PasswordPath, PhrasePath,
    TrustedPersonPath, TypedTextPath, UnlockPath, WaitPath, WindowPath, unlock_path, window_path,
};
use lockin_proto::common::v1::WeeklyWindow;

use crate::CoreError;
use crate::startup::{DEMO_LEVEL_ID, OFF_LEVEL_ID, device_commitment};

use super::{
    BUDDY_PATH_ID, LOCKOUT_AFTER_FAILURES, LOCKOUT_MINUTES, MAX_SENTENCE_CHARS,
    MIN_PASSPHRASE_CHARS, MIN_SENTENCE_CHARS, MIN_TRUSTED_CHARS, OFFLINE_AFTER_MINUTES,
    OFFLINE_WAIT_MINUTES, OFFLINE_WAIT_PATH_ID, PASSPHRASE_PATH_ID, PHRASE_PATH_ID,
    TRUSTED_PERSON_PATH_ID, TYPED_TEXT_PATH_ID, refused,
};

pub(crate) fn device_shaped(stored: Commitment) -> Commitment {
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn unlock_stack(
    passphrase: &str,
    sentence: &str,
    buddy: bool,
    trusted: &str,
    passphrase_window_start: i32,
    passphrase_window_end: i32,
    passphrase_window_days: i32,
    buddy_window_start: i32,
    buddy_window_end: i32,
    buddy_window_days: i32,
    typed_length: i32,
) -> Result<BarrierStack, CoreError> {
    if !passphrase.is_empty() && passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(refused("short_passphrase"));
    }
    if !trusted.is_empty() && trusted.chars().count() < MIN_TRUSTED_CHARS {
        return Err(refused("short_trusted_secret"));
    }
    let mut paths = Vec::new();
    let mut offline_passphrase = None;
    if !passphrase.is_empty() {
        let password = password_unlock(passphrase)?;
        if buddy {
            offline_passphrase = Some(password.clone());
        }
        paths.push(wrap_method(
            password,
            passphrase_window_start,
            passphrase_window_end,
            passphrase_window_days,
        )?);
    }
    if let Some(path) = sentence_path(sentence)? {
        paths.push(path);
    }
    if let Some(path) = typed_text_path(typed_length) {
        paths.push(path);
    }
    if !trusted.is_empty() {
        paths.push(trusted_unlock(trusted)?);
    }
    if buddy {
        paths.push(wrap_method(
            UnlockPath {
                id: BUDDY_PATH_ID.to_owned(),
                kind: Some(unlock_path::Kind::Buddy(BuddyPath {
                    min_approvals: 1,
                    ..BuddyPath::default()
                })),
            },
            buddy_window_start,
            buddy_window_end,
            buddy_window_days,
        )?);
    }
    let offline = buddy.then(|| {
        let mut offline_paths = Vec::new();
        if let Some(password) = offline_passphrase {
            offline_paths.push(password);
        }
        offline_paths.push(UnlockPath {
            id: OFFLINE_WAIT_PATH_ID.to_owned(),
            kind: Some(unlock_path::Kind::Wait(WaitPath {
                minutes: OFFLINE_WAIT_MINUTES,
            })),
        });
        Box::new(BarrierStack {
            paths: offline_paths,
            ..BarrierStack::default()
        })
    });
    Ok(BarrierStack {
        paths,
        offline_after_minutes: if buddy { OFFLINE_AFTER_MINUTES } else { 0 },
        offline,
        ..BarrierStack::default()
    })
}

pub(crate) fn sentence_path(sentence: &str) -> Result<Option<UnlockPath>, CoreError> {
    if sentence.is_empty() {
        return Ok(None);
    }
    let trimmed = sentence.trim();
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
    Ok(Some(UnlockPath {
        id: PHRASE_PATH_ID.to_owned(),
        kind: Some(unlock_path::Kind::Phrase(PhrasePath {
            phrase: trimmed.to_owned(),
        })),
    }))
}

fn typed_text_path(length: i32) -> Option<UnlockPath> {
    if length == 0 {
        return None;
    }
    Some(UnlockPath {
        id: TYPED_TEXT_PATH_ID.to_owned(),
        kind: Some(unlock_path::Kind::TypedText(TypedTextPath {
            length,
            random: true,
            custom: String::new(),
        })),
    })
}

pub(crate) fn password_unlock(passphrase: &str) -> Result<UnlockPath, CoreError> {
    let (salt, hash) = hash_secret(passphrase)?;
    Ok(UnlockPath {
        id: PASSPHRASE_PATH_ID.to_owned(),
        kind: Some(unlock_path::Kind::Password(PasswordPath {
            salt: salt.to_vec(),
            hash: hash.to_vec(),
            lockout_after_failures: LOCKOUT_AFTER_FAILURES,
            lockout_minutes: LOCKOUT_MINUTES,
        })),
    })
}

fn trusted_unlock(secret: &str) -> Result<UnlockPath, CoreError> {
    let (salt, hash) = hash_secret(secret)?;
    Ok(UnlockPath {
        id: TRUSTED_PERSON_PATH_ID.to_owned(),
        kind: Some(unlock_path::Kind::TrustedPerson(TrustedPersonPath {
            salt: salt.to_vec(),
            hash: hash.to_vec(),
        })),
    })
}

pub(crate) fn hash_secret(secret: &str) -> Result<([u8; 16], [u8; 32]), CoreError> {
    let salt: [u8; 16] = lockin_crypto::random_bytes();
    let hash = lockin_crypto::hash_password(secret.as_bytes(), &salt)
        .map_err(|_| refused("hash_failed"))?;
    Ok((salt, hash))
}

/// A start below zero leaves the path bare. No days, or equal times, refuse the save.
fn wrap_method(path: UnlockPath, start: i32, end: i32, days: i32) -> Result<UnlockPath, CoreError> {
    if start < 0 {
        return Ok(path);
    }
    if days == 0 {
        return Err(refused("window_days"));
    }
    if start == end {
        return Err(refused("window_times"));
    }
    let id = path.id;
    let Some(kind) = path.kind else {
        return Ok(UnlockPath { id, kind: None });
    };
    let method = match kind {
        unlock_path::Kind::Password(inner) => window_path::Method::Password(inner),
        unlock_path::Kind::Phrase(inner) => window_path::Method::Phrase(inner),
        unlock_path::Kind::Buddy(inner) => window_path::Method::Buddy(inner),
        unlock_path::Kind::TrustedPerson(inner) => window_path::Method::TrustedPerson(inner),
        other => {
            return Ok(UnlockPath {
                id,
                kind: Some(other),
            });
        }
    };
    Ok(UnlockPath {
        id,
        kind: Some(unlock_path::Kind::Window(WindowPath {
            windows: vec![WeeklyWindow {
                days: days_from_mask(days),
                start_minute: start,
                end_minute: end,
                all_day: false,
            }],
            method: Some(method),
        })),
    })
}

fn days_from_mask(mask: i32) -> Vec<i32> {
    (0..7)
        .filter(|bit| mask & (1 << bit) != 0)
        .map(|bit| bit + 1)
        .collect()
}

/// With `lock_date_time`, extrapolate the anchor and use its stored offset.
/// Otherwise keep the caller's instant and offset. No anchor yet keeps the caller.
pub(crate) fn protection_clock(
    commitment: &Commitment,
    files_dir: &str,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> (i64, i32) {
    if !date_time_locked(commitment) {
        return (now_unix_ms, utc_offset_minutes);
    }
    let Some(clock) = crate::clock::anchored_clock(files_dir) else {
        return (now_unix_ms, utc_offset_minutes);
    };
    (
        clock.instant_unix_ms,
        clock.offset_minutes.unwrap_or(utc_offset_minutes),
    )
}

/// With `lock_date_time`, use the elapsed extrapolation `note_clock` stores.
/// Otherwise keep the caller's instant.
pub(crate) fn protection_instant(
    commitment: &Commitment,
    files_dir: &str,
    now_unix_ms: i64,
) -> i64 {
    protection_clock(commitment, files_dir, now_unix_ms, 0).0
}

/// The level a lower aims at. An empty name is the lowest rank.
pub(crate) fn lower_target_id(commitment: &Commitment, named: &str) -> String {
    let named = named.trim();
    if !named.is_empty() {
        return named.to_owned();
    }
    commitment
        .levels
        .iter()
        .min_by_key(|level| level.rank)
        .map(|level| level.id.clone())
        .unwrap_or_default()
}

pub(crate) fn date_time_locked(commitment: &Commitment) -> bool {
    let Some(protections) = active_level(commitment).and_then(|level| level.protections.as_ref())
    else {
        return false;
    };
    #[cfg(target_os = "linux")]
    if crate::flows::protection_active(Some(commitment)) && protections.linux.is_some() {
        return true;
    }
    #[cfg(target_os = "android")]
    {
        return protections
            .android
            .as_ref()
            .is_some_and(|android| android.lock_date_time);
    }
    #[cfg(not(target_os = "android"))]
    {
        protections
            .android
            .as_ref()
            .is_some_and(|android| android.lock_date_time)
            || protections
                .linux
                .as_ref()
                .is_some_and(|linux| linux.lock_date_time)
    }
}

pub(crate) fn active_level(commitment: &Commitment) -> Option<&CommitmentLevel> {
    commitment
        .levels
        .iter()
        .find(|level| !level.id.is_empty() && level.id == commitment.active_level_id)
}

pub(crate) fn active_unlock(commitment: &Commitment) -> Option<&BarrierStack> {
    active_level(commitment).and_then(|level| level.unlock.as_ref())
}

/// `None` means several routes and no choice. That is not a failure and does not stamp a wait.
pub(crate) fn take_route(
    stack: &BarrierStack,
    route_id: &str,
) -> Result<Option<BarrierStack>, CoreError> {
    if stack.routes.is_empty() {
        if route_id.is_empty() {
            return Ok(Some(stack.clone()));
        }
        return Err(refused("unknown_route"));
    }
    let route = if route_id.is_empty() {
        let [only] = stack.routes.as_slice() else {
            return Ok(None);
        };
        only
    } else {
        stack
            .routes
            .iter()
            .find(|route| route.id == route_id)
            .ok_or_else(|| refused("unknown_route"))?
    };
    if route.steps.is_empty()
        || route
            .steps
            .iter()
            .any(crate::protection_routes::step_unresolved)
    {
        return Err(refused("unresolved_step"));
    }
    Ok(Some(BarrierStack {
        paths: route.steps.clone(),
        escalation_minutes: stack.escalation_minutes,
        escalation_window_days: stack.escalation_window_days,
        ..BarrierStack::default()
    }))
}

pub(crate) fn stack_steps(stack: &BarrierStack) -> impl Iterator<Item = &UnlockPath> {
    stack
        .paths
        .iter()
        .chain(stack.routes.iter().flat_map(|route| route.steps.iter()))
}

pub(crate) fn password_paths(
    stack: &BarrierStack,
) -> impl Iterator<Item = (&UnlockPath, &PasswordPath)> {
    stack_steps(stack).filter_map(|path| match &path.kind {
        Some(unlock_path::Kind::Password(password)) => Some((path, password)),
        Some(unlock_path::Kind::Window(window)) => match &window.method {
            Some(window_path::Method::Password(password)) => Some((path, password)),
            _ => None,
        },
        _ => None,
    })
}

pub(crate) enum Phrase {
    Pass,
    Wrong,
    Locked,
    Closed,
}

pub(crate) enum Line {
    Pass,
    Wrong,
    Closed,
}

pub(crate) fn has_buddy(stack: &BarrierStack, windows: bool) -> bool {
    stack_steps(stack).any(|path| match &path.kind {
        Some(unlock_path::Kind::Buddy(_)) => true,
        Some(unlock_path::Kind::Window(window)) if windows => {
            matches!(window.method, Some(window_path::Method::Buddy(_)))
        }
        _ => false,
    })
}

pub(crate) fn buddy_closed(
    stack: &BarrierStack,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> bool {
    stack.paths.iter().any(|path| {
        let Some(unlock_path::Kind::Window(window)) = &path.kind else {
            return false;
        };
        matches!(window.method, Some(window_path::Method::Buddy(_)))
            && !window_open(window, now_unix_ms, utc_offset_minutes)
    })
}

fn window_open(window: &WindowPath, now_unix_ms: i64, utc_offset_minutes: i32) -> bool {
    let carrier = UnlockPath {
        id: "window".to_owned(),
        kind: Some(unlock_path::Kind::Window(window.clone())),
    };
    let only = BarrierStack {
        paths: vec![carrier],
        ..BarrierStack::default()
    };
    let mut progress = UnlockProgress::default();
    !matches!(
        evaluate_barrier(
            &only,
            &[],
            &mut progress,
            now_unix_ms,
            utc_offset_minutes,
            None,
            &[]
        ),
        BarrierStatus::Unavailable { .. }
    )
}

fn buddy_of(path: &UnlockPath) -> Option<&BuddyPath> {
    match &path.kind {
        Some(unlock_path::Kind::Buddy(buddy)) => Some(buddy),
        Some(unlock_path::Kind::Window(window)) => match &window.method {
            Some(window_path::Method::Buddy(buddy)) => Some(buddy),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn buddy_needed(stack: &BarrierStack) -> i32 {
    stack
        .paths
        .iter()
        .filter_map(buddy_of)
        .map(|buddy| {
            if buddy.min_approvals > 0 {
                buddy.min_approvals
            } else {
                1
            }
        })
        .max()
        .unwrap_or(1)
}

/// Paired signers first, then [`evaluate_barrier`] on each buddy path.
pub(crate) fn buddy_proof_passes(
    files_dir: &str,
    stack: &BarrierStack,
    proof: &[u8],
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> bool {
    let trusted = crate::protection_buddy::load_trusted(files_dir);
    let Some(signed) =
        crate::protection_buddy::signed_buddies(proof, buddy_needed(stack), &trusted)
    else {
        return false;
    };
    let paths: Vec<&UnlockPath> = stack
        .paths
        .iter()
        .filter(|path| buddy_of(path).is_some())
        .collect();
    if paths.is_empty() {
        return false;
    }
    let mut progress = UnlockProgress::default();
    for path in paths {
        let approvals: Vec<BuddyApproval<'_>> = signed
            .iter()
            .map(|item| BuddyApproval {
                path_id: path.id.as_str(),
                partnership_id: item.partnership_id.as_str(),
                starts_at_unix_ms: item.starts_at_unix_ms,
                ends_at_unix_ms: item.ends_at_unix_ms,
            })
            .collect();
        let only = BarrierStack {
            paths: vec![path.clone()],
            ..BarrierStack::default()
        };
        if evaluate_barrier(
            &only,
            &[],
            &mut progress,
            now_unix_ms,
            utc_offset_minutes,
            None,
            &approvals,
        ) != BarrierStatus::Passed
        {
            return false;
        }
    }
    true
}
