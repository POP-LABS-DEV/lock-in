//! Wall-clock anchor.
//!
//! `clock-anchor.bin` is the last trusted sample: wall ms, elapsed ms, and boot
//! count, little-endian. A longer file also stores the UTC offset and whether
//! that sample was locked. Twenty bytes is still an anchor. A same-boot step
//! past two minutes is a clock outage. While the date-time lock is on, the
//! trusted instant follows elapsed time, not a wall the user set.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use prost::Message;

use lockin_proto::commitment::v1::{Sensor, SensorOutage};

use crate::CoreError;

const ANCHOR_NAME: &str = "clock-anchor.bin";
const JUMP_MS: u64 = 120_000;
const JUMP_MS_I64: i64 = 120_000;
const ANCHOR_V1: usize = 20;
const ANCHOR_V2: usize = 25;
const FLAG_LOCKED: u8 = 1;
const CLOCK_BOOTTIME: i32 = 7;

static CLOCK: Mutex<ClockState> = Mutex::new(ClockState {
    memory: None,
    #[cfg(test)]
    elapsed_override: None,
});

/// Trusted wall time, and one encoded [`SensorOutage`] when the clock jumped.
#[derive(uniffi::Record)]
pub struct ClockNote {
    pub trusted_unix_ms: i64,
    pub offset_minutes: i32,
    pub outage: Vec<u8>,
}

/// Instant and offset the platform should stamp while the lock is on.
#[derive(uniffi::Record, Clone, Copy)]
pub struct TrustedClock {
    pub instant_unix_ms: i64,
    pub offset_minutes: i32,
    pub locked: bool,
}

struct ClockState {
    memory: Option<Memory>,
    #[cfg(test)]
    elapsed_override: Option<i64>,
}

#[derive(Clone)]
struct Memory {
    dir: String,
    instant_ms: i64,
    elapsed_ms: i64,
    boot_count: i32,
    offset_minutes: i32,
    locked: bool,
}

struct Anchor {
    wall_ms: i64,
    elapsed_ms: i64,
    boot_count: i32,
    offset_minutes: Option<i32>,
    locked: bool,
}

enum ReadAnchor {
    Missing,
    Found(Anchor),
    Unreadable,
}

/// Compares one sample with `clock-anchor.bin` and returns the trusted instant.
///
/// `external_ms` is network or GNSS time. Zero means that clock is absent.
/// Unlocked samples keep the old wall-tracking rules. Locked samples never
/// store a disagreeing wall.
///
/// # Errors
///
/// Returns [`CoreError::Store`] when the anchor file cannot be written, or
/// when it cannot be read for a reason other than a missing or short file.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
pub fn note_clock(
    files_dir: String,
    wall_ms: i64,
    elapsed_ms: i64,
    boot_count: i32,
    offset_minutes: i32,
    locked: bool,
    external_ms: i64,
) -> Result<ClockNote, CoreError> {
    let mut state = CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = Path::new(&files_dir);
    let read = read_anchor(dir)?;
    let anchor = match read {
        ReadAnchor::Found(anchor) => Some(anchor),
        ReadAnchor::Missing => None,
        ReadAnchor::Unreadable => {
            if locked {
                return Ok(held(&state, &files_dir, wall_ms, offset_minutes));
            }
            None
        }
    };
    let Some(anchor) = anchor else {
        if locked
            && state
                .memory
                .as_ref()
                .is_some_and(|memory| memory.dir == files_dir)
        {
            return from_memory(
                &mut state,
                &files_dir,
                wall_ms,
                elapsed_ms,
                boot_count,
                offset_minutes,
                external_ms,
            );
        }
        let trusted = if external_ms > 0 {
            external_ms
        } else {
            wall_ms
        };
        write_anchor(dir, trusted, elapsed_ms, boot_count, offset_minutes, locked)?;
        remember(
            &mut state,
            &files_dir,
            trusted,
            elapsed_ms,
            boot_count,
            offset_minutes,
            locked,
        );
        return Ok(note(trusted, offset_minutes, None));
    };
    if !locked && anchor.locked {
        write_anchor(dir, wall_ms, elapsed_ms, boot_count, offset_minutes, false)?;
        remember(
            &mut state,
            &files_dir,
            wall_ms,
            elapsed_ms,
            boot_count,
            offset_minutes,
            false,
        );
        return Ok(note(wall_ms, offset_minutes, None));
    }
    if locked {
        return locked_sample(
            &mut state,
            dir,
            &files_dir,
            &anchor,
            wall_ms,
            elapsed_ms,
            boot_count,
            offset_minutes,
            external_ms,
        );
    }
    unlocked_sample(
        &mut state,
        dir,
        &files_dir,
        &anchor,
        wall_ms,
        elapsed_ms,
        boot_count,
        offset_minutes,
    )
}

