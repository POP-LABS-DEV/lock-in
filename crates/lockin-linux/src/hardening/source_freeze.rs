//! Source-tree immutability (`chattr +i`) and timed `SourceEditGrant` leases.
//!
//! Validates production paths (rejecting `/`, `/home/<user>`, `/usr`, `/etc`, `/var`, etc.),
//! runs 2s `lsattr -d` canary checks detecting unauthorized thaws (`TAMPER_KIND_SOURCE_ROOT_CHANGE`),
//! and manages barrier-approved `SourceEditGrant` leases with automatic re-freeze on expiry.

use lockin_proto::commitment::v1::SourceRoot;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::hardening::fs_ops::{
    chattr_denied, chattr_tree_permitted, is_immutable, remove_protected, write_protected,
};
use crate::paths::LinuxPaths;

const FORBIDDEN_PREFIXES: &[&str] = &[
    "/usr", "/etc", "/var", "/boot", "/opt", "/bin", "/sbin", "/lib", "/lib64", "/run", "/proc",
    "/sys", "/dev", "/root", "/tmp",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceEditLease {
    pub paths: Vec<String>,
    pub starts_at_unix_ms: i64,
    pub ends_at_unix_ms: i64,
}

impl SourceEditLease {
    #[must_use]
    pub fn is_active(&self, now_unix_ms: i64) -> bool {
        self.ends_at_unix_ms > now_unix_ms
    }

    #[must_use]
    pub fn covers(&self, root_path: &str) -> bool {
        self.paths.is_empty() || self.paths.iter().any(|p| p == root_path)
    }
}

/// Validates that `root` is safe to freeze with recursive `chattr +i`.
/// Requires an absolute path with >= 3 components (never `/`, `/home`, `/home/<user>`, or OS dirs).
#[must_use]
pub fn validate_source_root(path: &Path, state_dir: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    if path
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return false;
    }
    let canon = if path.exists() {
        match fs::canonicalize(path) {
            Ok(canon) => canon,
            Err(_) => return false,
        }
    } else {
        path.to_path_buf()
    };
    let normal_count = canon
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if normal_count < 3 {
        return false;
    }
    if canon.starts_with(state_dir) || state_dir.starts_with(&canon) {
        return false;
    }
    let s = canon.to_string_lossy();
    !FORBIDDEN_PREFIXES
        .iter()
        .any(|prefix| s == *prefix || s.starts_with(&format!("{prefix}/")))
}

/// Loads the active `SourceEditLease` if present and unexpired.
#[must_use]
pub fn active_lease(paths: &LinuxPaths, now_unix_ms: i64) -> Option<SourceEditLease> {
    let text = fs::read_to_string(&paths.source_lease_file).ok()?;
    let lease: SourceEditLease = serde_json::from_str(&text).ok()?;
    lease.is_active(now_unix_ms).then_some(lease)
}

/// Persists a barrier-verified `SourceEditLease` (root-owned `+i` in prod) and thaws covered roots.
///
/// # Errors
/// Returns an IO error if the lease cannot be written.
pub fn grant_lease(
    paths: &LinuxPaths,
    roots: &[SourceRoot],
    requested_paths: Vec<String>,
    starts_at_unix_ms: i64,
    ends_at_unix_ms: i64,
) -> io::Result<SourceEditLease> {
    let lease = SourceEditLease {
        paths: requested_paths,
        starts_at_unix_ms,
        ends_at_unix_ms,
    };
    let bytes = serde_json::to_vec_pretty(&lease).map_err(io::Error::other)?;
    write_protected(
        &paths.source_lease_file,
        &bytes,
        0o644,
        true,
        paths.is_production(),
    )?;
    if paths.is_production() {
        for root in roots {
            if lease.covers(&root.path) {
                let _ = set_tree_immutable(Path::new(&root.path), root.include_git, false);
            }
        }
    }
    Ok(lease)
}

/// Revokes any active lease and immediately re-freezes all configured `roots`.
///
/// # Errors
/// Returns an IO error if lease removal fails.
pub fn revoke_lease(paths: &LinuxPaths, roots: &[SourceRoot], locked: bool) -> io::Result<()> {
    remove_protected(&paths.source_lease_file, paths.is_production())?;
    if locked && paths.is_production() {
        for root in roots {
            let p = Path::new(&root.path);
            if validate_source_root(p, &paths.state_dir) && p.is_dir() {
                let _ = set_tree_immutable(p, root.include_git, true);
            }
        }
    }
    Ok(())
}

/// Periodic 2s maintenance tick: expires stale leases, verifies `lsattr -d` canaries,
/// re-freezes tampered roots, and returns any tampered root paths for tamper logging.
pub fn tick_canaries(
    paths: &LinuxPaths,
    roots: &[SourceRoot],
    locked: bool,
    now_unix_ms: i64,
) -> Vec<PathBuf> {
    let lease = fs::read_to_string(&paths.source_lease_file)
        .ok()
        .and_then(|t| serde_json::from_str::<SourceEditLease>(&t).ok());
    let active = match lease {
        Some(l) if l.is_active(now_unix_ms) => Some(l),
        Some(_) => {
            let _ = remove_protected(&paths.source_lease_file, paths.is_production());
            None
        }
        None => None,
    };

    if !locked || !paths.is_production() {
        return Vec::new();
    }

    let mut tampered = Vec::new();
    for root in roots {
        if active.as_ref().is_some_and(|l| l.covers(&root.path)) {
            continue;
        }
        let p = Path::new(&root.path);
        if !validate_source_root(p, &paths.state_dir) || !p.is_dir() {
            continue;
        }
        let mut ok = is_immutable(p);
        if ok && root.include_git {
            let git = p.join(".git");
            if git.is_dir() {
                ok = is_immutable(&git);
            }
        }
        if !ok && !chattr_denied() {
            tampered.push(p.to_path_buf());
            let _ = set_tree_immutable(p, root.include_git, true);
        }
    }
    tampered
}

/// Applies recursive `chattr +i` or `-i` on `root` within one filesystem (`-xdev`).
///
/// # Errors
/// Returns an IO error if `find` fails.
pub fn set_tree_immutable(root: &Path, include_git: bool, freeze: bool) -> io::Result<()> {
    if freeze {
        if !chattr_tree_permitted(root) {
            return Err(io::Error::other("chattr is not permitted"));
        }
    }
    let flag = if freeze { "+i" } else { "-i" };
    let mut cmd = Command::new("find");
    cmd.arg("-P").arg(root).arg("-xdev");
    if !include_git {
        cmd.args(["-name", ".git", "-prune", "-o"]);
    }
    cmd.args([
        "(", "-type", "f", "-o", "-type", "d", ")", "-exec", "chattr", flag, "{}", "+",
    ]);
    let status = cmd.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "find/chattr {flag} exited {status}"
        )))
    }
}
