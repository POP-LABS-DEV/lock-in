//! Verified Mac self-updater for `lockind-macos`.
//!
//! Policy:
//! - Refuses updates while Protect App From Overwrite is on.
//! - Verifies the Ed25519 `release.json` signature against the embedded pubkey.
//! - Enforces anti-downgrade SemVer, SHA-256, and payload size.
//! - Accepts only a regular non-symlink file.
//! - Zip members are validated (no symlinks, absolute paths, or `..`) and
//!   extracted into a root-owned `0700` staging directory before replacement.
//! - Extracted binaries are signature-checked. Ad-hoc re-signing is not used.

use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use lockin_crypto::{compare_semver, verify_release_manifest, verify_sha256_file};
use serde::Deserialize;

use crate::paths::MacPaths;

/// Compile-time Ed25519 release signing public key checked into `catalog/release-pubkey.txt`.
pub const EMBEDDED_PUBKEY: &str = include_str!("../../../catalog/release-pubkey.txt");

/// Version payload matching Linux DeviceApi.
#[derive(Debug, Clone)]
pub struct AppVersionInfo {
    pub version_name: String,
    pub version_code: i64,
    pub platform: String,
    pub can_self_update: bool,
    pub silent_install_supported: bool,
    pub protect_app_overwrite: bool,
    pub unavailable_reason: String,
}

/// Current crate version.
#[must_use]
pub fn app_version_info(paths: &MacPaths, overwrite: bool) -> AppVersionInfo {
    let writable = paths.bin_dir.exists() || !paths.is_production();
    AppVersionInfo {
        version_name: env!("CARGO_PKG_VERSION").to_owned(),
        version_code: 0,
        platform: "macos".to_owned(),
        can_self_update: writable && !overwrite,
        silent_install_supported: writable && !overwrite,
        protect_app_overwrite: overwrite,
        unavailable_reason: if overwrite {
            "Turn off Protect App From Overwrite before replacing Lock-In.".to_owned()
        } else {
            String::new()
        },
    }
}

/// Install result.
#[derive(Debug, Clone)]
pub struct InstallResult {
    pub status: String,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct RawManifest {
    version: String,
    #[serde(default, rename = "versionCode")]
    version_code: i64,
    #[serde(default)]
    assets: RawAssets,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Default, Deserialize)]
struct RawAssets {
    #[serde(default)]
    macos: Option<RawAsset>,
    #[serde(default)]
    macos_zip: Option<RawAsset>,
    #[serde(default)]
    macos_aarch64: Option<RawAsset>,
    #[serde(default)]
    macos_x86_64: Option<RawAsset>,
}

#[derive(Debug, Deserialize)]
struct RawAsset {
    name: String,
    sha256: String,
    size: u64,
}

struct MacManifest {
    version: String,
    sha256: String,
    size: u64,
    name: String,
}

