//! Root-safe filesystem helpers: no-follow opens, confined writes, and FD copies.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

/// Linux `O_NOFOLLOW`.
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
pub const O_NOFOLLOW: i32 = 0o100_000;
/// Linux `O_NOFOLLOW`.
#[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
pub const O_NOFOLLOW: i32 = 0o400_000;
/// Linux `O_NONBLOCK`.
pub const O_NONBLOCK: i32 = 0o4_000;

/// Opens `path` without following a final symlink.
///
/// # Errors
/// Returns an IO error if the path is a symlink or cannot be opened.
pub fn open_nofollow(path: &Path, read: bool, write: bool) -> io::Result<File> {
    OpenOptions::new()
        .read(read)
        .write(write)
        .custom_flags(O_NOFOLLOW)
        .open(path)
}

/// True when every component from `root` to `path` is a real directory or file, not a symlink.
#[must_use]
pub fn no_symlink_components(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let mut cursor = root.to_path_buf();
    for component in rel.components() {
        match component {
            Component::Normal(name) => cursor.push(name),
            Component::CurDir => continue,
            _ => return false,
        }
        if let Ok(meta) = fs::symlink_metadata(&cursor)
            && meta.file_type().is_symlink()
        {
            return false;
        }
    }
    true
}

/// Canonicalize `path` when it exists; otherwise return the cleaned absolute path.
#[must_use]
pub fn canonicalize_if_exists(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// True when `path` is strictly inside `home` after canonicalization, and neither
/// `home` itself nor a sensitive dot-directory.
#[must_use]
pub fn confined_under_home(path: &Path, home: &Path) -> bool {
    let home_canon = canonicalize_if_exists(home);
    let path_canon = if path.exists() {
        match fs::canonicalize(path) {
            Ok(canon) => canon,
            Err(_) => return false,
        }
    } else {
        path.to_path_buf()
    };
    if path_canon == home_canon || !path_canon.starts_with(&home_canon) {
        return false;
    }
    if path.exists()
        && !no_symlink_components(home, path)
        && !no_symlink_components(&home_canon, path)
    {
        return false;
    }
    let Ok(rel) = path_canon.strip_prefix(&home_canon) else {
        return false;
    };
    let Some(first) = rel.components().next() else {
        return false;
    };
    let Component::Normal(name) = first else {
        return false;
    };
    let name = name.to_string_lossy();
    if name.starts_with('.') {
        if name == ".local" || name == ".namida" || name == ".android" {
            return true;
        }
        if name == ".config" {
            return rel
                .components()
                .nth(1)
                .is_some_and(|c| matches!(c, Component::Normal(sub) if sub == "lockin"));
        }
        return false;
    }
    true
}

/// Reads a regular file without following a symlink, capped at `max` bytes.
///
/// # Errors
/// Returns an IO error if the file is missing, a symlink, not regular, or too large.
pub fn read_nofollow(path: &Path, max: u64) -> io::Result<Vec<u8>> {
    let file = open_nofollow(path, true, false)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() || meta.len() > max {
        return Err(io::Error::other("refusing non-regular or oversized file"));
    }
    let mut buf = Vec::new();
    file.take(max.saturating_add(1)).read_to_end(&mut buf)?;
    if u64::try_from(buf.len()).unwrap_or(u64::MAX) > max {
        return Err(io::Error::other("file grew past cap"));
    }
    Ok(buf)
}

/// Atomically replaces `path` with `bytes` using `O_NOFOLLOW` and a `0600` temp file.
///
/// # Errors
/// Returns an IO error if the parent is untrusted or the write fails.
pub fn atomic_write_user(path: &Path, home: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent"))?;
    let home_meta = fs::symlink_metadata(home)?;
    let parent_meta = fs::symlink_metadata(parent)?;
    if parent_meta.file_type().is_symlink() || !parent_meta.is_dir() {
        return Err(io::Error::other("parent is not a real directory"));
    }
    if parent_meta.uid() != home_meta.uid() {
        return Err(io::Error::other("parent owner mismatch"));
    }
    if !confined_under_home(parent, home) && parent != home {
        // Settings live in ~/.namida and ~/.local/share/namida, both under home.
        if !parent.starts_with(home) {
            return Err(io::Error::other("parent escapes home"));
        }
    }
    if !no_symlink_components(home, parent) {
        return Err(io::Error::other("symlink in parent path"));
    }
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(io::Error::other("refusing to replace a symlink"));
        }
        // Preserve existing user ownership when lockind runs without CAP_CHOWN
        // by updating the verified regular file in place via O_NOFOLLOW.
        if meta.file_type().is_file() && meta.uid() == home_meta.uid() {
            let mut file = OpenOptions::new()
                .write(true)
                .truncate(true)
                .custom_flags(O_NOFOLLOW)
                .open(path)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            return Ok(());
        }
    }
    let tmp = parent.join(format!(
        ".lockin-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .custom_flags(O_NOFOLLOW)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o644));
    Ok(())
}

/// Copies from an already-opened regular file into `dst`, then unlinks `src_path` if the
/// opened inode still matches.
///
/// # Errors
/// Returns an IO error if the source is not a regular file, exceeds `max`, or the copy fails.
pub fn copy_opened_and_unlink(src: File, src_path: &Path, dst: &Path, max: u64) -> io::Result<u64> {
    let meta = src.metadata()?;
    if !meta.file_type().is_file() {
        return Err(io::Error::other("source is not a regular file"));
    }
    if meta.len() > max {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "source exceeds size cap",
        ));
    }
    let ino = meta.ino();
    let dev = meta.dev();
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(dst)?;
    let copied = io::copy(&mut src.take(max.saturating_add(1)), &mut out)?;
    if copied > max {
        let _ = fs::remove_file(dst);
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "source exceeds size cap",
        ));
    }
    out.sync_all()?;
    let now = fs::symlink_metadata(src_path)?;
    if now.file_type().is_symlink() || now.ino() != ino || now.dev() != dev {
        let _ = fs::remove_file(dst);
        return Err(io::Error::other("source changed during copy"));
    }
    fs::remove_file(src_path)?;
    Ok(copied)
}

/// `chmod` through an opened file descriptor so a swapped symlink is not followed.
///
/// # Errors
/// Returns an IO error if the path cannot be opened or permissions cannot be set.
pub fn fchmod_nofollow(path: &Path, mode: u32) -> io::Result<()> {
    let file = open_nofollow(path, true, false)?;
    file.set_permissions(fs::Permissions::from_mode(mode))
}
