//! The random line shown when a typed-text path becomes the current step.
//!
//! The string is drawn here, not in policy. A check that matches removes the
//! challenge file and keeps the line until turn-off consumes it, so a later
//! wrong turn-off still fails.

use std::path::Path;

use lockin_policy::{BarrierStatus, PathAttempt, UnlockProgress, evaluate_barrier};
use lockin_proto::commitment::v1::{BarrierStack, Commitment, UnlockPath, unlock_path};

use crate::CoreError;
use crate::bundle_store::stored_commitment;
use crate::protection::{MAX_TYPED_LENGTH, MIN_TYPED_LENGTH};

/// ASCII alphabet (mixed case). No 0, O, o, 1, I, or l.
pub const TYPED_ALPHABET: &str = "abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";

const CHALLENGE_NAME: &str = "policy_typed_challenge";
const ACCEPTED_NAME: &str = "policy_typed_accepted";
pub(crate) const DECOMMISSION_SLOT: &str = "decommission";
const DO_CHALLENGE_NAME: &str = "decommission_typed_challenge";
const DO_ACCEPTED_NAME: &str = "decommission_typed_accepted";

fn slot_names(slot: &str) -> (&'static str, &'static str) {
    if slot == DECOMMISSION_SLOT {
        (DO_CHALLENGE_NAME, DO_ACCEPTED_NAME)
    } else {
        (CHALLENGE_NAME, ACCEPTED_NAME)
    }
}

/// Drops a previous line for [slot].
pub(crate) fn clear_typed_challenge_slot(files_dir: &str, slot: &str) {
    let dir = Path::new(files_dir);
    let (challenge, accepted) = slot_names(slot);
    let _ = std::fs::remove_file(dir.join(challenge));
    let _ = std::fs::remove_file(dir.join(accepted));
}

/// Drops a previous line. Called when protection turns on.
pub(crate) fn clear_typed_challenge(files_dir: &str) {
    clear_typed_challenge_slot(files_dir, "");
}

/// The line for the active random path. A stored line of the right length is kept.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle or the challenge file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn typed_challenge(files_dir: String) -> Result<String, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    typed_challenge_for_stack(&files_dir, active_stack(&commitment), "")
}

/// The line for the Device Owner extra layer's random path.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle or the challenge file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn decommission_typed_challenge(files_dir: String) -> Result<String, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    typed_challenge_for_stack(
        &files_dir,
        crate::decommission::active_decommission_unlock(&commitment),
        DECOMMISSION_SLOT,
    )
}

fn typed_challenge_for_stack(
    files_dir: &str,
    stack: Option<&BarrierStack>,
    slot: &str,
) -> Result<String, CoreError> {
    let Some(length) = stack_length(stack) else {
        return Ok(String::new());
    };
    let (challenge_name, accepted_name) = slot_names(slot);
    let path = Path::new(files_dir).join(challenge_name);
    if let Ok(stored) = std::fs::read_to_string(&path)
        && stored.chars().count() == chars(length)
    {
        return Ok(stored);
    }
    let drawn = draw(chars(length));
    write_line(&path, &drawn)?;
    let _ = std::fs::remove_file(Path::new(files_dir).join(accepted_name));
    Ok(drawn)
}

/// True when `typed` is the stored line. A match removes the challenge file.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the bundle cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn check_typed(files_dir: String, typed: String, now_unix_ms: i64) -> Result<bool, CoreError> {
    let commitment = stored_commitment(&files_dir)?;
    let Some(stack) = active_stack(&commitment) else {
        return Ok(true);
    };
    let Some(path) = random_path(stack) else {
        return Ok(true);
    };
    let expected = read_line(&Path::new(&files_dir).join(CHALLENGE_NAME)).unwrap_or_default();
    if !passed(path, &expected, &typed, now_unix_ms, 0) {
        return Ok(false);
    }
    write_line(&Path::new(&files_dir).join(ACCEPTED_NAME), &expected)?;
    let _ = std::fs::remove_file(Path::new(&files_dir).join(CHALLENGE_NAME));
    Ok(true)
}