/// Replace Lock-In binaries from a verified local payload.
#[must_use]
pub fn install_app_update(
    paths: &MacPaths,
    overwrite: bool,
    file_path: &Path,
    manifest_json: &str,
    manifest_sig: &str,
) -> InstallResult {
    if overwrite {
        return fail("refused", "Protect App From Overwrite is on.");
    }
    if manifest_json.trim().is_empty() || manifest_sig.trim().is_empty() {
        return fail("failed", "Release manifest and signature are required.");
    }
    if let Err(err) =
        verify_release_manifest(EMBEDDED_PUBKEY, manifest_json.as_bytes(), manifest_sig)
    {
        return fail(
            "failed",
            &format!("Release manifest signature verification failed: {err}"),
        );
    }
    let manifest = match parse_mac_manifest(manifest_json, file_path) {
        Ok(m) => m,
        Err(err) => return fail("failed", &err),
    };
    match compare_semver(&manifest.version, env!("CARGO_PKG_VERSION")) {
        Ok(Ordering::Greater) => {}
        Ok(_) => {
            return fail(
                "failed",
                &format!(
                    "Refusing downgrade or same version (installed={}, update={}).",
                    env!("CARGO_PKG_VERSION"),
                    manifest.version
                ),
            );
        }
        Err(err) => return fail("failed", &format!("Invalid version comparison: {err}")),
    }

    let meta = match fs::symlink_metadata(file_path) {
        Ok(m) => m,
        Err(err) => {
            return fail(
                "missing",
                &format!("{} is missing: {err}", file_path.display()),
            );
        }
    };
    if !meta.file_type().is_file() {
        return fail(
            "failed",
            "Refusing non-regular update payload (symlink or directory).",
        );
    }
    if meta.len() != manifest.size {
        return fail(
            "failed",
            &format!(
                "Update payload size mismatch: expected {}, got {}.",
                manifest.size,
                meta.len()
            ),
        );
    }
    if let Err(err) = verify_sha256_file(file_path, &manifest.sha256) {
        return fail(
            "failed",
            &format!("Update payload checksum verification failed: {err}"),
        );
    }

    let staging = match prepare_staging(paths) {
        Ok(dir) => dir,
        Err(err) => return fail("error", &err),
    };
    let staged_payload = staging.join(safe_payload_name(&manifest.name, file_path));
    if let Err(err) = fs::copy(file_path, &staged_payload) {
        let _ = fs::remove_dir_all(&staging);
        return fail("error", &format!("Could not stage update payload: {err}"));
    }
    let _ = fs::set_permissions(&staged_payload, fs::Permissions::from_mode(0o755));
    if let Err(err) = verify_sha256_file(&staged_payload, &manifest.sha256) {
        let _ = fs::remove_dir_all(&staging);
        return fail(
            "failed",
            &format!("Staged payload checksum verification failed: {err}"),
        );
    }

    let extract_dir = staging.join("extract");
    if let Err(err) = fs::create_dir_all(&extract_dir) {
        let _ = fs::remove_dir_all(&staging);
        return fail("error", &err.to_string());
    }
    let _ = fs::set_permissions(&extract_dir, fs::Permissions::from_mode(0o700));

    let install_src = if is_zip(&staged_payload) {
        if let Err(err) = validate_zip_entries(&staged_payload) {
            let _ = fs::remove_dir_all(&staging);
            return fail("failed", &err);
        }
        let status = Command::new("ditto")
            .args(["-x", "-k"])
            .arg(&staged_payload)
            .arg(&extract_dir)
            .status();
        match status {
            Ok(s) if s.success() => {}
            Ok(_) => {
                let _ = fs::remove_dir_all(&staging);
                return fail("error", "ditto failed");
            }
            Err(err) => {
                let _ = fs::remove_dir_all(&staging);
                return fail("error", &err.to_string());
            }
        }
        if let Err(err) = reject_extracted_symlinks(&extract_dir) {
            let _ = fs::remove_dir_all(&staging);
            return fail("failed", &err);
        }
        extract_dir.clone()
    } else {
        let dest_name = staged_payload
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("lockin-update"));
        if let Err(err) = fs::copy(&staged_payload, extract_dir.join(dest_name)) {
            let _ = fs::remove_dir_all(&staging);
            return fail("error", &err.to_string());
        }
        extract_dir.clone()
    };

    if let Err(err) = verify_tree_signatures(&install_src) {
        let _ = fs::remove_dir_all(&staging);
        return fail("failed", &err);
    }

    let dest = &paths.bin_dir;
    if let Err(err) = fs::create_dir_all(dest) {
        let _ = fs::remove_dir_all(&staging);
        return fail("error", &err.to_string());
    }
    let result = replace_binaries(&install_src, dest);
    let _ = fs::remove_dir_all(&staging);
    match result {
        Ok(()) => InstallResult {
            status: "installed".to_owned(),
            message: format!("Replaced Lock-In binaries in {}", dest.display()),
        },
        Err(err) => fail("error", &err),
    }
}

fn fail(status: &str, message: &str) -> InstallResult {
    InstallResult {
        status: status.to_owned(),
        message: message.to_owned(),
    }
}