/// Current trusted instant for `files_dir`, extrapolated from the anchor.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
#[must_use]
pub fn trusted_clock(files_dir: String) -> TrustedClock {
    anchored_clock(&files_dir).map_or(
        TrustedClock {
            instant_unix_ms: 0,
            offset_minutes: 0,
            locked: false,
        },
        |clock| TrustedClock {
            instant_unix_ms: clock.instant_unix_ms,
            offset_minutes: clock.offset_minutes.unwrap_or(0),
            locked: clock.locked,
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn lockin_trusted_unix_ms() -> i64 {
    live_trusted().instant_unix_ms
}

#[unsafe(no_mangle)]
pub extern "C" fn lockin_trusted_offset_minutes() -> i32 {
    live_trusted().offset_minutes
}

#[unsafe(no_mangle)]
pub extern "C" fn lockin_date_time_locked() -> i32 {
    i32::from(live_trusted().locked)
}

pub(crate) struct Anchored {
    pub instant_unix_ms: i64,
    pub offset_minutes: Option<i32>,
    pub locked: bool,
}

/// Same extrapolation `note_clock` returns. Elapsed comes from `CLOCK_BOOTTIME`
/// unless a test overrides it.
pub(crate) fn anchored_clock(files_dir: &str) -> Option<Anchored> {
    let state = CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let elapsed = elapsed_now(&state);
    let anchor = match read_anchor(Path::new(files_dir)).ok()? {
        ReadAnchor::Found(anchor) => anchor,
        ReadAnchor::Missing | ReadAnchor::Unreadable => {
            let memory = state
                .memory
                .as_ref()
                .filter(|memory| memory.dir == files_dir)?;
            Anchor {
                wall_ms: memory.instant_ms,
                elapsed_ms: memory.elapsed_ms,
                boot_count: memory.boot_count,
                offset_minutes: Some(memory.offset_minutes),
                locked: memory.locked,
            }
        }
    };
    Some(Anchored {
        instant_unix_ms: extrapolate(&anchor, elapsed),
        offset_minutes: anchor.offset_minutes,
        locked: anchor.locked,
    })
}

/// Serializes tests that move the elapsed override. The override is process-wide.
#[cfg(test)]
pub(crate) fn clock_test_guard() -> std::sync::MutexGuard<'static, ()> {
    static GUARD: Mutex<()> = Mutex::new(());
    GUARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) fn set_test_elapsed(elapsed_ms: Option<i64>) {
    let mut state = CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.elapsed_override = elapsed_ms;
}

fn live_trusted() -> TrustedClock {
    let dir = CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .memory
        .as_ref()
        .map(|memory| memory.dir.clone())
        .unwrap_or_default();
    if dir.is_empty() {
        return TrustedClock {
            instant_unix_ms: 0,
            offset_minutes: 0,
            locked: false,
        };
    }
    trusted_clock(dir)
}

fn held(state: &ClockState, files_dir: &str, wall_ms: i64, offset_minutes: i32) -> ClockNote {
    if let Some(memory) = state
        .memory
        .as_ref()
        .filter(|memory| memory.dir == files_dir)
    {
        return note(memory.instant_ms, memory.offset_minutes, Some(wall_ms));
    }
    note(0, offset_minutes, Some(wall_ms))
}

fn from_memory(
    state: &mut ClockState,
    files_dir: &str,
    wall_ms: i64,
    elapsed_ms: i64,
    boot_count: i32,
    offset_minutes: i32,
    external_ms: i64,
) -> Result<ClockNote, CoreError> {
    let Some(memory) = state.memory.clone() else {
        return Ok(note(0, offset_minutes, Some(wall_ms)));
    };
    let anchor = Anchor {
        wall_ms: memory.instant_ms,
        elapsed_ms: memory.elapsed_ms,
        boot_count: memory.boot_count,
        offset_minutes: Some(memory.offset_minutes),
        locked: true,
    };
    locked_sample(
        state,
        Path::new(files_dir),
        files_dir,
        &anchor,
        wall_ms,
        elapsed_ms,
        boot_count,
        offset_minutes,
        external_ms,
    )
}

#[allow(clippy::too_many_arguments)]
fn locked_sample(
    state: &mut ClockState,
    dir: &Path,
    files_dir: &str,
    anchor: &Anchor,
    wall_ms: i64,
    elapsed_ms: i64,
    boot_count: i32,
    offset_minutes: i32,
    external_ms: i64,
) -> Result<ClockNote, CoreError> {
    let offset = anchor.offset_minutes.unwrap_or(offset_minutes);
    let same_boot = boot_count == anchor.boot_count && elapsed_ms >= anchor.elapsed_ms;
    let (expected, trusted) = if same_boot {
        let expected = anchor
            .wall_ms
            .saturating_add(elapsed_ms.saturating_sub(anchor.elapsed_ms));
        let trusted = if external_ms > expected {
            external_ms
        } else {
            expected
        };
        (expected, trusted)
    } else {
        let lower = anchor.wall_ms.saturating_add(elapsed_ms);
        let trusted = if external_ms > 0 && external_ms >= lower {
            external_ms
        } else {
            lower
        };
        (lower, trusted)
    };
    write_anchor(dir, trusted, elapsed_ms, boot_count, offset, true)?;
    remember(
        state, files_dir, trusted, elapsed_ms, boot_count, offset, true,
    );
    let outage = (wall_ms.abs_diff(expected) > JUMP_MS).then_some(wall_ms);
    Ok(note(trusted, offset, outage))
}

#[allow(clippy::too_many_arguments)]
fn unlocked_sample(
    state: &mut ClockState,
    dir: &Path,
    files_dir: &str,
    anchor: &Anchor,
    wall_ms: i64,
    elapsed_ms: i64,
    boot_count: i32,
    offset_minutes: i32,
) -> Result<ClockNote, CoreError> {
    let same_boot = boot_count == anchor.boot_count && elapsed_ms >= anchor.elapsed_ms;
    if same_boot {
        let expected = anchor
            .wall_ms
            .saturating_add(elapsed_ms.saturating_sub(anchor.elapsed_ms));
        if wall_ms.abs_diff(expected) > JUMP_MS {
            let offset = anchor.offset_minutes.unwrap_or(offset_minutes);
            return Ok(note(expected, offset, Some(wall_ms)));
        }
        write_anchor(dir, wall_ms, elapsed_ms, boot_count, offset_minutes, false)?;
        remember(
            state,
            files_dir,
            wall_ms,
            elapsed_ms,
            boot_count,
            offset_minutes,
            false,
        );
        return Ok(note(expected, offset_minutes, None));
    }
    if wall_ms.saturating_add(JUMP_MS_I64) < anchor.wall_ms {
        return Ok(note(
            anchor.wall_ms,
            anchor.offset_minutes.unwrap_or(offset_minutes),
            Some(wall_ms),
        ));
    }
    write_anchor(dir, wall_ms, elapsed_ms, boot_count, offset_minutes, false)?;
    remember(
        state,
        files_dir,
        wall_ms,
        elapsed_ms,
        boot_count,
        offset_minutes,
        false,
    );
    Ok(note(wall_ms, offset_minutes, None))
}

fn extrapolate(anchor: &Anchor, elapsed_ms: i64) -> i64 {
    if elapsed_ms >= anchor.elapsed_ms {
        anchor
            .wall_ms
            .saturating_add(elapsed_ms.saturating_sub(anchor.elapsed_ms))
    } else {
        anchor.wall_ms.saturating_add(elapsed_ms)
    }
}

fn elapsed_now(state: &ClockState) -> i64 {
    #[cfg(test)]
    if let Some(elapsed) = state.elapsed_override {
        return elapsed;
    }
    #[cfg(not(test))]
    let _ = state;
    boottime_elapsed_ms()
}

fn boottime_elapsed_ms() -> i64 {
    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }
    unsafe extern "C" {
        fn clock_gettime(clock_id: i32, tp: *mut Timespec) -> i32;
    }
    let mut spec = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `spec` is a stack Timespec and CLOCK_BOOTTIME is a libc clock id.
    let rc = unsafe { clock_gettime(CLOCK_BOOTTIME, &raw mut spec) };
    if rc != 0 {
        return 0;
    }
    spec.tv_sec
        .saturating_mul(1_000)
        .saturating_add(spec.tv_nsec / 1_000_000)
}

fn remember(
    state: &mut ClockState,
    files_dir: &str,
    instant_ms: i64,
    elapsed_ms: i64,
    boot_count: i32,
    offset_minutes: i32,
    locked: bool,
) {
    state.memory = Some(Memory {
        dir: files_dir.to_owned(),
        instant_ms,
        elapsed_ms,
        boot_count,
        offset_minutes,
        locked,
    });
}

fn note(trusted_unix_ms: i64, offset_minutes: i32, since_unix_ms: Option<i64>) -> ClockNote {
    let outage = since_unix_ms
        .map(|since| {
            SensorOutage {
                sensor: i32::from(Sensor::Clock),
                since_unix_ms: since,
                ..SensorOutage::default()
            }
            .encode_to_vec()
        })
        .unwrap_or_default();
    ClockNote {
        trusted_unix_ms,
        offset_minutes,
        outage,
    }
}

fn read_anchor(dir: &Path) -> Result<ReadAnchor, CoreError> {
    let bytes = match fs::read(dir.join(ANCHOR_NAME)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ReadAnchor::Missing);
        }
        Err(error) => {
            return Err(CoreError::Store {
                reason: error.to_string(),
            });
        }
    };
    if bytes.len() == ANCHOR_V1 {
        return Ok(ReadAnchor::Found(Anchor {
            wall_ms: le_i64(&bytes, 0),
            elapsed_ms: le_i64(&bytes, 8),
            boot_count: le_i32(&bytes, 16),
            offset_minutes: None,
            locked: false,
        }));
    }
    if bytes.len() < ANCHOR_V2 {
        return Ok(ReadAnchor::Unreadable);
    }
    Ok(ReadAnchor::Found(Anchor {
        wall_ms: le_i64(&bytes, 0),
        elapsed_ms: le_i64(&bytes, 8),
        boot_count: le_i32(&bytes, 16),
        offset_minutes: Some(le_i32(&bytes, 20)),
        locked: bytes[24] & FLAG_LOCKED != 0,
    }))
}