/// Refuses with `wrong_typed` unless the random path matches. A match clears the stored line.
///
/// A trusted-person success does not call this. No random path is not a refusal.
pub(crate) fn require_typed(
    files_dir: &str,
    stack: &BarrierStack,
    typed: &str,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> Result<(), CoreError> {
    require_typed_slot(
        files_dir,
        stack,
        typed,
        now_unix_ms,
        utc_offset_minutes,
        "",
        true,
    )
}

/// Slot-aware variant of [`require_typed`].
pub(crate) fn require_typed_slot(
    files_dir: &str,
    stack: &BarrierStack,
    typed: &str,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
    slot: &str,
    consume: bool,
) -> Result<(), CoreError> {
    let Some(path) = random_path(stack) else {
        return Ok(());
    };
    let dir = Path::new(files_dir);
    let (challenge_name, accepted_name) = slot_names(slot);
    let expected = read_line(&dir.join(challenge_name))
        .or_else(|| read_line(&dir.join(accepted_name)))
        .unwrap_or_default();
    if expected.is_empty() || !passed(path, &expected, typed, now_unix_ms, utc_offset_minutes) {
        return Err(refused("wrong_typed"));
    }
    if consume {
        clear_typed_challenge_slot(files_dir, slot);
    }
    Ok(())
}

fn passed(
    path: &UnlockPath,
    expected: &str,
    typed: &str,
    now_unix_ms: i64,
    utc_offset_minutes: i32,
) -> bool {
    let only = BarrierStack {
        paths: vec![path.clone()],
        ..BarrierStack::default()
    };
    let mut progress = UnlockProgress::default();
    matches!(
        evaluate_barrier(
            &only,
            &[],
            &mut progress,
            now_unix_ms,
            utc_offset_minutes,
            Some(PathAttempt::Text {
                path_id: &path.id,
                expected,
                typed,
            }),
            &[]
        ),
        BarrierStatus::Passed
    )
}

fn stack_length(stack: Option<&BarrierStack>) -> Option<i32> {
    let path = random_path(stack?)?;
    match &path.kind {
        Some(unlock_path::Kind::TypedText(text)) => Some(text.length),
        _ => None,
    }
}

fn active_stack(commitment: &Commitment) -> Option<&BarrierStack> {
    commitment
        .levels
        .iter()
        .find(|level| !level.id.is_empty() && level.id == commitment.active_level_id)
        .and_then(|level| level.unlock.as_ref())
}

fn random_path(stack: &BarrierStack) -> Option<&UnlockPath> {
    stack
        .paths
        .iter()
        .chain(stack.routes.iter().flat_map(|route| route.steps.iter()))
        .find(|path| match &path.kind {
            Some(unlock_path::Kind::TypedText(text)) => {
                text.random
                    && text.custom.is_empty()
                    && (MIN_TYPED_LENGTH..=MAX_TYPED_LENGTH).contains(&text.length)
            }
            _ => false,
        })
}

fn chars(length: i32) -> usize {
    usize::try_from(length).unwrap_or(0)
}

fn draw(length: usize) -> String {
    let alphabet = TYPED_ALPHABET.as_bytes();
    let mut out = String::with_capacity(length);
    while out.len() < length {
        let block: [u8; 16] = lockin_crypto::random_bytes();
        for byte in block {
            if out.len() == length {
                break;
            }
            let index = usize::from(byte) % alphabet.len();
            out.push(char::from(alphabet[index]));
        }
    }
    out
}

fn read_line(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn write_line(path: &Path, line: &str) -> Result<(), CoreError> {
    std::fs::write(path, line).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })
}

fn refused(reason: &str) -> CoreError {
    CoreError::Transition {
        reason: reason.to_owned(),
    }
}