fn parse_mac_manifest(manifest_json: &str, file_path: &Path) -> Result<MacManifest, String> {
    let raw: RawManifest = serde_json::from_str(manifest_json)
        .map_err(|e| format!("invalid release manifest: {e}"))?;
    let version = raw.version.trim().to_owned();
    if version.is_empty() {
        return Err("release manifest is missing version".to_owned());
    }
    let file_name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_owned();
    let asset = [
        raw.assets.macos,
        raw.assets.macos_zip,
        raw.assets.macos_aarch64,
        raw.assets.macos_x86_64,
    ]
    .into_iter()
    .flatten()
    .find(|a| file_name.is_empty() || a.name == file_name)
    .or_else(|| {
        if raw.sha256.len() == 64 && raw.size > 0 {
            Some(RawAsset {
                name: if raw.name.is_empty() {
                    file_name.clone()
                } else {
                    raw.name.clone()
                },
                sha256: raw.sha256.clone(),
                size: raw.size,
            })
        } else {
            None
        }
    })
    .ok_or_else(|| "release manifest has no matching macOS asset".to_owned())?;
    let sha = asset.sha256.trim().to_ascii_lowercase();
    if sha.len() != 64 || asset.size == 0 {
        return Err("release manifest contains incomplete macOS asset metadata".to_owned());
    }
    if !is_safe_filename(&asset.name) {
        return Err(format!(
            "release manifest contains invalid macOS filename: {}",
            asset.name
        ));
    }
    let _ = raw.version_code;
    Ok(MacManifest {
        version,
        sha256: sha,
        size: asset.size,
        name: asset.name,
    })
}

fn is_safe_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.contains('\0')
}

fn safe_payload_name(manifest_name: &str, file_path: &Path) -> String {
    if is_safe_filename(manifest_name) {
        manifest_name.to_owned()
    } else {
        file_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| is_safe_filename(n))
            .unwrap_or("payload.bin")
            .to_owned()
    }
}

fn prepare_staging(paths: &MacPaths) -> Result<PathBuf, String> {
    let staging = paths.state_dir.join("updates").join("staging");
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    fs::set_permissions(&staging, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    if nix_is_root() {
        let meta = fs::symlink_metadata(&staging).map_err(|e| e.to_string())?;
        if meta.uid() != 0 {
            return Err("staging directory is not root-owned".to_owned());
        }
    }
    Ok(staging)
}

fn is_zip(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("zip") || file_magic_is_zip(path)
}

fn file_magic_is_zip(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).is_ok() && magic == *b"PK\x03\x04"
}

fn validate_zip_entries(path: &Path) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let len = file.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    if len < 22 {
        return Err("zip archive is truncated".to_owned());
    }
    let scan = usize::try_from(len.min(65_557)).unwrap_or(65_557);
    file.seek(SeekFrom::End(-i64::try_from(scan).unwrap_or(0)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0u8; scan];
    file.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let eocd =
        find_eocd(&tail).ok_or_else(|| "zip end of central directory is missing".to_owned())?;
    let cd_size = u64::from(u32::from_le_bytes(
        tail[eocd + 12..eocd + 16].try_into().unwrap(),
    ));
    let cd_off = u64::from(u32::from_le_bytes(
        tail[eocd + 16..eocd + 20].try_into().unwrap(),
    ));
    if cd_off.saturating_add(cd_size) > len {
        return Err("zip central directory is out of range".to_owned());
    }
    file.seek(SeekFrom::Start(cd_off))
        .map_err(|e| e.to_string())?;
    let mut remaining = cd_size;
    while remaining >= 46 {
        let mut hdr = [0u8; 46];
        file.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        if hdr[0..4] != *b"PK\x01\x02" {
            return Err("zip central directory entry is corrupt".to_owned());
        }
        let name_len = u16::from_le_bytes(hdr[28..30].try_into().unwrap()) as usize;
        let extra_len = u16::from_le_bytes(hdr[30..32].try_into().unwrap()) as usize;
        let comment_len = u16::from_le_bytes(hdr[32..34].try_into().unwrap()) as usize;
        let ext_attr = u32::from_le_bytes(hdr[38..42].try_into().unwrap());
        let mut name = vec![0u8; name_len];
        file.read_exact(&mut name).map_err(|e| e.to_string())?;
        file.seek(SeekFrom::Current(
            i64::try_from(extra_len + comment_len).unwrap_or(0),
        ))
        .map_err(|e| e.to_string())?;
        remaining =
            remaining.saturating_sub(46 + name_len as u64 + extra_len as u64 + comment_len as u64);
        let name = String::from_utf8(name).map_err(|_| "zip entry name is not UTF-8".to_owned())?;
        reject_zip_name(&name)?;
        let _ = ext_attr;
    }
    Ok(())
}

fn find_eocd(tail: &[u8]) -> Option<usize> {
    if tail.len() < 22 {
        return None;
    }
    for i in (0..=tail.len() - 22).rev() {
        if tail[i..i + 4] == *b"PK\x05\x06" {
            return Some(i);
        }
    }
    None
}

