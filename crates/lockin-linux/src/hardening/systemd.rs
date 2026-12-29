//! Dynamic systemd `RefuseManualStop=yes`, watchdog, and cron self-protection.
//!
//! Strictly scoped to `lockind.service` and `lockind-watchdog.service` only.

use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;

use crate::hardening::fs_ops::{remove_protected, write_protected};
use crate::paths::LinuxPaths;

/// Renders the systemd drop-in for the long-running `lockind.service`.
/// When `allow_install_restart` is true (active `SourceEditGrant`), `RefuseManualStop=yes`
/// is omitted so `just linux install-prod` can restart the daemon while stop/disable/mask stay denied.
#[must_use]
pub fn render_dropin(allow_install_restart: bool) -> String {
    let mut out = String::from("[Unit]\n");
    if !allow_install_restart {
        out.push_str("RefuseManualStop=yes\n");
    }
    out.push_str(
        "StartLimitIntervalSec=0\n\n[Service]\nRestart=always\nRestartSec=1\nLimitNOFILE=65536\nEnvironment=MALLOC_ARENA_MAX=2\n",
    );
    out
}

/// Drop-in for `lockind-watchdog.service` (`Type=oneshot`).
///
/// systemd rejects `Restart=always` on a oneshot unit, and `enable --now` then fails.
/// Writing that drop-in on every bundle sync made `lockind` reload systemd in a loop.
#[must_use]
pub fn render_oneshot_dropin(allow_install_restart: bool) -> String {
    let mut out = String::from("[Unit]\n");
    if !allow_install_restart {
        out.push_str("RefuseManualStop=yes\n");
    }
    out.push_str("StartLimitIntervalSec=0\n");
    out
}

/// Renders `/etc/cron.d/lockin-watchdog` backup entry.
#[must_use]
pub fn render_cron_watchdog(lib_dir: &str) -> String {
    format!("* * * * * root \"{lib_dir}/lockind-watchdog\" --once\n")
}

/// Engages systemd `RefuseManualStop`, protection flag, and watchdog cron.
///
/// # Errors
/// Returns an IO error if any drop-in cannot be written.
pub fn engage(paths: &LinuxPaths, allow_install_restart: bool) -> io::Result<()> {
    let prod = paths.is_production();
    let service_dropin = render_dropin(allow_install_restart);
    let oneshot_dropin = render_oneshot_dropin(allow_install_restart);
    let cron = render_cron_watchdog(&paths.lib_dir.to_string_lossy());

    let service_same = same_bytes(&paths.systemd_lockind_dropin, service_dropin.as_bytes());
    let oneshot_same = same_bytes(&paths.systemd_watchdog_dropin, oneshot_dropin.as_bytes());
    let cron_same = same_bytes(&paths.cron_watchdog_file, cron.as_bytes());
    let flag_same = same_bytes(&paths.protection_active_flag, b"1\n");
    if service_same && oneshot_same && cron_same && flag_same {
        return Ok(());
    }

    write_protected(&paths.protection_active_flag, b"1\n", 0o644, true, prod)?;
    write_protected(
        &paths.systemd_lockind_dropin,
        service_dropin.as_bytes(),
        0o644,
        true,
        prod,
    )?;
    write_protected(
        &paths.systemd_watchdog_dropin,
        oneshot_dropin.as_bytes(),
        0o644,
        true,
        prod,
    )?;
    write_protected(
        &paths.cron_watchdog_file,
        cron.as_bytes(),
        0o644,
        true,
        prod,
    )?;

    // A matching drop-in must not `daemon-reload`. Reloading on every sync
    // stalled NetworkManager and cancelled the login pinentry.
    if prod && !(service_same && oneshot_same) {
        let _ = Command::new("systemctl").arg("daemon-reload").status();
        for unit in [
            "lockind.service",
            "lockind-watchdog.service",
            "lockind-watchdog.timer",
        ] {
            let _ = Command::new("systemctl").args(["unmask", unit]).status();
            let _ = Command::new("systemctl")
                .args(["enable", "--now", unit])
                .status();
        }
    }
    Ok(())
}

fn same_bytes(path: &Path, bytes: &[u8]) -> bool {
    fs::read(path).is_ok_and(|existing| existing == bytes)
}

/// Releases systemd self-protection drop-ins and protection flag on unlock or decommission.
///
/// # Errors
/// Returns an IO error if removal fails.
pub fn release(paths: &LinuxPaths) -> io::Result<()> {
    let prod = paths.is_production();
    remove_protected(&paths.protection_active_flag, prod)?;
    remove_protected(&paths.systemd_lockind_dropin, prod)?;
    remove_protected(&paths.systemd_watchdog_dropin, prod)?;
    remove_protected(&paths.cron_watchdog_file, prod)?;
    if prod {
        let _ = Command::new("systemctl").arg("daemon-reload").status();
    }
    Ok(())
}
