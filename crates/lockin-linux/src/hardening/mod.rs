//! Coordinated Linux system hardening (`LinuxProtections`).

pub mod app_overwrite;
pub mod fs_ops;
pub mod polkit;
pub mod root_sweep;
pub mod source_freeze;
pub mod sudoers;
pub mod systemd;

use std::io;
use std::path::PathBuf;

use lockin_proto::commitment::v1::LinuxProtections;

use crate::paths::LinuxPaths;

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
