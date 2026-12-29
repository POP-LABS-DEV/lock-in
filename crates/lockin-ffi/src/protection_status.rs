//! Passphrase, phrase, trusted-person, and offline status, plus saved strikes.
//!
//! A passphrase miss is counted. A trusted-person miss and a sentence miss are not.
//! The offline stack is the passphrase, when one was stored, then its wait.

use lockin_policy::{BarrierStatus, PathAttempt, SecretAttempt, UnlockProgress, evaluate_barrier};
use lockin_proto::commitment::v1::{
    BarrierStack, TrustedPersonPath, UnlockPath, unlock_path, window_path,
};

use crate::CoreError;

use super::STRIKES_NAME;
use super::protection_stack::{
    Line, Phrase, buddy_closed, buddy_proof_passes, has_buddy, password_paths, stack_steps,
};

pub(crate) fn passphrase_status(
    stack: &BarrierStack,
    passphrase: &str,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    progress: &mut UnlockProgress,
) -> Phrase {
    let paths: Vec<_> = password_paths(stack).collect();
    if paths.is_empty() {
        return Phrase::Pass;
    }
    for (path, password) in paths {
        let Ok(salt) = <[u8; 16]>::try_from(password.salt.as_slice()) else {
            return Phrase::Wrong;
        };
        let Ok(digest) = lockin_crypto::hash_password(passphrase.as_bytes(), &salt) else {
            return Phrase::Wrong;
        };
        let only = BarrierStack {
            paths: vec![path.clone()],
            ..BarrierStack::default()
        };
        let status = evaluate_barrier(
            &only,
            &[],
            progress,
            now_unix_ms,
            utc_offset_minutes,
            Some(PathAttempt::Secret(SecretAttempt {
                path_id: &path.id,
                digest: &digest,
            })),
            &[],
        );
        match status {
            BarrierStatus::Passed => {}
            BarrierStatus::Unavailable { .. } => return Phrase::Closed,
            BarrierStatus::LockedOut { .. } => return Phrase::Locked,
            BarrierStatus::NeedSecret { .. }
            | BarrierStatus::NeedPhrase { .. }
            | BarrierStatus::NeedText { .. }
            | BarrierStatus::NeedBuddy { .. }
            | BarrierStatus::Rejected { .. }
            | BarrierStatus::Waiting { .. }
            | BarrierStatus::Choose { .. }
            | BarrierStatus::Unresolved { .. } => return Phrase::Wrong,
        }
    }
    Phrase::Pass
}

pub(crate) enum SecretMatch {
    Hit,
    Miss,
    Absent,
    Closed,
}

pub(crate) fn trusted_paths(
    stack: &BarrierStack,
) -> impl Iterator<Item = (&UnlockPath, &TrustedPersonPath)> {
    stack_steps(stack).filter_map(|path| match &path.kind {
        Some(unlock_path::Kind::TrustedPerson(trusted)) => Some((path, trusted)),
        Some(unlock_path::Kind::Window(window)) => match &window.method {
            Some(window_path::Method::TrustedPerson(trusted)) => Some((path, trusted)),
            _ => None,
        },
        _ => None,
    })
}

/// The armed protection offline stack, when the relay has been down long enough.
///
/// A night-pass offline stack (a wait plus typed text) is not this shape, so it stays
/// on the primary buddy check.
pub(crate) fn armed_protection_offline(
    stack: &BarrierStack,
    buddy_linked: bool,
    lost_at_unix_ms: i64,
    now_unix_ms: i64,
) -> Option<&BarrierStack> {
    match lockin_policy::stack_in_force(stack, buddy_linked, lost_at_unix_ms, now_unix_ms) {
        lockin_policy::StackInForce::Offline(offline) if protection_offline(offline) => {
            Some(offline)
        }
        lockin_policy::StackInForce::Offline(_)
        | lockin_policy::StackInForce::Primary
        | lockin_policy::StackInForce::WaitForRelay => None,
    }
}

/// Passphrase, if the offline stack has one, then a wait whose minutes are above zero.
fn protection_offline(offline: &BarrierStack) -> bool {
    let mut wait = false;
    for path in &offline.paths {
        match &path.kind {
            Some(unlock_path::Kind::Password(_)) => {}
            Some(unlock_path::Kind::Wait(wait_path)) if wait_path.minutes > 0 => wait = true,
            _ => return false,
        }
    }
    wait
}

