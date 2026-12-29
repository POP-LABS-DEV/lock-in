//! Verified distro-neutral Linux self-updater for `lockind`.
//!
//! Supported backends:
//! - **Arch / CachyOS** (`pacman -U --noconfirm`, `.pkg.tar.zst`, `linux_arch_x86_64`)
//! - **Debian / Ubuntu** (`apt-get install -y`, `.deb`, `linux_deb_x86_64`)
//! - **Fedora** (`dnf install -y`, `.rpm`, `linux_rpm_x86_64`)
//!
//! Policy:
//! - Refuses all self-updates while `Protections.protect_app_overwrite` is ON.
//! - Copies the downloaded package into root-owned `state_dir/updates/` (`0600`)
//!   before verifying its Ed25519-signed `release.json`, SHA-256 digest, strict SemVer
//!   upgrade ordering, and package identity (`lockin`).
//! - Executes the backend installer inside a detached transient systemd unit via
//!   `systemd-run` so post-upgrade's `systemctl restart lockind.service` does not
//!   terminate the package manager mid-transaction.

use std::cmp::Ordering;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use lockin_crypto::{compare_semver, hex_encode, verify_release_manifest};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::paths::LinuxPaths;

/// Compile-time Ed25519 release signing public key checked into `catalog/release-pubkey.txt`.
pub const EMBEDDED_PUBKEY: &str = include_str!("../../../catalog/release-pubkey.txt");

const APPLY_SCRIPT: &str = "/usr/lib/lockin/lockin-apply-update.sh";
const PACKAGE_NAME: &str = "lockin";
const LEGACY_PACKAGE_NAME: &str = "lockin-v2";

/// Supported Linux package/distro families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxDistro {
    Arch,
    Debian,
    Fedora,
    Unknown,
}

impl LinuxDistro {
    /// Parses `/etc/os-release` content (`ID` and `ID_LIKE`) into a [`LinuxDistro`].
    #[must_use]
    pub fn parse_os_release(contents: &str) -> Self {
        let mut id = String::new();
        let mut id_like = String::new();
        for line in contents.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("ID=") {
                id = unquote_os_release(rest).to_ascii_lowercase();
            } else if let Some(rest) = trimmed.strip_prefix("ID_LIKE=") {
                id_like = unquote_os_release(rest).to_ascii_lowercase();
            }
        }
        match id.as_str() {
            "arch" | "cachyos" | "endeavouros" | "manjaro" | "garuda" | "artix" => {
                return Self::Arch;
            }
            "ubuntu" | "debian" | "linuxmint" | "pop" | "elementary" | "kali" | "zorin"
            | "raspbian" => {
                return Self::Debian;
            }
            "fedora" | "nobara" | "bazzite" | "rhel" | "centos" | "rocky" | "almalinux" => {
                return Self::Fedora;
            }
            _ => {}
        }
        for token in id_like.split_whitespace() {
            match token {
                "arch" => return Self::Arch,
                "debian" | "ubuntu" => return Self::Debian,
                "fedora" | "rhel" => return Self::Fedora,
                _ => {}
            }
        }
        Self::Unknown
    }

    #[must_use]
    pub fn platform_id(self) -> &'static str {
        match self {
            Self::Arch => "linux_arch",
            Self::Debian => "linux_deb",
            Self::Fedora => "linux_rpm",
            Self::Unknown => "linux_unknown",
        }
    }

    #[must_use]
    pub fn asset_key(self) -> Option<&'static str> {
        match self {
            Self::Arch => Some("linux_arch_x86_64"),
            Self::Debian => Some("linux_deb_x86_64"),
            Self::Fedora => Some("linux_rpm_x86_64"),
            Self::Unknown => None,
        }
    }

    #[must_use]
    pub fn package_extension(self) -> Option<&'static str> {
        match self {
            Self::Arch => Some(".pkg.tar.zst"),
            Self::Debian => Some(".deb"),
            Self::Fedora => Some(".rpm"),
            Self::Unknown => None,
        }
    }

    #[must_use]
    pub fn package_manager_path(self) -> Option<&'static Path> {
        match self {
            Self::Arch => Some(Path::new("/usr/bin/pacman")),
            Self::Debian => Some(Path::new("/usr/bin/apt-get")),
            Self::Fedora => Some(Path::new("/usr/bin/dnf")),
            Self::Unknown => None,
        }
    }

    #[must_use]
    pub fn inspect_tool_path(self) -> Option<&'static Path> {
        match self {
            Self::Arch => Some(Path::new("/usr/bin/pacman")),
            Self::Debian => Some(Path::new("/usr/bin/dpkg-deb")),
            Self::Fedora => Some(Path::new("/usr/bin/rpm")),
            Self::Unknown => None,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Arch => "Arch Linux",
            Self::Debian => "Debian/Ubuntu",
            Self::Fedora => "Fedora",
            Self::Unknown => "Linux",
        }
    }

    #[must_use]
    pub fn manual_update_hint(self) -> &'static str {
        match self {
            Self::Arch => "pacman -U <package>.pkg.tar.zst",
            Self::Debian => "sudo apt-get install -y ./<package>.deb",
            Self::Fedora => "sudo dnf install -y ./<package>.rpm",
            Self::Unknown => "your distro's package manager",
        }
    }

    /// Constructs the package-manager install command for a staged package artifact.
    #[must_use]
    pub fn install_package_command(self, pkg_path: &Path) -> Option<(&'static str, Vec<String>)> {
        let pkg = pkg_path.to_string_lossy().into_owned();
        match self {
            Self::Arch => Some((
                "/usr/bin/pacman",
                vec!["-U".to_owned(), "--noconfirm".to_owned(), pkg],
            )),
            Self::Debian => Some((
                "/usr/bin/apt-get",
                vec!["install".to_owned(), "-y".to_owned(), pkg],
            )),
            Self::Fedora => Some((
                "/usr/bin/dnf",
                vec!["install".to_owned(), "-y".to_owned(), pkg],
            )),
            Self::Unknown => None,
        }
    }

    /// Formats a package installation command hint for the given packages.
    #[must_use]
    pub fn package_setup_cmd(self, packages: &[&str]) -> String {
        let joined = packages.join(" ");
        match self {
            Self::Arch => format!("sudo pacman -S {joined}"),
            Self::Debian => format!("sudo apt-get install -y {joined}"),
            Self::Fedora => format!("sudo dnf install -y {joined}"),
            Self::Unknown => format!("Install using your package manager: {joined}"),
        }
    }

    #[must_use]
    pub fn supports_pacman(self) -> bool {
        self == Self::Arch
    }
}

