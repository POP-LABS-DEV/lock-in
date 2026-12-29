//! Relay-down clock and the offline wait deadline, next to the passphrase strikes file.

use std::path::Path;

use crate::CoreError;

const LOST_NAME: &str = "policy_relay_lost_at";
const WAIT_NAME: &str = "policy_offline_wait";

/// Records whether the buddy relay is reachable.
///
/// A down note stores `now_unix_ms` only on the up-to-down transition. A later
/// down note leaves that stamp where it is. An up note clears it. The caller
/// does not pass a lost-at of its own.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the file cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn note_relay(files_dir: String, reachable: bool, now_unix_ms: i64) -> Result<(), CoreError> {
    let path = Path::new(&files_dir).join(LOST_NAME);
    if reachable {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(store_err(&err)),
        }
    } else if lost_at(&files_dir)? > 0 {
        Ok(())
    } else {
        std::fs::write(&path, now_unix_ms.to_le_bytes()).map_err(|err| store_err(&err))
    }
}

/// Unix ms when the relay was noted down. `0` when it is up or the file is missing.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the file cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn relay_lost_at(files_dir: String) -> Result<i64, CoreError> {
    lost_at(&files_dir)
}

pub(crate) fn lost_at(files_dir: &str) -> Result<i64, CoreError> {
    let path = Path::new(files_dir).join(LOST_NAME);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(err) => return Err(store_err(&err)),
    };
    let Ok(encoded) = <[u8; 8]>::try_from(bytes.as_slice()) else {
        return Ok(0);
    };
    let stored = i64::from_le_bytes(encoded);
    Ok(if stored > 0 { stored } else { 0 })
}

/// Wait deadlines saved for this relay-down stamp. A different stamp, or no file, is empty.
pub(crate) fn load_offline_wait(
    files_dir: &str,
    lost_at_unix_ms: i64,
) -> Result<Vec<(String, i64)>, CoreError> {
    let path = Path::new(files_dir).join(WAIT_NAME);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(store_err(&err)),
    };
    Ok(decode_waits(&bytes, lost_at_unix_ms).unwrap_or_default())
}

pub(crate) fn save_offline_wait(
    files_dir: &str,
    lost_at_unix_ms: i64,
    waits: &[(String, i64)],
) -> Result<(), CoreError> {
    let path = Path::new(files_dir).join(WAIT_NAME);
    std::fs::write(path, encode_waits(lost_at_unix_ms, waits)).map_err(|err| store_err(&err))
}

fn encode_waits(lost_at_unix_ms: i64, rows: &[(String, i64)]) -> Vec<u8> {
    let mut out = b"LKOW1".to_vec();
    out.extend_from_slice(&lost_at_unix_ms.to_le_bytes());
    let count = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for (path_id, ready) in rows {
        let bytes = path_id.as_bytes();
        let len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&bytes[..usize::from(len)]);
        out.extend_from_slice(&ready.to_le_bytes());
    }
    out
}

fn decode_waits(bytes: &[u8], lost_at_unix_ms: i64) -> Option<Vec<(String, i64)>> {
    if bytes.len() < 17 || &bytes[..5] != b"LKOW1" {
        return None;
    }
    let stored = i64::from_le_bytes(bytes[5..13].try_into().ok()?);
    if stored != lost_at_unix_ms {
        return Some(Vec::new());
    }
    let count = u32::from_le_bytes(bytes[13..17].try_into().ok()?) as usize;
    let mut cursor = 17;
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        if cursor + 2 > bytes.len() {
            return None;
        }
        let len = u16::from_le_bytes(bytes[cursor..cursor + 2].try_into().ok()?) as usize;
        cursor += 2;
        if cursor + len + 8 > bytes.len() {
            return None;
        }
        let path_id = String::from_utf8(bytes[cursor..cursor + len].to_vec()).ok()?;
        cursor += len;
        let ready = i64::from_le_bytes(bytes[cursor..cursor + 8].try_into().ok()?);
        cursor += 8;
        rows.push((path_id, ready));
    }
    Some(rows)
}

fn store_err(err: &std::io::Error) -> CoreError {
    CoreError::Store {
        reason: err.to_string(),
    }
}
