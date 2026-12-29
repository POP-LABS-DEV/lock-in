//! Scoped sudoers drop-in (`/etc/sudoers.d/99-lockin`).
//!
//! Strictly obeys `.cursor/rules/scoped-system-changes.mdc` (Guardrail 2):
//! - ONLY denies stop, kill, restart (unless `allow_install_restart`), disable, mask, and reset-failed
//!   of `lockind` and `lockind-watchdog`, plus `pkill`/`killall`/`rm`/`chattr` on Lock-In files.
//! - NEVER emits `!ALL` or `Defaults !authenticate`.
//! - `sudo pacman`, `sudo stash`, unrelated `systemctl`, and `pkexec` continue working.

use std::fs;
use std::io;
use std::process::Command;

use crate::hardening::fs_ops::{remove_protected, write_protected};
use crate::paths::LinuxPaths;

/// Validates a Linux username before interpolating into sudoers/polkit.
#[must_use]
pub fn valid_username(user: &str) -> bool {
    !user.is_empty()
        && user != "root"
        && user.len() <= 32
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// Renders `/etc/sudoers.d/99-lockin` for `username`.
///
/// # Errors
/// Returns an invalid-input error if `username` is `"root"` or malformed.
pub fn render_sudoers(username: &str, allow_install_restart: bool) -> io::Result<String> {
    if !valid_username(username) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid non-root username",
        ));
    }
    let mut cmds = vec![
        "/usr/bin/systemctl stop *lockind*",
        "/usr/bin/systemctl kill *lockind*",
        "/usr/bin/systemctl disable *lockind*",
        "/usr/bin/systemctl mask *lockind*",
        "/usr/bin/systemctl reset-failed *lockind*",
        "/usr/bin/pkill *lockind*",
        "/usr/bin/killall *lockind*",
        "/usr/bin/rm *lockind*",
        "/usr/bin/rm */usr/bin/lockin*",
        "/usr/bin/rm */usr/lib/lockin*",
        "/usr/bin/rm *99-lockin*",
        "/usr/bin/rm *49-lockin*",
        "/usr/bin/rm *lockin-protect*",
        "/usr/bin/cp */usr/bin/lockin*",
        "/usr/bin/cp */usr/lib/lockin*",
        "/usr/bin/install */usr/bin/lockin*",
        "/usr/bin/install */usr/lib/lockin*",
        "/usr/bin/mv */usr/bin/lockin*",
        "/usr/bin/mv */usr/lib/lockin*",
        "/usr/bin/chattr *lockind*",
        "/usr/bin/chattr */usr/bin/lockin*",
        "/usr/bin/chattr */usr/lib/lockin*",
        "/usr/bin/chattr */var/lib/lockin*",
        "/usr/bin/chattr *99-lockin*",
        "/usr/bin/chattr *49-lockin*",
        "/usr/bin/chattr *lockin-protect*",
        "/usr/bin/chattr *lockin-release*",
        "/usr/bin/chmod *lockin-release*",
        "/usr/bin/chown *lockin-release*",
    ];
    if !allow_install_restart {
        cmds.insert(2, "/usr/bin/systemctl restart *lockind*");
    }
    let joined = cmds.join(", \\\n    ");
    Ok(format!(
        "# Managed by Lock-In v2 (scoped to lockind lifecycle only)\n\
         Cmnd_Alias LOCKIN_STOP = \\\n    {joined}\n\
         {username} ALL=(ALL:ALL) !LOCKIN_STOP\n"
    ))
}

/// Verifies `render_sudoers` output never violates Guardrail 2.
#[must_use]
pub fn sudoers_stays_scoped(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    !text.contains("!ALL")
        && !lower.contains("!authenticate")
        && !lower.contains("pacman")
        && !lower.contains("stash")
        && !lower.contains("pkexec")
        && text.contains("!LOCKIN_STOP")
}

/// Writes `/etc/sudoers.d/99-lockin` (`0440`, validated with `visudo -c -f` in production, `+i`).
///
/// # Errors
/// Returns an IO error if validation or write fails.
pub fn engage(paths: &LinuxPaths, username: &str, allow_install_restart: bool) -> io::Result<()> {
    let text = render_sudoers(username, allow_install_restart)?;
    if !sudoers_stays_scoped(&text) {
        return Err(io::Error::other("generated sudoers failed scope check"));
    }
    let prod = paths.is_production();
    if fs::read(&paths.sudoers_file).is_ok_and(|existing| existing == text.as_bytes()) {
        return Ok(());
    }
    if prod {
        let check_path = paths.state_dir.join("99-lockin.visudo-check");
        fs::create_dir_all(&paths.state_dir)?;
        fs::write(&check_path, &text)?;
        let status = Command::new("visudo")
            .args(["-c", "-f"])
            .arg(&check_path)
            .status();
        let _ = fs::remove_file(&check_path);
        match status {
            Ok(s) if s.success() => {}
            Ok(s) => return Err(io::Error::other(format!("visudo rejected drop-in: {s}"))),
            Err(err) => return Err(err),
        }
    }
    write_protected(&paths.sudoers_file, text.as_bytes(), 0o440, true, prod)
}

/// Removes `/etc/sudoers.d/99-lockin`.
///
/// # Errors
/// Returns an IO error if removal fails.
pub fn release(paths: &LinuxPaths) -> io::Result<()> {
    remove_protected(&paths.sudoers_file, paths.is_production())
}