fn unquote_os_release(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return inner;
    }
    if let Some(inner) = trimmed
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
    {
        return inner;
    }
    trimmed
}

/// Detects the running Linux distro from `/etc/os-release` (falling back to `/usr/lib/os-release`
/// and finally package manager binary probes).
#[must_use]
pub fn detect_distro() -> LinuxDistro {
    for path in ["/etc/os-release", "/usr/lib/os-release"] {
        if let Ok(contents) = fs::read_to_string(path) {
            let parsed = LinuxDistro::parse_os_release(&contents);
            if parsed != LinuxDistro::Unknown {
                return parsed;
            }
        }
    }
    if Path::new("/usr/bin/pacman").is_file() {
        LinuxDistro::Arch
    } else if Path::new("/usr/bin/apt-get").is_file() || Path::new("/usr/bin/dpkg").is_file() {
        LinuxDistro::Debian
    } else if Path::new("/usr/bin/dnf").is_file() || Path::new("/usr/bin/rpm").is_file() {
        LinuxDistro::Fedora
    } else {
        LinuxDistro::Unknown
    }
}

/// True when `pacman` is installed on the host filesystem (Arch / CachyOS / derivatives).
#[must_use]
pub fn supports_pacman() -> bool {
    Path::new("/usr/bin/pacman").is_file()
}

/// Distro-appropriate GeoClue2 installation and enablement command.
#[must_use]
pub fn geoclue_setup_command(distro: LinuxDistro) -> String {
    match distro {
        LinuxDistro::Arch => {
            "sudo pacman -S geoclue && sudo systemctl enable --now geoclue.service".to_owned()
        }
        LinuxDistro::Debian => {
            "sudo apt-get install -y geoclue-2.0 && sudo systemctl enable --now geoclue.service"
                .to_owned()
        }
        LinuxDistro::Fedora => {
            "sudo dnf install -y geoclue2 && sudo systemctl enable --now geoclue.service".to_owned()
        }
        LinuxDistro::Unknown => {
            "Install GeoClue2 with your package manager, then run: sudo systemctl enable --now geoclue.service"
                .to_owned()
        }
    }
}

/// Distro-appropriate `nftables` installation command.
#[must_use]
pub fn nftables_setup_command(distro: LinuxDistro) -> String {
    distro.package_setup_cmd(&["nftables"])
}

/// Distro-appropriate GTK4 layer-shell overlay runtime installation command.
#[must_use]
pub fn overlay_setup_command(distro: LinuxDistro) -> String {
    match distro {
        LinuxDistro::Arch => distro.package_setup_cmd(&["gtk4", "gtk4-layer-shell"]),
        LinuxDistro::Debian => distro.package_setup_cmd(&["libgtk-4-1", "libgtk4-layer-shell0"]),
        LinuxDistro::Fedora => distro.package_setup_cmd(&["gtk4", "gtk4-layer-shell"]),
        LinuxDistro::Unknown => {
            "Install gtk4 and gtk4-layer-shell with your package manager".to_owned()
        }
    }
}

