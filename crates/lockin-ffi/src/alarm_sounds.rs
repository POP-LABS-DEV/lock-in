//! The user's alarm sounds. A copy lives in the device-protected store, so
//! deleting the picked file cannot bypass the alarm.
//!
//! [`crate::alarm::sync_alarms`] reads the plans and nothing here. The alarm
//! stores the `uuid`, never a path or a content URI. The audio is at
//! `alarm_sounds/<uuid>.<ext>` and the shown name at `alarm_sounds/<uuid>.name`,
//! both under the same device-protected files dir as the policy files.

use std::collections::BTreeMap;
use std::path::Path;

use ring::rand::{SecureRandom, SystemRandom};

use crate::CoreError;

const SOUNDS_DIR: &str = "alarm_sounds";
const NAME_SUFFIX: &str = ".name";
/// 10 MB. A chime is a few hundred kilobytes; a song is not a chime.
const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_EXT: usize = 8;

/// One sound the user copied in. [uuid](Self::uuid) is what the alarm stores.
/// [ext](Self::ext) is the file extension, so playback picks the decoder.
#[derive(uniffi::Record, Debug, Clone, PartialEq, Eq)]
pub struct AlarmSound {
    pub uuid: String,
    pub name: String,
    pub ext: String,
}

/// Copies `bytes` into the private store and returns its `uuid`.
///
/// `ext` is the picked file's extension, lowercased and limited to letters and
/// digits so it cannot escape the sounds directory. `name` is what the sheet
/// shows; an empty one falls back to the `uuid`. A sound over 10 MB is refused
/// with `sound_too_big`, and a bad extension with `bad_sound_ext`.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the directory or a file cannot be written,
/// or when the system random source is unavailable.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn add_alarm_sound(
    files_dir: String,
    bytes: Vec<u8>,
    ext: String,
    name: String,
) -> Result<String, CoreError> {
    let suffix = clean_ext(&ext)?;
    if bytes.len() > MAX_BYTES {
        return Err(refused("sound_too_big"));
    }
    let dir = Path::new(&files_dir).join(SOUNDS_DIR);
    let uuid = fresh_uuid()?;
    std::fs::create_dir_all(&dir).map_err(|err| store(&err))?;
    std::fs::write(dir.join(format!("{uuid}.{suffix}")), &bytes).map_err(|err| store(&err))?;
    let shown = name.trim();
    if !shown.is_empty() {
        std::fs::write(dir.join(format!("{uuid}{NAME_SUFFIX}")), shown)
            .map_err(|err| store(&err))?;
    }
    Ok(uuid)
}

/// Deletes the stored copy of `uuid`.
///
/// Alarms that use it keep the `uuid` and fall back to the default tone at
/// playback, so deleting a sound never silences an alarm. A `uuid` that is not
/// in the store is a done delete.
///
/// # Errors
///
/// Returns [`CoreError::Store`] with `bad_sound_uuid` when `uuid` is empty or
/// not letters and digits, and an IO reason when the directory cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn remove_alarm_sound(files_dir: String, uuid: String) -> Result<(), CoreError> {
    let id = clean_uuid(&uuid)?;
    let dir = Path::new(&files_dir).join(SOUNDS_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        // Nothing was ever added, so there is nothing to delete.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(store(&err)),
    };
    for entry in entries {
        let entry = entry.map_err(|err| store(&err))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if stem(&name) != id {
            continue;
        }
        match std::fs::remove_file(entry.path()) {
            Ok(()) => {}
            // A file that is already gone is a done delete.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(store(&err)),
        }
    }
    Ok(())
}

/// Every sound in the store, ordered by `uuid`.
///
/// A stored copy whose `.name` sidecar is missing shows the `uuid`, so a torn
/// write cannot hide a sound from the sheet. A `.name` with no audio beside it
/// is not listed.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the directory cannot be read or a sidecar
/// cannot be read.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn list_alarm_sounds(files_dir: String) -> Result<Vec<AlarmSound>, CoreError> {
    let dir = Path::new(&files_dir).join(SOUNDS_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(store(&err)),
    };
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut audio: BTreeMap<String, String> = BTreeMap::new();
    for entry in entries {
        let entry = entry.map_err(|err| store(&err))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((uuid, tail)) = name.split_once('.') else {
            continue;
        };
        if uuid.is_empty() {
            continue;
        }
        if tail == "name" {
            let shown = std::fs::read_to_string(entry.path())
                .unwrap_or_default()
                .trim()
                .to_owned();
            names.insert(uuid.to_owned(), shown);
        } else if clean_ext(tail).is_ok() {
            audio.insert(uuid.to_owned(), tail.to_owned());
        }
    }
    Ok(audio
        .into_iter()
        .map(|(uuid, ext)| AlarmSound {
            name: names
                .remove(&uuid)
                .filter(|shown| !shown.is_empty())
                .unwrap_or_else(|| uuid.clone()),
            uuid,
            ext,
        })
        .collect())
}

/// A uuid v4 in hex. The dashes are left out so the file name is one token.
fn fresh_uuid() -> Result<String, CoreError> {
    let mut raw = [0u8; 16];
    SystemRandom::new()
        .fill(&mut raw)
        .map_err(|_| refused("no_random"))?;
    let mut out = String::with_capacity(raw.len() * 2);
    for byte in raw {
        for shift in [4, 0] {
            out.push(char::from_digit(u32::from(byte >> shift) & 0x0f, 16).unwrap_or('0'));
        }
    }
    Ok(out)
}

fn clean_ext(ext: &str) -> Result<String, CoreError> {
    let cleaned = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if cleaned.is_empty() || cleaned.len() > MAX_EXT {
        return Err(refused("bad_sound_ext"));
    }
    if !cleaned.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(refused("bad_sound_ext"));
    }
    Ok(cleaned)
}

fn clean_uuid(uuid: &str) -> Result<&str, CoreError> {
    let id = uuid.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(refused("bad_sound_uuid"));
    }
    Ok(id)
}

/// The file name before the first dot. `<uuid>.<ext>` and `<uuid>.name` share it.
fn stem(name: &str) -> &str {
    name.split('.').next().unwrap_or_default()
}

fn refused(reason: &str) -> CoreError {
    CoreError::Store {
        reason: reason.to_owned(),
    }
}

fn store(err: &std::io::Error) -> CoreError {
    CoreError::Store {
        reason: err.to_string(),
    }
}

#[cfg(test)]
#[path = "alarm_sounds_tests.rs"]
mod tests;
