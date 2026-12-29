//! Scoped Polkit rule (`/etc/polkit-1/rules.d/49-lockin.rules`) + legacy PAM/SSH cleanup.
//!
//! Strictly obeys `.cursor/rules/scoped-system-changes.mdc` (Guardrail 2):
//! - ONLY denies `org.freedesktop.systemd1.{manage-units,manage-unit-files}` on `*lockind*`.
//! - NEVER denies `org.freedesktop.policykit.exec`, PackageKit, accounts, or unrelated units.
//! - NEVER edits PAM or `sshd` on engage (only cleans up legacy v1 remnants on release).

use std::io;
use std::path::Path;

use crate::hardening::fs_ops::{remove_protected, write_protected};
use crate::hardening::sudoers::valid_username;
use crate::paths::LinuxPaths;

/// Renders `/etc/polkit-1/rules.d/49-lockin.rules` for `username`.
///
/// # Errors
/// Returns an invalid-input error if `username` is `"root"` or malformed.
pub fn render_polkit(username: &str, allow_install_restart: bool) -> io::Result<String> {
    if !valid_username(username) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid non-root username",
        ));
    }
    let verbs = if allow_install_restart {
        r#"["stop", "kill", "disable", "mask", "reset-failed"]"#
    } else {
        r#"["stop", "kill", "restart", "disable", "mask", "reset-failed"]"#
    };
    Ok(format!(
        "// Managed by Lock-In v2 (scoped to lockind lifecycle only)\n\
         polkit.addRule(function(action, subject) {{\n\
             if (subject.user !== \"{username}\") return;\n\
             if (action.id !== \"org.freedesktop.systemd1.manage-units\" &&\n\
                 action.id !== \"org.freedesktop.systemd1.manage-unit-files\") return;\n\
             var unit = action.lookup(\"unit\") || \"\";\n\
             if (unit.indexOf(\"lockind\") === -1) return;\n\
             var verb = action.lookup(\"verb\") || \"\";\n\
             var denied = {verbs};\n\
             if (denied.indexOf(verb) !== -1) {{\n\
                 return polkit.Result.NO;\n\
             }}\n\
         }});\n"
    ))
}

/// Verifies `render_polkit` output stays strictly scoped to `lockind` systemd units.
#[must_use]
pub fn polkit_stays_scoped(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    text.contains("unit.indexOf(\"lockind\")")
        && !lower.contains("policykit.exec")
        && !lower.contains("packagekit")
        && !lower.contains("accounts")
        && !lower.contains("pacman")
        && !lower.contains("stash")
}

/// Writes `/etc/polkit-1/rules.d/49-lockin.rules` (`0644`, `+i` in production).
///
/// # Errors
/// Returns an IO error if write fails.
pub fn engage(paths: &LinuxPaths, username: &str, allow_install_restart: bool) -> io::Result<()> {
    let text = render_polkit(username, allow_install_restart)?;
    if !polkit_stays_scoped(&text) {
        return Err(io::Error::other("generated polkit rule failed scope check"));
    }
    write_protected(
        &paths.polkit_file,
        text.as_bytes(),
        0o644,
        true,
        paths.is_production(),
    )
}

/// Removes `/etc/polkit-1/rules.d/49-lockin.rules` and strips any legacy v1 PAM/SSH leftovers.
///
/// # Errors
/// Returns an IO error if removal fails.
pub fn release(paths: &LinuxPaths) -> io::Result<()> {
    let prod = paths.is_production();
    remove_protected(&paths.polkit_file, prod)?;
    if prod {
        cleanup_legacy_pam_ssh();
    }
    Ok(())
}

/// Cleanup-only removal of ancient v1 PAM/SSH drop-ins (never installed by v2).
fn cleanup_legacy_pam_ssh() {
    for legacy in [
        "/etc/pam.d/lockin-deny-su",
        "/etc/pam.d/lockin-deny-root-login",
        "/etc/ssh/sshd_config.d/99-lockin.conf",
    ] {
        let _ = remove_protected(Path::new(legacy), true);
    }
}