#[derive(Debug, Clone)]
pub struct LinuxVersionInfo {
    pub version_name: String,
    pub version_code: i64,
    pub platform: String,
    pub can_self_update: bool,
    pub silent_install_supported: bool,
    pub protect_app_overwrite: bool,
    pub unavailable_reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxUpdateInstallResult {
    pub status: String,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct RawManifest {
    version: String,
    #[serde(rename = "versionCode")]
    version_code: i64,
    assets: RawAssets,
}

#[derive(Debug, Deserialize)]
struct RawAssets {
    #[serde(rename = "linux_arch_x86_64")]
    arch: Option<RawAsset>,
    #[serde(rename = "linux_deb_x86_64")]
    deb: Option<RawAsset>,
    #[serde(rename = "linux_rpm_x86_64")]
    rpm: Option<RawAsset>,
}

#[derive(Debug, Deserialize)]
struct RawAsset {
    name: String,
    sha256: String,
    size: u64,
}

/// Distro-neutral parsed manifest asset metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageManifest {
    pub distro: LinuxDistro,
    pub version: String,
    pub version_code: i64,
    pub pkg_name: String,
    pub pkg_sha256: String,
    pub pkg_size: u64,
}

/// Backward-compatible Arch Linux manifest alias struct.
#[derive(Debug, Clone)]
pub struct ArchManifest {
    pub version: String,
    pub version_code: i64,
    pub pkg_name: String,
    pub pkg_sha256: String,
    pub pkg_size: u64,
}

fn is_safe_pkg_filename(name: &str, ext: &str) -> bool {
    !name.is_empty()
        && name.starts_with(PACKAGE_NAME)
        && name.ends_with(ext)
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'))
}

/// Parses `release.json` and extracts the Linux package asset for `distro`.
///
/// # Errors
/// Returns an error string if the JSON is malformed, the distro is unsupported,
/// or the matching asset metadata is missing/invalid.
pub fn parse_manifest_for_distro(
    manifest_json: &str,
    distro: LinuxDistro,
) -> Result<PackageManifest, String> {
    let raw: RawManifest = serde_json::from_str(manifest_json)
        .map_err(|e| format!("invalid release manifest: {e}"))?;
    let key = distro
        .asset_key()
        .ok_or_else(|| "unsupported Linux distribution for self-update".to_owned())?;
    let ext = distro
        .package_extension()
        .ok_or_else(|| "unsupported Linux distribution for self-update".to_owned())?;
    let asset = match distro {
        LinuxDistro::Arch => raw.assets.arch,
        LinuxDistro::Debian => raw.assets.deb,
        LinuxDistro::Fedora => raw.assets.rpm,
        LinuxDistro::Unknown => None,
    }
    .ok_or_else(|| format!("release manifest has no {key} asset"))?;
    let version = raw.version.trim().to_owned();
    let sha = asset.sha256.trim().to_ascii_lowercase();
    if version.is_empty() || raw.version_code <= 0 || sha.len() != 64 || asset.size == 0 {
        return Err("release manifest contains incomplete Linux package metadata".to_owned());
    }
    if !is_safe_pkg_filename(&asset.name, ext) {
        return Err(format!(
            "release manifest contains invalid {key} package filename: {}",
            asset.name
        ));
    }
    Ok(PackageManifest {
        distro,
        version,
        version_code: raw.version_code,
        pkg_name: asset.name,
        pkg_sha256: sha,
        pkg_size: asset.size,
    })
}

/// Parses `release.json` and extracts the Arch Linux x86_64 asset entry.
///
/// # Errors
/// Returns an error string if the JSON is malformed or missing Linux package metadata.
pub fn parse_arch_manifest(manifest_json: &str) -> Result<ArchManifest, String> {
    let parsed = parse_manifest_for_distro(manifest_json, LinuxDistro::Arch)?;
    Ok(ArchManifest {
        version: parsed.version,
        version_code: parsed.version_code,
        pkg_name: parsed.pkg_name,
        pkg_sha256: parsed.pkg_sha256,
        pkg_size: parsed.pkg_size,
    })
}

/// Strips optional epoch (`1:`) and package revision (`-1`, `-1.fc41`) from a package version.
#[must_use]
pub fn strip_pkg_revision(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_epoch = trimmed.split_once(':').map_or(trimmed, |(_, rest)| rest);
    without_epoch
        .split('-')
        .next()
        .unwrap_or(without_epoch)
        .trim()
        .to_owned()
}

fn parse_pacman_installed(stdout: &str) -> Option<String> {
    let pkgver = stdout.split_whitespace().nth(1)?;
    let core = strip_pkg_revision(pkgver);
    (!core.is_empty()).then_some(core)
}

fn parse_dpkg_installed(stdout: &str) -> Option<String> {
    let (status, ver) = stdout.trim().split_once('\t')?;
    if status.trim() != "install ok installed" {
        return None;
    }
    let core = strip_pkg_revision(ver);
    (!core.is_empty()).then_some(core)
}

fn parse_rpm_installed(stdout: &str) -> Option<String> {
    let core = strip_pkg_revision(stdout);
    (!core.is_empty()).then_some(core)
}

/// Resolves the installed `lockin` (or legacy `lockin-v2`) package version for
/// `distro`, falling back to the daemon's compiled `CARGO_PKG_VERSION`.
#[must_use]
pub fn installed_version_for_distro(distro: LinuxDistro) -> String {
    let query = |pkg: &str| match distro {
        LinuxDistro::Arch => Command::new("pacman")
            .args(["-Q", pkg])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| parse_pacman_installed(&String::from_utf8_lossy(&o.stdout))),
        LinuxDistro::Debian => Command::new("dpkg-query")
            .args(["-W", "-f=${Status}\t${Version}\n", pkg])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| parse_dpkg_installed(&String::from_utf8_lossy(&o.stdout))),
        LinuxDistro::Fedora => Command::new("rpm")
            .args(["-q", "--qf", "%{VERSION}", pkg])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| parse_rpm_installed(&String::from_utf8_lossy(&o.stdout))),
        LinuxDistro::Unknown => None,
    };
    query(PACKAGE_NAME)
        .or_else(|| query(LEGACY_PACKAGE_NAME))
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// Resolves the installed `lockin` package version for the running distro.
#[must_use]
pub fn installed_version() -> String {
    installed_version_for_distro(detect_distro())
}

