//! Scoped Mac hardening. Protects Lock-In launchd jobs and policy files only.
//!
//! Never disables brew, Terminal, or unrelated `launchctl` jobs.
//! Source freeze uses `chflags uchg` on Lock-In policy/state files, not `chattr +i`.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use lockin_proto::commitment::v1::MacProtections;
use lockin_proto::sync::v1::PolicyBundle;

use crate::paths::MacPaths;

/// launchd labels Lock-In may keep alive. Nothing else.
pub const PROTECTED_LABELS: &[&str] = &["dev.lockin.lockind", "dev.lockin.lockind-watchdog"];

/// Active Mac protections from the bundle, or defaults.
#[must_use]
pub fn active_mac_protections(bundle: &PolicyBundle) -> MacProtections {
    bundle
        .commitment
        .as_ref()
        .and_then(|c| c.levels.iter().find(|l| l.id == c.active_level_id))
        .and_then(|l| l.protections.as_ref())
        .and_then(|p| p.macos.clone())
        .unwrap_or_default()
}

/// Reconcile lifecycle flag, policy-file immutable flags, and the protection marker.
pub fn reconcile(paths: &MacPaths, locked: bool, prot: &MacProtections) {
    if locked {
        let _ = fs::write(&paths.protection_active_flag, b"1");
    } else {
        let _ = fs::remove_file(&paths.protection_active_flag);
    }
    if locked && prot.freeze_policy_files {
        freeze_policy_files(&paths.state_dir, true);
        freeze_source_roots(paths, &prot.source_roots, true);
    } else {
        freeze_policy_files(&paths.state_dir, false);
        freeze_source_roots(paths, &prot.source_roots, false);
    }
    if locked && prot.protect_daemon_lifecycle {
        protect_launchd_jobs(paths, true);
    } else {
        protect_launchd_jobs(paths, false);
    }
    if locked && prot.lock_date_time {
        lock_datetime(true);
    } else if paths.is_production() {
        lock_datetime(false);
    }
    if locked && prot.enforce_managed_browser_policies {
        write_browser_policies(paths);
    }
}

fn freeze_source_roots(
    paths: &MacPaths,
    roots: &[lockin_proto::commitment::v1::SourceRoot],
    freeze: bool,
) {
    let flag = if freeze { "uchg" } else { "nouchg" };
    let allow = allowlisted_roots(paths);
    for root in roots {
        let path = Path::new(&root.path);
        if !path.exists() {
            continue;
        }
        if !is_lockin_root(path) {
            continue;
        }
        let _ = safe_chflags(path, flag, &allow);
    }
}

fn is_lockin_root(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.contains("Lock-In") || text.contains("lockin") || text.contains("lock-in")
}

fn protect_launchd_jobs(paths: &MacPaths, locked: bool) {
    let allow = allowlisted_roots(paths);
    for label in PROTECTED_LABELS {
        let plist = paths.launchd_dir.join(format!("{label}.plist"));
        if !plist.exists() {
            continue;
        }
        let flag = if locked { "uchg" } else { "nouchg" };
        let _ = safe_chflags(&plist, flag, &allow);
    }
}

fn lock_datetime(locked: bool) {
    // Only enforce NTP when date/time lock is active; never disable macOS NTP when unlocked.
    if !locked || !nix_is_root() {
        return;
    }
    let _ = Command::new("systemsetup")
        .args(["-setusingnetworktime", "on"])
        .status();
}

fn nix_is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| s.trim() == "0")
}

fn write_browser_policies(paths: &MacPaths) {
    let firefox = r#"{"policies":{"ExtensionSettings":{"lockin@lockin.dev":{"installation_mode":"force_installed"}}}}"#;
    if let Some(parent) = paths.firefox_policy.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&paths.firefox_policy, firefox);
}

/// `chflags uchg` / `nouchg` on Lock-In policy files only.
pub fn freeze_policy_files(state_dir: &Path, freeze: bool) {
    let names = [
        "policy_store.pb",
        "policy_bundle.pb",
        "clock-anchor.bin",
        "device_ed25519",
    ];
    let flag = if freeze { "uchg" } else { "nouchg" };
    let allow = [state_dir.to_path_buf()];
    for name in names {
        let path = state_dir.join(name);
        if path.exists() {
            let _ = safe_chflags(&path, flag, &allow);
        }
    }
}

