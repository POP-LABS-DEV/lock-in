//! One-shot escalation sweep on lock engagement + locked non-root username resolution.
//!
//! Strictly obeys `.cursor/rules/scoped-system-changes.mdc`:
//! - `on_lock_transition()` runs ONLY ONCE when protection transitions off -> on, never in a loop.
//! - Resolves the real non-root desktop user and refuses `"root"`.

use std::fs;
use std::process::Command;

use crate::hardening::sudoers::valid_username;

const SWEEP_COMMS: &[&str] = &["sudo", "su", "doas"];

/// Resolves the primary non-root desktop username for scoped sudoers/polkit rules.
#[must_use]
pub fn resolve_locked_username(explicit: Option<&str>) -> Option<String> {
    if let Some(u) = explicit
        && valid_username(u)
    {
        return Some(u.to_owned());
    }
    for var in ["LOCKIN_LOCKED_USER", "SUDO_USER", "USER", "LOGNAME"] {
        if let Ok(val) = std::env::var(var)
            && valid_username(&val)
        {
            return Some(val);
        }
    }
    // Fallback: inspect `/etc/passwd` for the first regular interactive user (uid >= 1000).
    let passwd = fs::read_to_string("/etc/passwd").ok()?;
    for line in passwd.lines() {
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() < 7 {
            continue;
        }
        let Ok(uid) = cols[2].parse::<u32>() else {
            continue;
        };
        if (1000..60_000).contains(&uid)
            && !cols[6].ends_with("nologin")
            && !cols[6].ends_with("false")
            && valid_username(cols[0])
        {
            return Some(cols[0].to_owned());
        }
    }
    None
}

/// One-shot credential invalidation (`sudo -K`) + single sweep of lingering `sudo`/`su`/`doas`
/// processes belonging to `user_uid`. Never called from a repeating timer!
pub fn on_lock_transition(username: &str, user_uid: u32, production: bool) {
    if !production || !valid_username(username) || user_uid == 0 {
        return;
    }
    let _ = Command::new("runuser")
        .args(["-u", username, "--", "sudo", "-K"])
        .status();
    let Ok(entries) = fs::read_dir("/proc") else {
        return;
    };
    let my_pid = std::process::id();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == my_pid {
            continue;
        }
        let Ok(comm) = fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        if !SWEEP_COMMS.contains(&comm.trim()) {
            continue;
        }
        let Ok(loginuid) = fs::read_to_string(entry.path().join("loginuid")) else {
            continue;
        };
        if loginuid.trim().parse::<u32>().ok() == Some(user_uid) {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
        }
    }
}