/// Returns current Linux version, self-update capability, and overwrite-protection state
/// for an explicit distro backend.
#[must_use]
pub fn app_version_info_for_distro(
    paths: &LinuxPaths,
    protect_app_overwrite: bool,
    distro: LinuxDistro,
) -> LinuxVersionInfo {
    let prod = paths.is_production();
    let has_pm = distro.package_manager_path().is_some_and(Path::is_file);
    let has_inspector = distro.inspect_tool_path().is_some_and(Path::is_file);
    let has_systemd_run = Path::new("/usr/bin/systemd-run").is_file();
    let has_apply = Path::new(APPLY_SCRIPT).is_file();
    let can_self_update = prod
        && distro != LinuxDistro::Unknown
        && has_pm
        && has_inspector
        && has_systemd_run
        && has_apply;
    let unavailable_reason = if !prod {
        format!(
            "Self-update requires the system lockind service ({} package install).",
            distro.label()
        )
    } else if distro == LinuxDistro::Unknown {
        "Self-update is only supported on Arch Linux, Debian/Ubuntu, and Fedora.".to_owned()
    } else if !has_pm || !has_inspector || !has_systemd_run {
        format!(
            "Self-update requires {} package tools and systemd-run.",
            distro.label()
        )
    } else if !has_apply {
        format!(
            "Installed package is missing {APPLY_SCRIPT}; update once manually with {}.",
            distro.manual_update_hint()
        )
    } else {
        String::new()
    };

    LinuxVersionInfo {
        version_name: installed_version_for_distro(distro),
        version_code: 0,
        platform: distro.platform_id().to_owned(),
        can_self_update,
        silent_install_supported: can_self_update,
        protect_app_overwrite,
        unavailable_reason,
    }
}

/// Returns current Linux version, self-update capability, and overwrite-protection state.
#[must_use]
pub fn app_version_info(paths: &LinuxPaths, protect_app_overwrite: bool) -> LinuxVersionInfo {
    app_version_info_for_distro(paths, protect_app_overwrite, detect_distro())
}

/// Verifies signature, version ordering, SHA-256, and package identity on a root-owned
/// staged copy of `pkg_path`, then launches `systemd-run` to execute the distro's backend.
pub fn install_app_update(
    paths: &LinuxPaths,
    protect_app_overwrite: bool,
    pkg_path: &Path,
    manifest_json: &str,
    manifest_sig_hex: &str,
) -> LinuxUpdateInstallResult {
    let distro = detect_distro();
    let info = app_version_info_for_distro(paths, protect_app_overwrite, distro);
    if protect_app_overwrite {
        return LinuxUpdateInstallResult {
            status: "blocked_overwrite".to_owned(),
            message: "Protect App From Overwrite is ON. Turn it off in Device Protection before updating Lock-In."
                .to_owned(),
        };
    }
    if !info.can_self_update {
        return LinuxUpdateInstallResult {
            status: "failed".to_owned(),
            message: info.unavailable_reason,
        };
    }

    let staged = match verify_and_stage_for_distro(
        paths,
        EMBEDDED_PUBKEY,
        &info.version_name,
        distro,
        pkg_path,
        manifest_json,
        manifest_sig_hex,
        |path| inspect_pkg_identity(distro, path),
    ) {
        Ok(path) => path,
        Err(result) => return result,
    };

    let status = Command::new("/usr/bin/systemd-run")
        .args([
            "--unit=lockin-self-update",
            "--collect",
            "--no-block",
            "--property=Type=oneshot",
            APPLY_SCRIPT,
        ])
        .arg(&staged)
        .status();

    match status {
        Ok(s) if s.success() => LinuxUpdateInstallResult {
            status: "started".to_owned(),
            message: format!(
                "Installing verified {} package. Lock-In daemon will restart momentarily.",
                distro.label()
            ),
        },
        Ok(s) => {
            let _ = fs::remove_file(&staged);
            LinuxUpdateInstallResult {
                status: "failed".to_owned(),
                message: format!("systemd-run failed to launch self-update ({s})."),
            }
        }
        Err(err) => {
            let _ = fs::remove_file(&staged);
            LinuxUpdateInstallResult {
                status: "failed".to_owned(),
                message: format!("Could not launch systemd-run: {err}"),
            }
        }
    }
}

