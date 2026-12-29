//! Atomic file operations with optional root ownership, permissions, and `chattr +i/-i`.

use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

/// `chattr +i` needs `CAP_LINUX_IMMUTABLE`, which this daemon does not have.
/// One refusal is enough: walking `/usr/lib/lockin` again pegs the machine.
static CHATTR_DENIED: AtomicBool = AtomicBool::new(false);

#[must_use]
pub fn chattr_denied() -> bool {
    CHATTR_DENIED.load(Ordering::Relaxed)
}

fn stderr_denies_chattr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("operation not permitted") || lower.contains("permission denied")
}

/// Clears `chattr +i` if present, atomically replaces `path` with `content`, sets `mode`,
/// and applies `chattr +i` when `immutable && production`.
///
/// # Errors
/// Returns an IO error if directory creation, write, chmod, or atomic rename fails.
pub fn write_protected(
    path: &Path,
    content: &[u8],
    mode: u32,
    immutable: bool,
    production: bool,
) -> io::Result<()> {
    if let Ok(existing) = fs::read(path) {
        let mode_ok = fs::metadata(path).is_ok_and(|meta| meta.mode() & 0o777 == mode);
        if existing == content && mode_ok {
            if production && immutable && !chattr_denied() && !is_immutable(path) {
                let _ = set_immutable(path, true);
            }
            return Ok(());
        }
    }
    let parent_was_immutable = if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        if production && is_immutable(parent) {
            let _ = set_immutable(parent, false);
            true
        } else {
            false
        }
    } else {
        false
    };
    if production && path.exists() {
        let _ = set_immutable(path, false);
    }
    let tmp = path.with_extension("lockin.tmp");
    let write_res = (|| -> io::Result<()> {
        fs::write(&tmp, content)?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if write_res.is_ok() && production && immutable {
        let _ = set_immutable(path, true);
    }
    if parent_was_immutable && let Some(parent) = path.parent() {
        let _ = set_immutable(parent, true);
    }
    write_res
}

/// Clears `chattr +i` if in production and deletes `path` if it exists.
///
/// # Errors
/// Returns an IO error if removal fails for reasons other than `NotFound`.
pub fn remove_protected(path: &Path, production: bool) -> io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let parent_was_immutable = if let Some(parent) = path.parent() {
        if production && is_immutable(parent) {
            let _ = set_immutable(parent, false);
            true
        } else {
            false
        }
    } else {
        false
    };
    if production {
        let _ = set_immutable(path, false);
    }
    let res = match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    };
    if parent_was_immutable && let Some(parent) = path.parent() {
        let _ = set_immutable(parent, true);
    }
    res
}

/// Sets or clears the ext4/btrfs immutable attribute (`chattr +i` / `-i`) on `path`.
///
/// # Errors
/// Returns an IO error if `chattr` cannot be spawned or returns non-zero.
pub fn set_immutable(path: &Path, enable: bool) -> io::Result<()> {
    if enable && chattr_denied() {
        return Err(io::Error::other("chattr is not permitted"));
    }
    // Nothing to clear. Skipping avoids a chattr process on every reconcile.
    if !enable && !is_immutable(path) {
        return Ok(());
    }
    let flag = if enable { "+i" } else { "-i" };
    let out = Command::new("chattr").arg(flag).arg(path).output()?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    if stderr_denies_chattr(&err) {
        CHATTR_DENIED.store(true, Ordering::Relaxed);
    }
    Err(io::Error::other(format!(
        "chattr {flag} failed: {}",
        err.trim()
    )))
}

/// One probe. When the kernel refuses the flag, callers skip the tree walk.
#[must_use]
pub fn chattr_tree_permitted(probe: &Path) -> bool {
    if chattr_denied() {
        return false;
    }
    if is_immutable(probe) {
        return true;
    }
    set_immutable(probe, true).is_ok()
}

/// Checks the ext4/btrfs immutable `i` attribute via `ioctl(FS_IOC_GETFLAGS)`,
/// falling back to `lsattr -d <path>` only if the direct ioctl is unsupported.
#[must_use]
pub fn is_immutable(path: &Path) -> bool {
    if let Some(flag) = crate::sys_native::fs_is_immutable(path) {
        return flag;
    }
    let Ok(out) = Command::new("lsattr").arg("-d").arg(path).output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .split_whitespace()
        .next()
        .is_some_and(|attrs| attrs.contains('i'))
}

#[cfg(test)]
mod tests {
    use super::stderr_denies_chattr;

    #[test]
    fn eperm_from_chattr_is_a_hard_refusal() {
        assert!(stderr_denies_chattr(
            "chattr: Operation not permitted while setting flags on /usr/lib/lockin"
        ));
        assert!(stderr_denies_chattr("Permission denied"));
        assert!(!stderr_denies_chattr("No such file or directory"));
    }
}