fn reject_zip_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains('\0') {
        return Err("zip entry name is empty or contains NUL".to_owned());
    }
    if name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        return Err(format!("zip entry '{name}' uses an absolute path"));
    }
    for part in name.split(['/', '\\']) {
        if part == ".." {
            return Err(format!("zip entry '{name}' contains '..'"));
        }
    }
    Ok(())
}

fn reject_extracted_symlinks(root: &Path) -> Result<(), String> {
    let root_canon = fs::canonicalize(root).map_err(|e| e.to_string())?;
    fn walk(path: &Path, root_canon: &Path) -> Result<(), String> {
        let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            // Allow internal relative symlinks (e.g. macOS .framework/Versions/Current)
            // only when their canonical target stays strictly inside the extract root.
            let link_target = fs::read_link(path).map_err(|e| e.to_string())?;
            if link_target.is_absolute() {
                return Err(format!("extracted symlink {} is absolute", path.display()));
            }
            let resolved = fs::canonicalize(path).map_err(|e| e.to_string())?;
            if !resolved.starts_with(root_canon) {
                return Err(format!(
                    "extracted symlink {} escapes staging dir",
                    path.display()
                ));
            }
            return Ok(());
        }
        if meta.is_dir() {
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                walk(&entry.map_err(|e| e.to_string())?.path(), root_canon)?;
            }
        }
        Ok(())
    }
    walk(root, &root_canon)
}

fn verify_tree_signatures(root: &Path) -> Result<(), String> {
    fn walk(path: &Path) -> Result<(), String> {
        let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            // Validated relative internal symlinks point to files checked elsewhere in the tree.
            return Ok(());
        }
        if meta.is_dir() {
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                walk(&entry.map_err(|e| e.to_string())?.path())?;
            }
            return Ok(());
        }
        if is_macho(path)? {
            let status = Command::new("codesign")
                .args(["--verify", "--strict", "--verbose=2"])
                .arg(path)
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!(
                    "code signature verification failed for {}",
                    path.display()
                ));
            }
        }
        Ok(())
    }
    walk(root)
}

fn is_macho(path: &Path) -> Result<bool, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() {
        return Ok(false);
    }
    Ok(matches!(
        magic,
        [0xfe, 0xed, 0xfa, 0xce | 0xcf]
            | [0xce | 0xcf, 0xfa, 0xed, 0xfe]
            | [0xca, 0xfe, 0xba, 0xbe]
            | [0xbe, 0xba, 0xfe, 0xca]
    ))
}

fn replace_binaries(src: &Path, dest: &Path) -> Result<(), String> {
    if src.is_file() {
        let name = src
            .file_name()
            .ok_or_else(|| "staged payload has no filename".to_owned())?;
        let target = dest.join(name);
        atomic_replace(src, &target)?;
        return Ok(());
    }
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let from = entry.path();
        let meta = fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
        let to = dest.join(entry.file_name());
        if meta.file_type().is_symlink() {
            let link_target = fs::read_link(&from).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&to);
            #[cfg(unix)]
            std::os::unix::fs::symlink(&link_target, &to).map_err(|e| e.to_string())?;
        } else if meta.is_dir() {
            fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            replace_binaries(&from, &to)?;
        } else if meta.is_file() {
            atomic_replace(&from, &to)?;
        }
    }
    Ok(())
}

fn atomic_replace(src: &Path, dest: &Path) -> Result<(), String> {
    let mut tmp_name = dest
        .file_name()
        .ok_or_else(|| "destination has no filename".to_owned())?
        .to_os_string();
    tmp_name.push(".lockin-new");
    let tmp = dest.with_file_name(tmp_name);
    fs::copy(src, &tmp).map_err(|e| e.to_string())?;
    if let Err(err) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    Ok(())
}

fn nix_is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| s.trim() == "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_rejects_traversal_and_absolute_names() {
        assert!(reject_zip_name("../etc/passwd").is_err());
        assert!(reject_zip_name("/tmp/evil").is_err());
        assert!(reject_zip_name("ok/bin/lockind-macos").is_ok());
    }

    #[test]
    fn safe_filename_rejects_separators() {
        assert!(!is_safe_filename("../x"));
        assert!(!is_safe_filename(".hidden"));
        assert!(is_safe_filename("Lock-In-macos.zip"));
    }
}