/// Pure-verifiable staging pipeline for a specific [`LinuxDistro`].
///
/// # Errors
/// Returns a [`LinuxUpdateInstallResult`] describing any signature, version, checksum,
/// or package-identity verification failure.
#[allow(clippy::too_many_arguments)]
pub fn verify_and_stage_for_distro<F>(
    paths: &LinuxPaths,
    pubkey_hex: &str,
    current_version: &str,
    distro: LinuxDistro,
    pkg_path: &Path,
    manifest_json: &str,
    manifest_sig_hex: &str,
    inspect_pkg: F,
) -> Result<PathBuf, LinuxUpdateInstallResult>
where
    F: FnOnce(&Path) -> Result<(String, String), String>,
{
    let fail = |msg: String| LinuxUpdateInstallResult {
        status: "failed".to_owned(),
        message: msg,
    };

    verify_release_manifest(pubkey_hex, manifest_json.as_bytes(), manifest_sig_hex).map_err(
        |e| {
            fail(format!(
                "Release manifest signature verification failed: {e}"
            ))
        },
    )?;

    let manifest = parse_manifest_for_distro(manifest_json, distro).map_err(fail)?;

    let ordering = compare_semver(&manifest.version, current_version)
        .map_err(|e| fail(format!("Invalid version comparison: {e}")))?;
    if ordering != Ordering::Greater {
        return Err(fail(format!(
            "Refusing downgrade or same version (installed={current_version}, update={}).",
            manifest.version
        )));
    }

    let mut src = OpenOptions::new()
        .read(true)
        .custom_flags(crate::safe_fs::O_NOFOLLOW)
        .open(pkg_path)
        .map_err(|e| fail(format!("Downloaded package is missing: {e}")))?;
    let meta = src
        .metadata()
        .map_err(|e| fail(format!("Could not inspect downloaded package: {e}")))?;
    if !meta.file_type().is_file() {
        return Err(fail(
            "Refusing non-regular package file (symlink or directory).".to_owned(),
        ));
    }
    if meta.len() != manifest.pkg_size {
        return Err(fail(format!(
            "Downloaded package size mismatch (got {}, expected {}).",
            meta.len(),
            manifest.pkg_size
        )));
    }

    let updates_dir = paths.state_dir.join("updates");
    fs::create_dir_all(&updates_dir)
        .map_err(|e| fail(format!("Could not create updates staging directory: {e}")))?;
    let _ = fs::set_permissions(&updates_dir, fs::Permissions::from_mode(0o700));

    let staged = updates_dir.join(&manifest.pkg_name);
    let _ = fs::remove_file(&staged);
    let mut dst = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(crate::safe_fs::O_NOFOLLOW)
        .open(&staged)
        .map_err(|e| fail(format!("Could not stage package file: {e}")))?;

    let mut hasher = Sha256::new();
    let mut copied = 0_u64;
    let mut buf = [0_u8; 8 * 1024];
    loop {
        let n = src
            .read(&mut buf)
            .map_err(|e| fail(format!("Could not read downloaded package: {e}")))?;
        if n == 0 {
            break;
        }
        copied = copied.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
        if copied > manifest.pkg_size {
            let _ = fs::remove_file(&staged);
            return Err(fail(
                "Downloaded package grew past the signed size.".to_owned(),
            ));
        }
        hasher.update(&buf[..n]);
        dst.write_all(&buf[..n])
            .map_err(|e| fail(format!("Could not stage package file: {e}")))?;
    }
    dst.sync_all()
        .map_err(|e| fail(format!("Could not flush staged package: {e}")))?;
    if copied != manifest.pkg_size {
        let _ = fs::remove_file(&staged);
        return Err(fail(
            "Downloaded package size changed while staging.".to_owned(),
        ));
    }
    let actual = hex_encode(hasher.finalize().as_slice());
    if !actual.eq_ignore_ascii_case(manifest.pkg_sha256.trim()) {
        let _ = fs::remove_file(&staged);
        return Err(fail(format!(
            "Staged package checksum verification failed: expected {}, got {actual}.",
            manifest.pkg_sha256
        )));
    }

    let (pkg_name, pkg_ver) = match inspect_pkg(&staged) {
        Ok(id) => id,
        Err(err) => {
            let _ = fs::remove_file(&staged);
            return Err(fail(err));
        }
    };
    let pkg_core = strip_pkg_revision(&pkg_ver);
    if pkg_name != PACKAGE_NAME || pkg_core != manifest.version {
        let _ = fs::remove_file(&staged);
        return Err(fail(format!(
            "Package metadata mismatch: expected {PACKAGE_NAME} {}, found {pkg_name} {pkg_ver}.",
            manifest.version
        )));
    }

    Ok(staged)
}