/// Passphrase on the offline stack, then its wait. A buddy proof is not consulted.
///
/// A matching trusted secret on the primary stack still skips this. A miss does not
/// fall through to the passphrase.
#[allow(clippy::too_many_arguments)]
pub(crate) fn accept_offline(
    files_dir: &str,
    offline: &BarrierStack,
    passphrase: &str,
    trusted_secret: &str,
    primary: &BarrierStack,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    lost_at_unix_ms: i64,
    progress: &mut UnlockProgress,
) -> Result<(), CoreError> {
    if !trusted_secret.is_empty() {
        match trusted_secret_status(
            primary,
            trusted_secret,
            now_unix_ms,
            utc_offset_minutes,
            progress,
        ) {
            SecretMatch::Hit => return Ok(()),
            SecretMatch::Miss => return Err(refused("wrong_trusted_secret")),
            SecretMatch::Closed => return Err(refused("outside_window")),
            SecretMatch::Absent => {}
        }
    }
    match passphrase_status(
        offline,
        passphrase,
        now_unix_ms,
        utc_offset_minutes,
        progress,
    ) {
        Phrase::Pass => {}
        Phrase::Wrong => return Err(refused("wrong_passphrase")),
        Phrase::Locked => return Err(refused("locked_out")),
        Phrase::Closed => return Err(refused("outside_window")),
    }
    let Some((path_id, minutes)) = offline.paths.iter().find_map(|path| match &path.kind {
        Some(unlock_path::Kind::Wait(wait)) if wait.minutes > 0 => {
            Some((path.id.as_str(), wait.minutes))
        }
        _ => None,
    }) else {
        return Err(refused("buddy_required"));
    };
    let mut rows = crate::relay_note::load_offline_wait(files_dir, lost_at_unix_ms)?;
    let ready = if let Some((_, ready)) = rows.iter().find(|(id, _)| id == path_id) {
        *ready
    } else {
        let ready = now_unix_ms.saturating_add(i64::from(minutes).saturating_mul(60_000));
        rows.push((path_id.to_owned(), ready));
        crate::relay_note::save_offline_wait(files_dir, lost_at_unix_ms, &rows)?;
        ready
    };
    if now_unix_ms < ready {
        return Err(refused("offline_wait"));
    }
    Ok(())
}

/// Trusted secret, or the passphrase, sentence, and buddy sequence. A later or-combinator deletes this.
#[allow(clippy::too_many_arguments)]
pub(crate) fn accept_trusted_or_passphrase(
    files_dir: &str,
    stack: &BarrierStack,
    passphrase: &str,
    sentence: &str,
    trusted_secret: &str,
    grant: &[u8],
    buddy_linked: bool,
    window_buddy: bool,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    progress: &mut UnlockProgress,
) -> Result<(), CoreError> {
    if !trusted_secret.is_empty() {
        match trusted_secret_status(
            stack,
            trusted_secret,
            now_unix_ms,
            utc_offset_minutes,
            progress,
        ) {
            SecretMatch::Hit => return Ok(()),
            SecretMatch::Miss => return Err(refused("wrong_trusted_secret")),
            SecretMatch::Closed | SecretMatch::Absent => {}
        }
    }
    if buddy_closed(stack, now_unix_ms, utc_offset_minutes) {
        return Err(refused("outside_window"));
    }
    // A persisted trusted buddy cannot be skipped by caller `buddy_linked = false`.
    // The caller flag still counts when tests or the UI report a link before the file exists.
    let buddy_linked = buddy_linked || !crate::protection_buddy::load_trusted(files_dir).is_empty();
    if has_buddy(stack, window_buddy)
        && buddy_linked
        && !buddy_proof_passes(files_dir, stack, grant, now_unix_ms, utc_offset_minutes)
    {
        return Err(refused("buddy_required"));
    }
    match passphrase_status(stack, passphrase, now_unix_ms, utc_offset_minutes, progress) {
        Phrase::Pass => {}
        Phrase::Wrong => return Err(refused("wrong_passphrase")),
        Phrase::Locked => return Err(refused("locked_out")),
        Phrase::Closed => return Err(refused("outside_window")),
    }
    match phrase_status(stack, sentence, now_unix_ms, utc_offset_minutes) {
        Line::Pass => {}
        Line::Wrong => return Err(refused("wrong_sentence")),
        Line::Closed => return Err(refused("outside_window")),
    }
    Ok(())
}

fn phrase_paths(stack: &BarrierStack) -> impl Iterator<Item = &UnlockPath> {
    stack_steps(stack).filter(|path| match &path.kind {
        Some(unlock_path::Kind::Phrase(_)) => true,
        Some(unlock_path::Kind::Window(window)) => {
            matches!(window.method, Some(window_path::Method::Phrase(_)))
        }
        _ => false,
    })
}

