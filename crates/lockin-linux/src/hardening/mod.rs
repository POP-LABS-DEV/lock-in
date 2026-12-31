//! Coordinated Linux system hardening (`LinuxProtections`).

pub mod app_overwrite;
pub mod fs_ops;
pub mod polkit;
pub mod root_sweep;
pub mod source_freeze;
pub mod sudoers;
pub mod systemd;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

use lockin_proto::commitment::v1::LinuxProtections;

use crate::paths::LinuxPaths;

/// Default cooldown between identical canary tamper appends so an unrecoverable
/// host condition cannot flood `tamper-log.pb`.
pub const TAMPER_COOLDOWN_MS: i64 = 5 * 60 * 1_000;
const MAX_TRACKED_TAMPER_KEYS: usize = 256;

/// Suppresses duplicate `(kind, detail)` canary tamper reports within a cooldown window.
#[derive(Debug, Default)]
pub struct TamperRateLimiter {
    last_recorded: HashMap<(i32, String), i64>,
    cooldown_ms: i64,
}

impl TamperRateLimiter {
    #[must_use]
    pub fn new(cooldown_ms: i64) -> Self {
        Self {
            last_recorded: HashMap::new(),
            cooldown_ms: cooldown_ms.max(0),
        }
    }

    /// Returns `true` when `(kind, detail)` should be appended to `tamper-log.pb`.
    pub fn should_record(&mut self, kind: i32, detail: &str, now_unix_ms: i64) -> bool {
        if let Some(&prev) = self.last_recorded.get(&(kind, detail.to_owned()))
            && now_unix_ms >= prev
            && now_unix_ms.saturating_sub(prev) < self.cooldown_ms
        {
            return false;
        }
        if self.last_recorded.len() >= MAX_TRACKED_TAMPER_KEYS {
            let cooldown = self.cooldown_ms;
            self.last_recorded.retain(|_, &mut prev| {
                now_unix_ms >= prev && now_unix_ms.saturating_sub(prev) < cooldown
            });
            if self.last_recorded.len() >= MAX_TRACKED_TAMPER_KEYS {
                self.last_recorded.clear();
            }
        }
        self.last_recorded
            .insert((kind, detail.to_owned()), now_unix_ms);
        true
    }
}

/// Applies or releases all scoped Linux protections based on active lock state,
/// `LinuxProtections`, and `protect_app_overwrite`.
///
/// # Errors
/// Returns an IO error if a required hardening drop-in cannot be written.
pub fn reconcile(
    paths: &LinuxPaths,
    locked: bool,
    protections: &LinuxProtections,
    protect_app_overwrite: bool,
    username: Option<&str>,
    now_unix_ms: i64,
) -> io::Result<()> {
    let resolved_user = root_sweep::resolve_locked_username(username);
    let extra_roots: Vec<PathBuf> = protections
        .source_roots
        .iter()
        .map(|r| PathBuf::from(&r.path))
        .collect();

    // Unlock drop-in dirs before updating systemd files inside them.
    app_overwrite::unlock_dropin_dirs(paths);

    let enforce_lifecycle =
        (locked && protections.protect_daemon_lifecycle) || protect_app_overwrite;
    // Allow `systemctl restart lockind` during upgrades when app overwrite protection is OFF
    // (while stop/kill/disable/mask stay denied when lifecycle protection is ON).
    let allow_restart = !protect_app_overwrite
        && (source_freeze::active_lease(paths, now_unix_ms).is_some()
            || !protections.protect_daemon_lifecycle
            || locked);

    if enforce_lifecycle {
        systemd::engage(paths, allow_restart)?;
        if let Some(ref user) = resolved_user {
            sudoers::engage(paths, user, allow_restart)?;
            polkit::engage(paths, user, allow_restart)?;
        }
    } else {
        systemd::release(paths)?;
        sudoers::release(paths)?;
        polkit::release(paths)?;
    }

    if protect_app_overwrite {
        app_overwrite::engage(paths, resolved_user.as_deref(), &extra_roots)?;
    } else {
        app_overwrite::release(paths)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tamper_rate_limiter_deduplicates_within_cooldown_and_allows_distinct_events() {
        let mut limiter = TamperRateLimiter::new(300_000);
        assert!(limiter.should_record(15, "hook altered", 1_000));
        assert!(!limiter.should_record(15, "hook altered", 3_000));
        assert!(!limiter.should_record(15, "hook altered", 300_999));
        // Distinct detail or kind still records immediately.
        assert!(limiter.should_record(15, "binary missing", 3_000));
        assert!(limiter.should_record(11, "hook altered", 3_000));
        // Once cooldown elapses, the original key records again.
        assert!(limiter.should_record(15, "hook altered", 301_000));
    }
}