/// Backward-compatible Arch Linux staging wrapper used by existing callers and tests.
///
/// # Errors
/// Returns a [`LinuxUpdateInstallResult`] describing any verification failure.
pub fn verify_and_stage<F>(
    paths: &LinuxPaths,
    pubkey_hex: &str,
    current_version: &str,
    pkg_path: &Path,
    manifest_json: &str,
    manifest_sig_hex: &str,
    inspect_pkg: F,
) -> Result<PathBuf, LinuxUpdateInstallResult>
where
    F: FnOnce(&Path) -> Result<(String, String), String>,
{
    verify_and_stage_for_distro(
        paths,
        pubkey_hex,
        current_version,
        LinuxDistro::Arch,
        pkg_path,
        manifest_json,
        manifest_sig_hex,
        inspect_pkg,
    )
}

fn inspect_pkg_identity(distro: LinuxDistro, pkg_path: &Path) -> Result<(String, String), String> {
    match distro {
        LinuxDistro::Arch => inspect_pacman_pkg_identity(pkg_path),
        LinuxDistro::Debian => inspect_deb_pkg_identity(pkg_path),
        LinuxDistro::Fedora => inspect_rpm_pkg_identity(pkg_path),
        LinuxDistro::Unknown => Err("Unsupported Linux distribution.".to_owned()),
    }
}

fn parse_name_version_pair(stdout: &str, tool: &str) -> Result<(String, String), String> {
    let mut parts = stdout.split_whitespace();
    let Some(name) = parts.next() else {
        return Err(format!("Could not read package name from {tool}."));
    };
    let Some(ver) = parts.next() else {
        return Err(format!("Could not read package version from {tool}."));
    };
    Ok((name.to_owned(), ver.to_owned()))
}

fn inspect_pacman_pkg_identity(pkg_path: &Path) -> Result<(String, String), String> {
    let output = Command::new("/usr/bin/pacman")
        .args(["-Qp"])
        .arg(pkg_path)
        .output()
        .map_err(|e| format!("Failed to inspect package with pacman -Qp: {e}"))?;
    if !output.status.success() {
        return Err("Downloaded file is not a valid Arch Linux package.".to_owned());
    }
    parse_name_version_pair(&String::from_utf8_lossy(&output.stdout), "pacman -Qp")
}

fn inspect_deb_pkg_identity(pkg_path: &Path) -> Result<(String, String), String> {
    let output = Command::new("/usr/bin/dpkg-deb")
        .args(["-W", "--showformat=${Package} ${Version}\n"])
        .arg(pkg_path)
        .output()
        .map_err(|e| format!("Failed to inspect package with dpkg-deb: {e}"))?;
    if !output.status.success() {
        return Err("Downloaded file is not a valid Debian package.".to_owned());
    }
    parse_name_version_pair(&String::from_utf8_lossy(&output.stdout), "dpkg-deb")
}

