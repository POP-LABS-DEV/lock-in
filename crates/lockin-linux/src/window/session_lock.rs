//! Detects an active graphical session lock (hyprlock / swaylock / waylock / gtklock)
//! so window enforcement can pause browser-extension closes while the user cannot interact.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Lockscreen process names (`/proc/<pid>/comm`) that mean the session is locked.
pub const LOCKSCREEN_COMMS: &[&str] = &["hyprlock", "swaylock", "waylock", "gtklock"];

/// Reuse the lockscreen check across callers (`recheck_tick`, `screen`, `on_demand`)
/// so multiple tasks do not rescan `/proc` several times per second.
const LOCK_CACHE_TTL: Duration = Duration::from_millis(2_500);

#[derive(Default)]
struct LockCache {
    by_uid: HashMap<u32, (Instant, bool, Option<u32>)>,
}

static LOCK_CACHE: OnceLock<Mutex<LockCache>> = OnceLock::new();

fn lock_cache() -> &'static Mutex<LockCache> {
    LOCK_CACHE.get_or_init(|| Mutex::new(LockCache::default()))
}

/// True when a known lockscreen process is running as `uid`.
///
/// Hyprland's hyprlock is a layer-shell surface, so `hyprctl activewindow` still reports the
/// underlying app (often Zen). Without this check, a lock-time native-host disconnect or
/// heartbeat stall looks like "browser without extension" and Lock-In closes the browser.
#[must_use]
pub fn session_is_locked(uid: u32) -> bool {
    let now = Instant::now();
    {
        let cache = lock_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&(at, locked, pid)) = cache.by_uid.get(&uid) {
            if let Some(lock_pid) = pid {
                let p = PathBuf::from(format!("/proc/{lock_pid}"));
                if comm_is_lockscreen(&p) && proc_uid(&p) == Some(uid) {
                    return true;
                }
            } else if now.saturating_duration_since(at) < LOCK_CACHE_TTL {
                return locked;
            }
        }
    }
    let found_pid = find_lockscreen_pid_for_uid(uid);
    let locked = found_pid.is_some();
    let mut cache = lock_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.by_uid.insert(uid, (now, locked, found_pid));
    locked
}

/// Scans `/proc` for a lockscreen `comm` owned by `uid`.
#[must_use]
pub fn lockscreen_running_for_uid(uid: u32) -> bool {
    find_lockscreen_pid_for_uid(uid).is_some()
}

fn find_lockscreen_pid_for_uid(uid: u32) -> Option<u32> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return None;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        let path = entry.path();
        if !comm_is_lockscreen(&path) {
            continue;
        }
        if proc_uid(&path) == Some(uid) {
            return Some(pid);
        }
    }
    None
}

fn comm_is_lockscreen(proc_dir: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(proc_dir.join("comm")) else {
        return false;
    };
    let comm = raw.trim();
    LOCKSCREEN_COMMS.contains(&comm)
}

fn proc_uid(proc_dir: &Path) -> Option<u32> {
    let status = fs::read_to_string(proc_dir.join("status")).ok()?;
    for line in status.lines() {
        let Some(rest) = line.strip_prefix("Uid:") else {
            continue;
        };
        // Uid: real effective saved fs
        let real = rest.split_whitespace().next()?;
        return real.parse().ok();
    }
    None
}

/// Pure helper for tests: does this `/proc/.../comm` value count as a lockscreen?
#[must_use]
pub fn is_lockscreen_comm(comm: &str) -> bool {
    let trimmed = comm.trim();
    LOCKSCREEN_COMMS.contains(&trimmed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_lockscreen_comms_match() {
        assert!(is_lockscreen_comm("hyprlock"));
        assert!(is_lockscreen_comm("swaylock\n"));
        assert!(is_lockscreen_comm("waylock"));
        assert!(is_lockscreen_comm("gtklock"));
        assert!(!is_lockscreen_comm("zen"));
        assert!(!is_lockscreen_comm("hyprland"));
        assert!(!is_lockscreen_comm(""));
    }
}