fn allowlisted_roots(paths: &MacPaths) -> Vec<PathBuf> {
    let mut roots = vec![
        paths.state_dir.clone(),
        paths.launchd_dir.clone(),
        paths.bin_dir.clone(),
        PathBuf::from("/Library/Lock-In"),
        PathBuf::from("/Library/Application Support/Lock-In"),
        PathBuf::from("/Library/LaunchDaemons"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        let home = PathBuf::from(home);
        roots.push(home.join("Library/Lock-In"));
        roots.push(home.join("Library/Application Support/Lock-In"));
        roots.push(home.join("Library/Application Support/Lock-In-dev"));
        roots.push(home.join("Library/LaunchAgents"));
    }
    roots
}

fn path_has_parent_dir(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::ParentDir))
}

fn safe_chflags(path: &Path, flag: &str, allow_roots: &[PathBuf]) -> std::io::Result<()> {
    if path_has_parent_dir(path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing chflags on a path containing '..'",
        ));
    }
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing chflags on a symlink",
        ));
    }
    let canon = fs::canonicalize(path)?;
    let allowed = allow_roots.iter().any(|root| {
        fs::canonicalize(root)
            .ok()
            .is_some_and(|canon_root| canon.starts_with(&canon_root))
            || canon.starts_with(root)
    });
    if !allowed {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "chflags path is outside Lock-In allowlisted roots",
        ));
    }
    let status = Command::new("chflags")
        .args(["-h", flag, &canon.to_string_lossy()])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("chflags failed"))
    }
}

/// True when a launchd label is one Lock-In is allowed to protect.
#[must_use]
pub fn label_is_lockin_job(label: &str) -> bool {
    PROTECTED_LABELS.contains(&label)
}

/// Recovery: clear uchg on Lock-In state files only.
pub fn thaw_policy_files(state_dir: &Path) {
    freeze_policy_files(state_dir, false);
}

/// Source-edit lease stored beside policy files.
pub mod source_freeze {
    use super::MacPaths;
    use serde::{Deserialize, Serialize};

    /// Timed thaw of Lock-In policy files.
    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct SourceEditLease {
        pub paths: Vec<String>,
        pub starts_at_unix_ms: i64,
        pub ends_at_unix_ms: i64,
    }

    /// Grant a lease and thaw policy files.
    ///
    /// # Errors
    /// IO error writing the lease file.
    pub fn grant_lease(
        paths: &MacPaths,
        _roots: &[lockin_proto::commitment::v1::SourceRoot],
        req_paths: Vec<String>,
        now: i64,
        ends_at: i64,
    ) -> std::io::Result<SourceEditLease> {
        super::freeze_policy_files(&paths.state_dir, false);
        let lease = SourceEditLease {
            paths: req_paths,
            starts_at_unix_ms: now,
            ends_at_unix_ms: ends_at,
        };
        std::fs::write(
            &paths.source_lease_file,
            serde_json::to_vec(&lease).unwrap_or_default(),
        )?;
        Ok(lease)
    }

    /// Active lease if it has not expired.
    #[must_use]
    pub fn active_lease(paths: &MacPaths, now: i64) -> Option<SourceEditLease> {
        let bytes = std::fs::read(&paths.source_lease_file).ok()?;
        let lease: SourceEditLease = serde_json::from_slice(&bytes).ok()?;
        if lease.ends_at_unix_ms > now {
            Some(lease)
        } else {
            None
        }
    }

    /// Drop the lease and re-freeze when protection is on.
    ///
    /// # Errors
    /// IO error removing the lease file.
    pub fn revoke_lease(
        paths: &MacPaths,
        _roots: &[lockin_proto::commitment::v1::SourceRoot],
        locked: bool,
    ) -> std::io::Result<()> {
        let _ = std::fs::remove_file(&paths.source_lease_file);
        if locked {
            super::freeze_policy_files(&paths.state_dir, true);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lockin_launchd_labels_are_protected() {
        assert!(label_is_lockin_job("dev.lockin.lockind"));
        assert!(label_is_lockin_job("dev.lockin.lockind-watchdog"));
        assert!(!label_is_lockin_job("com.apple.Finder"));
        assert!(!label_is_lockin_job("homebrew.mxcl.something"));
        assert!(!label_is_lockin_job("com.apple.Terminal"));
    }

    #[test]
    fn chflags_rejects_parent_dir_and_symlink_paths() {
        assert!(path_has_parent_dir(Path::new("/Library/Lock-In/../etc")));
        assert!(!path_has_parent_dir(Path::new("/Library/Lock-In/state")));
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("real");
        fs::write(&target, b"x").expect("write");
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        let err = safe_chflags(&link, "uchg", &[tmp.path().to_path_buf()]).expect_err("symlink");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }
}