fn inspect_rpm_pkg_identity(pkg_path: &Path) -> Result<(String, String), String> {
    let output = Command::new("/usr/bin/rpm")
        .args(["-qp", "--qf", "%{NAME} %{VERSION}\n"])
        .arg(pkg_path)
        .output()
        .map_err(|e| format!("Failed to inspect package with rpm -qp: {e}"))?;
    if !output.status.success() {
        return Err("Downloaded file is not a valid Fedora RPM package.".to_owned());
    }
    parse_name_version_pair(&String::from_utf8_lossy(&output.stdout), "rpm -qp")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_crypto::{
        generate_release_keypair, hex_encode, sha256_file_hex, sign_release_manifest,
    };

    fn signed_fixture_for(
        dir: &Path,
        version: &str,
        distro: LinuxDistro,
        filename: &str,
    ) -> (PathBuf, String, String, String) {
        let pkg = dir.join(filename);
        fs::write(&pkg, format!("pkg-bytes-{version}-{filename}")).expect("write pkg");
        let sha = sha256_file_hex(&pkg).expect("sha");
        let size = fs::metadata(&pkg).expect("meta").len();
        let asset_key = distro.asset_key().expect("asset key");
        let manifest = format!(
            r#"{{"schema":1,"version":"{version}","versionCode":5,"assets":{{"{asset_key}":{{"name":"{filename}","sha256":"{sha}","size":{size}}}}}}}"#
        );
        let (seed, pubkey) = generate_release_keypair();
        let sig = hex_encode(&sign_release_manifest(&seed, manifest.as_bytes()));
        (pkg, manifest, sig, hex_encode(&pubkey))
    }

    fn signed_fixture(dir: &Path, version: &str) -> (PathBuf, String, String, String) {
        signed_fixture_for(
            dir,
            version,
            LinuxDistro::Arch,
            &format!("lockin-{version}-1-x86_64.pkg.tar.zst"),
        )
    }

    #[test]
    fn detects_distros_from_os_release() {
        assert_eq!(
            LinuxDistro::parse_os_release("ID=arch\nPRETTY_NAME=\"Arch Linux\"\n"),
            LinuxDistro::Arch
        );
        assert_eq!(
            LinuxDistro::parse_os_release("ID=cachyos\nID_LIKE=arch\n"),
            LinuxDistro::Arch
        );
        assert_eq!(
            LinuxDistro::parse_os_release("ID=ubuntu\nID_LIKE=debian\n"),
            LinuxDistro::Debian
        );
        assert_eq!(
            LinuxDistro::parse_os_release("ID=\"debian\"\nVERSION_ID=\"12\"\n"),
            LinuxDistro::Debian
        );
        assert_eq!(
            LinuxDistro::parse_os_release("ID=pop\nID_LIKE=\"ubuntu debian\"\n"),
            LinuxDistro::Debian
        );
        assert_eq!(
            LinuxDistro::parse_os_release("ID=fedora\nVERSION_ID=41\n"),
            LinuxDistro::Fedora
        );
        assert_eq!(
            LinuxDistro::parse_os_release("ID=nobara\nID_LIKE=\"fedora\"\n"),
            LinuxDistro::Fedora
        );
        assert_eq!(
            LinuxDistro::parse_os_release("ID=alpine\n"),
            LinuxDistro::Unknown
        );
    }

    #[test]
    fn builds_backend_commands_and_setup_hints_per_distro() {
        let pkg = Path::new("/var/lib/lockin/updates/lockin.pkg");
        let (bin, args) = LinuxDistro::Arch
            .install_package_command(pkg)
            .expect("arch cmd");
        assert_eq!(bin, "/usr/bin/pacman");
        assert_eq!(
            args,
            vec!["-U", "--noconfirm", "/var/lib/lockin/updates/lockin.pkg"]
        );

        let (bin, args) = LinuxDistro::Debian
            .install_package_command(pkg)
            .expect("deb cmd");
        assert_eq!(bin, "/usr/bin/apt-get");
        assert_eq!(
            args,
            vec!["install", "-y", "/var/lib/lockin/updates/lockin.pkg"]
        );

        let (bin, args) = LinuxDistro::Fedora
            .install_package_command(pkg)
            .expect("rpm cmd");
        assert_eq!(bin, "/usr/bin/dnf");
        assert_eq!(
            args,
            vec!["install", "-y", "/var/lib/lockin/updates/lockin.pkg"]
        );

        assert!(LinuxDistro::Unknown.install_package_command(pkg).is_none());

        assert!(geoclue_setup_command(LinuxDistro::Arch).contains("sudo pacman -S geoclue"));
        assert!(
            geoclue_setup_command(LinuxDistro::Debian)
                .contains("sudo apt-get install -y geoclue-2.0")
        );
        assert!(
            geoclue_setup_command(LinuxDistro::Fedora).contains("sudo dnf install -y geoclue2")
        );

        assert_eq!(
            nftables_setup_command(LinuxDistro::Arch),
            "sudo pacman -S nftables"
        );
        assert_eq!(
            nftables_setup_command(LinuxDistro::Debian),
            "sudo apt-get install -y nftables"
        );
        assert_eq!(
            nftables_setup_command(LinuxDistro::Fedora),
            "sudo dnf install -y nftables"
        );

        assert!(overlay_setup_command(LinuxDistro::Debian).contains("libgtk4-layer-shell0"));
        assert!(overlay_setup_command(LinuxDistro::Fedora).contains("gtk4-layer-shell"));
        assert!(!geoclue_setup_command(LinuxDistro::Debian).contains("pacman"));
        assert!(!geoclue_setup_command(LinuxDistro::Fedora).contains("pacman"));
    }

    #[test]
    fn parses_package_queries_and_revisions() {
        assert_eq!(strip_pkg_revision("2.0.1-1"), "2.0.1");
        assert_eq!(strip_pkg_revision("1:2.0.1-1.fc41"), "2.0.1");
        assert_eq!(
            parse_pacman_installed("lockin 1.1.2-1\n"),
            Some("1.1.2".to_owned())
        );
        assert_eq!(
            parse_dpkg_installed("install ok installed\t1.1.2-1\n"),
            Some("1.1.2".to_owned())
        );
        assert_eq!(
            parse_dpkg_installed("deinstall ok config-files\t1.1.2-1\n"),
            None
        );
        assert_eq!(parse_rpm_installed("1.1.2\n"), Some("1.1.2".to_owned()));
    }

    #[test]
    fn selects_and_stages_deb_and_rpm_artifacts() {
        let tmp = tempfile::tempdir().expect("tmp");
        let paths = LinuxPaths::sandbox(tmp.path());

        let (deb_pkg, deb_manifest, deb_sig, deb_pub) = signed_fixture_for(
            tmp.path(),
            "2.0.2",
            LinuxDistro::Debian,
            "lockin_2.0.2-1_amd64.deb",
        );
        let staged_deb = verify_and_stage_for_distro(
            &paths,
            &deb_pub,
            "2.0.0",
            LinuxDistro::Debian,
            &deb_pkg,
            &deb_manifest,
            &deb_sig,
            |_| Ok(("lockin".to_owned(), "2.0.2-1".to_owned())),
        )
        .expect("deb stage");
        assert!(staged_deb.to_string_lossy().ends_with(".deb"));

        let (rpm_pkg, rpm_manifest, rpm_sig, rpm_pub) = signed_fixture_for(
            tmp.path(),
            "2.0.3",
            LinuxDistro::Fedora,
            "lockin-2.0.3-1.fc41.x86_64.rpm",
        );
        let staged_rpm = verify_and_stage_for_distro(
            &paths,
            &rpm_pub,
            "2.0.0",
            LinuxDistro::Fedora,
            &rpm_pkg,
            &rpm_manifest,
            &rpm_sig,
            |_| Ok(("lockin".to_owned(), "2.0.3".to_owned())),
        )
        .expect("rpm stage");
        assert!(staged_rpm.to_string_lossy().ends_with(".rpm"));

        // Rejects mismatched distro asset in manifest.
        let err = parse_manifest_for_distro(&deb_manifest, LinuxDistro::Fedora)
            .expect_err("fedora should reject deb-only manifest");
        assert!(err.contains("linux_rpm_x86_64"));

        // Rejects path-traversal package filename.
        let evil_manifest = r#"{"schema":1,"version":"2.0.4","versionCode":6,"assets":{"linux_deb_x86_64":{"name":"lockin/../evil.deb","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","size":10}}}"#;
        assert!(parse_manifest_for_distro(evil_manifest, LinuxDistro::Debian).is_err());
    }

    #[test]
    fn install_blocked_when_protect_app_overwrite_is_on() {
        let tmp = tempfile::tempdir().expect("tmp");
        let paths = LinuxPaths::sandbox(tmp.path());
        let (pkg, manifest, sig, _) = signed_fixture(tmp.path(), "2.0.1");
        let res = install_app_update(&paths, true, &pkg, &manifest, &sig);
        assert_eq!(res.status, "blocked_overwrite");
    }

    #[test]
    fn verify_and_stage_accepts_valid_upgrade_and_rejects_tamper() {
        let tmp = tempfile::tempdir().expect("tmp");
        let paths = LinuxPaths::sandbox(tmp.path());
        let (pkg, manifest, sig, pubkey) = signed_fixture(tmp.path(), "2.0.1");

        // Happy path
        let staged = verify_and_stage(&paths, &pubkey, "2.0.0", &pkg, &manifest, &sig, |_| {
            Ok(("lockin".to_owned(), "2.0.1-1".to_owned()))
        })
        .expect("valid upgrade");
        assert!(staged.is_file());
        assert!(staged.starts_with(paths.state_dir.join("updates")));

        // Downgrade / equal rejected
        let err = verify_and_stage(&paths, &pubkey, "2.0.1", &pkg, &manifest, &sig, |_| {
            Ok(("lockin".to_owned(), "2.0.1-1".to_owned()))
        })
        .expect_err("equal version rejected");
        assert_eq!(err.status, "failed");

        // Bad signature rejected
        let bad_sig = "0".repeat(128);
        let err = verify_and_stage(&paths, &pubkey, "2.0.0", &pkg, &manifest, &bad_sig, |_| {
            Ok(("lockin".to_owned(), "2.0.1-1".to_owned()))
        })
        .expect_err("bad sig rejected");
        assert_eq!(err.status, "failed");

        // Wrong package identity rejected and staged file cleaned up
        let err = verify_and_stage(&paths, &pubkey, "2.0.0", &pkg, &manifest, &sig, |_| {
            Ok(("evil-pkg".to_owned(), "2.0.1-1".to_owned()))
        })
        .expect_err("wrong pkg name rejected");
        assert_eq!(err.status, "failed");
        assert!(!staged.exists());

        // Corrupted payload rejected
        fs::write(&pkg, b"corrupted").expect("corrupt");
        let err = verify_and_stage(&paths, &pubkey, "2.0.0", &pkg, &manifest, &sig, |_| {
            Ok(("lockin".to_owned(), "2.0.1-1".to_owned()))
        })
        .expect_err("sha mismatch rejected");
        assert_eq!(err.status, "failed");
    }
}