fn le_i64(bytes: &[u8], at: usize) -> i64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&bytes[at..at + 8]);
    i64::from_le_bytes(raw)
}

fn le_i32(bytes: &[u8], at: usize) -> i32 {
    let mut raw = [0u8; 4];
    raw.copy_from_slice(&bytes[at..at + 4]);
    i32::from_le_bytes(raw)
}

fn write_anchor(
    dir: &Path,
    wall_ms: i64,
    elapsed_ms: i64,
    boot_count: i32,
    offset_minutes: i32,
    locked: bool,
) -> Result<(), CoreError> {
    fs::create_dir_all(dir).map_err(|error| CoreError::Store {
        reason: error.to_string(),
    })?;
    let mut bytes = [0u8; ANCHOR_V2];
    bytes[0..8].copy_from_slice(&wall_ms.to_le_bytes());
    bytes[8..16].copy_from_slice(&elapsed_ms.to_le_bytes());
    bytes[16..20].copy_from_slice(&boot_count.to_le_bytes());
    bytes[20..24].copy_from_slice(&offset_minutes.to_le_bytes());
    if locked {
        bytes[24] = FLAG_LOCKED;
    }
    let path = dir.join(ANCHOR_NAME);
    let temporary = path.with_file_name(format!("{ANCHOR_NAME}.tmp"));
    fs::write(&temporary, bytes).map_err(|error| CoreError::Store {
        reason: error.to_string(),
    })?;
    fs::rename(&temporary, &path).map_err(|error| CoreError::Store {
        reason: error.to_string(),
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lockin-clock-{label}-{}-{}",
            std::process::id(),
            label.len()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn path_of(dir: &Path) -> String {
        dir.to_str().expect("utf8").to_owned()
    }

    fn anchor_wall(dir: &Path) -> i64 {
        let bytes = fs::read(dir.join(ANCHOR_NAME)).expect("anchor");
        i64::from_le_bytes(bytes[0..8].try_into().expect("8"))
    }

    fn sample(path: String, wall: i64, elapsed: i64, boot: i32, locked: bool) -> ClockNote {
        note_clock(path, wall, elapsed, boot, -300, locked, 0).expect("clock")
    }

    #[test]
    fn a_same_boot_jump_past_two_minutes_is_a_clock_outage() {
        let dir = scratch("jump");
        let path = path_of(&dir);
        let first = sample(path.clone(), 1_000_000, 10_000, 1, false);
        assert_eq!(first.outage, Vec::<u8>::new());
        let jumped = sample(path, 1_200_000, 11_000, 1, false);
        let outage = SensorOutage::decode(jumped.outage.as_slice()).expect("outage");
        assert_eq!(outage.sensor(), Sensor::Clock);
        assert_eq!(outage.since_unix_ms, 1_200_000);
        assert_eq!(jumped.trusted_unix_ms, 1_001_000);
        assert_eq!(anchor_wall(&dir), 1_000_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_small_step_updates_the_anchor() {
        let dir = scratch("step");
        let path = path_of(&dir);
        sample(path.clone(), 5_000, 100, 3, false);
        let next = sample(path, 6_000, 1_100, 3, false);
        assert_eq!(next.outage, Vec::<u8>::new());
        assert_eq!(next.trusted_unix_ms, 6_000);
        assert_eq!(anchor_wall(&dir), 6_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reboot_with_the_wall_set_back_is_an_outage() {
        let dir = scratch("back");
        let path = path_of(&dir);
        sample(path.clone(), 5_000_000, 50_000, 1, false);
        let back = sample(path, 4_800_000, 100, 2, false);
        let outage = SensorOutage::decode(back.outage.as_slice()).expect("outage");
        assert_eq!(outage.sensor(), Sensor::Clock);
        assert_eq!(outage.since_unix_ms, 4_800_000);
        assert_eq!(back.trusted_unix_ms, 5_000_000);
        assert_eq!(anchor_wall(&dir), 5_000_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reboot_with_the_wall_ahead_is_not_an_outage() {
        let dir = scratch("ahead");
        let path = path_of(&dir);
        sample(path.clone(), 5_000_000, 50_000, 1, false);
        let ahead = sample(path, 8_600_000, 100, 2, false);
        assert_eq!(ahead.outage, Vec::<u8>::new());
        assert_eq!(ahead.trusted_unix_ms, 8_600_000);
        assert_eq!(anchor_wall(&dir), 8_600_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_locked_same_boot_nudge_stays_on_elapsed_time() {
        let dir = scratch("nudge");
        let path = path_of(&dir);
        sample(path.clone(), 1_000_000, 10_000, 1, true);
        let nudged = sample(path.clone(), 1_090_000, 11_000, 1, true);
        assert_eq!(nudged.outage, Vec::<u8>::new());
        assert_eq!(nudged.trusted_unix_ms, 1_001_000);
        assert_eq!(anchor_wall(&dir), 1_001_000);
        let next = sample(path, 9_000_000, 12_000, 1, true);
        assert_eq!(next.trusted_unix_ms, 1_002_000);
        assert_eq!(anchor_wall(&dir), 1_002_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_locked_same_boot_set_of_three_hours_stays_on_elapsed_time() {
        let dir = scratch("hours");
        let path = path_of(&dir);
        sample(path.clone(), 1_000_000, 10_000, 1, true);
        let jumped = sample(path.clone(), 1_000_000 + 3 * 3_600_000, 11_000, 1, true);
        let outage = SensorOutage::decode(jumped.outage.as_slice()).expect("outage");
        assert_eq!(outage.sensor(), Sensor::Clock);
        assert_eq!(jumped.trusted_unix_ms, 1_001_000);
        assert_eq!(anchor_wall(&dir), 1_001_000);
        let next = sample(path, 1_000_000 + 3 * 3_600_000, 13_000, 1, true);
        assert_eq!(next.trusted_unix_ms, 1_003_000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_locked_reboot_forward_does_not_take_the_new_wall() {
        let dir = scratch("forward");
        let path = path_of(&dir);
        sample(path.clone(), 5_000_000, 50_000, 1, true);
        let ahead = sample(path, 8_600_000, 100, 2, true);
        assert_eq!(ahead.trusted_unix_ms, 5_000_100);
        assert_eq!(anchor_wall(&dir), 5_000_100);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_locked_reboot_back_adds_elapsed_since_boot() {
        let dir = scratch("reboot-back");
        let path = path_of(&dir);
        sample(path.clone(), 5_000_000, 50_000, 1, true);
        let back = sample(path, 4_800_000, 100, 2, true);
        assert_eq!(back.trusted_unix_ms, 5_000_100);
        assert_eq!(anchor_wall(&dir), 5_000_100);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_twenty_byte_anchor_still_loads() {
        let dir = scratch("short");
        let path = path_of(&dir);
        let mut bytes = [0u8; ANCHOR_V1];
        bytes[0..8].copy_from_slice(&1_000_000_i64.to_le_bytes());
        bytes[8..16].copy_from_slice(&10_000_i64.to_le_bytes());
        bytes[16..20].copy_from_slice(&1_i32.to_le_bytes());
        fs::write(dir.join(ANCHOR_NAME), bytes).expect("write");
        let jumped = sample(path, 1_000_000 + 3 * 3_600_000, 11_000, 1, true);
        assert_eq!(jumped.trusted_unix_ms, 1_001_000);
        assert_eq!(jumped.offset_minutes, -300);
        let _ = fs::remove_dir_all(&dir);
    }
}