pub(crate) fn phrase_status(
    stack: &BarrierStack,
    sentence: &str,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Line {
    let paths: Vec<_> = phrase_paths(stack).collect();
    if paths.is_empty() {
        return Line::Pass;
    }
    let mut progress = UnlockProgress::default();
    for path in paths {
        let only = BarrierStack {
            paths: vec![path.clone()],
            ..BarrierStack::default()
        };
        let status = evaluate_barrier(
            &only,
            &[],
            &mut progress,
            now_unix_ms,
            utc_offset_minutes,
            Some(PathAttempt::Phrase {
                path_id: &path.id,
                text: sentence,
            }),
            &[],
        );
        match status {
            BarrierStatus::Passed => {}
            BarrierStatus::Unavailable { .. } => return Line::Closed,
            _ => return Line::Wrong,
        }
    }
    Line::Pass
}

pub(crate) fn trusted_secret_status(
    stack: &BarrierStack,
    secret: &str,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    progress: &mut UnlockProgress,
) -> SecretMatch {
    let Some((path, trusted)) = trusted_paths(stack).next() else {
        return SecretMatch::Absent;
    };
    let Ok(salt) = <[u8; 16]>::try_from(trusted.salt.as_slice()) else {
        return SecretMatch::Miss;
    };
    let Ok(digest) = lockin_crypto::hash_password(secret.as_bytes(), &salt) else {
        return SecretMatch::Miss;
    };
    let only = BarrierStack {
        paths: vec![path.clone()],
        ..BarrierStack::default()
    };
    let status = evaluate_barrier(
        &only,
        &[],
        progress,
        now_unix_ms,
        utc_offset_minutes,
        Some(PathAttempt::Secret(SecretAttempt {
            path_id: &path.id,
            digest: &digest,
        })),
        &[],
    );
    match status {
        BarrierStatus::Passed => SecretMatch::Hit,
        BarrierStatus::Unavailable { .. } => SecretMatch::Closed,
        _ => SecretMatch::Miss,
    }
}

pub(crate) fn load_strikes(files_dir: &str) -> UnlockProgress {
    let mut progress = UnlockProgress::default();
    let Ok(bytes) = std::fs::read(std::path::Path::new(files_dir).join(STRIKES_NAME)) else {
        return progress;
    };
    let Some(rows) = decode_strikes(&bytes) else {
        return progress;
    };
    progress.restore_strikes(rows);
    progress
}

pub(crate) fn save_strikes(files_dir: &str, progress: &UnlockProgress) -> Result<(), CoreError> {
    let path = std::path::Path::new(files_dir).join(STRIKES_NAME);
    std::fs::write(path, encode_strikes(&progress.strikes())).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })
}

fn encode_strikes(rows: &[(String, i32, i64)]) -> Vec<u8> {
    let mut out = b"LKUL1".to_vec();
    let count = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for (path_id, failures, until) in rows {
        let bytes = path_id.as_bytes();
        let len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&bytes[..usize::from(len)]);
        out.extend_from_slice(&failures.to_le_bytes());
        out.extend_from_slice(&until.to_le_bytes());
    }
    out
}

pub(crate) fn decode_strikes(bytes: &[u8]) -> Option<Vec<(String, i32, i64)>> {
    if bytes.len() < 9 || &bytes[..5] != b"LKUL1" {
        return None;
    }
    let count = u32::from_le_bytes(bytes[5..9].try_into().ok()?) as usize;
    let mut cursor = 9;
    if count > bytes.len().saturating_sub(9) / 14 {
        return None;
    }
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        if cursor + 2 > bytes.len() {
            return None;
        }
        let len = u16::from_le_bytes(bytes[cursor..cursor + 2].try_into().ok()?) as usize;
        cursor += 2;
        if cursor + len + 12 > bytes.len() {
            return None;
        }
        let path_id = String::from_utf8(bytes[cursor..cursor + len].to_vec()).ok()?;
        cursor += len;
        let failures = i32::from_le_bytes(bytes[cursor..cursor + 4].try_into().ok()?);
        cursor += 4;
        let until = i64::from_le_bytes(bytes[cursor..cursor + 8].try_into().ok()?);
        cursor += 8;
        rows.push((path_id, failures, until));
    }
    Some(rows)
}

pub(crate) fn refused(reason: &str) -> CoreError {
    CoreError::Transition {
        reason: reason.to_owned(),
    }
}
