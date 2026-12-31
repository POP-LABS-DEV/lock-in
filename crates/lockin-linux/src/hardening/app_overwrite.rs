//! App Overwrite Protection (`Protections.protect_app_overwrite`).
//!
//! Protects installed Lock-In binaries, systemd units, native messaging manifests,
//! pacman package transactions (strictly `Target = lockin`), and the auto-detected
//! Android release keystore without freezing the git source repo or breaking general
//! `sudo pacman -Syu` / `sudo stash` / ADB workflows.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::hardening::fs_ops::{
    chattr_denied, is_immutable, remove_protected, set_immutable, write_protected,
};
use crate::paths::LinuxPaths;
use crate::sys_native::InotifyWatch;

/// Belt-and-suspenders periodic full SHA-256 sweep even when metadata and `inotify`
/// report no modifications. Any metadata or `inotify` change hashes immediately.
const FULL_HASH_SWEEP_INTERVAL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStatStamp {
    dev: u64,
    ino: u64,
    len: u64,
    ctime: i64,
    ctime_nsec: i64,
    mtime: i64,
    mtime_nsec: i64,
}

impl FileStatStamp {
    fn of(path: &Path) -> Option<Self> {
        let m = fs::metadata(path).ok()?;
        Some(Self {
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
            ctime: m.ctime(),
            ctime_nsec: m.ctime_nsec(),
            mtime: m.mtime(),
            mtime_nsec: m.mtime_nsec(),
        })
    }
}

#[derive(Default)]
struct CanaryHashCache {
    inotify: Option<InotifyWatch>,
    inotify_init: bool,
    watched: HashSet<PathBuf>,
    verified: HashMap<PathBuf, (FileStatStamp, String)>,
    last_full_sweep: Option<Instant>,
}

impl CanaryHashCache {
    fn ensure_watch(&mut self, path: &Path) {
        if !self.inotify_init {
            self.inotify_init = true;
            self.inotify = InotifyWatch::open();
        }
        let Some(watch) = self.inotify.as_ref() else {
            return;
        };
        if !self.watched.contains(path) && watch.watch(path) {
            self.watched.insert(path.to_path_buf());
        }
        if let Some(parent) = path.parent()
            && !self.watched.contains(parent)
            && watch.watch(parent)
        {
            self.watched.insert(parent.to_path_buf());
        }
    }

    fn drain_inotify(&self) -> bool {
        self.inotify.as_ref().is_some_and(InotifyWatch::drain_any)
    }

    fn clear(&mut self) {
        self.verified.clear();
        self.last_full_sweep = None;
    }
}

static CANARY_CACHE: OnceLock<Mutex<CanaryHashCache>> = OnceLock::new();

fn canary_cache() -> &'static Mutex<CanaryHashCache> {
    CANARY_CACHE.get_or_init(|| Mutex::new(CanaryHashCache::default()))
}

/// One freeze attempt per process. `chattr +i` is not permitted here, and a second
/// walk of `/usr/lib/lockin` was starting before the first walk noticed.
static FREEZE_STARTED: AtomicBool = AtomicBool::new(false);

fn claim_freeze_attempt() -> bool {
    !FREEZE_STARTED.swap(true, Ordering::SeqCst)
}

const FORBIDDEN_KEYSTORE_PREFIXES: &[&str] = &[
    "/usr", "/etc", "/var", "/boot", "/bin", "/sbin", "/lib", "/lib64", "/run", "/proc", "/sys",
    "/dev", "/tmp", "/root", "/opt", "/srv",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OverwriteManifest {
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeystoreSeal {
    pub path: String,
    pub orig_uid: u32,
    pub orig_gid: u32,
    pub orig_mode: u32,
    pub sha256: String,
}

/// Renders `/etc/pacman.d/hooks/10-lockin-protect.hook` strictly scoped to `lockin`.
#[must_use]
pub fn render_pacman_hook() -> String {
    "# Managed by Lock-In (scoped strictly to lockin)\n\
[Trigger]\n\
Operation = Upgrade\n\
Operation = Remove\n\
Type = Package\n\
Target = lockin\n\
\n\
[Action]\n\
Description = Lock-In App Overwrite Protection is active\n\
When = PreTransaction\n\
Exec = /bin/sh -c 'echo \"Lock-In: App Overwrite Protection is ON. Turn it off in Lock-In Device Protection before upgrading or removing lockin.\" >&2; exit 1'\n\
AbortOnFail\n"
        .to_owned()
}

/// Verifies the pacman hook only targets `lockin` and never `*` or other packages.
#[must_use]
pub fn pacman_hook_stays_scoped(text: &str) -> bool {
    let targets: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Target ="))
        .map(str::trim)
        .collect();
    targets == ["lockin"] && text.contains("AbortOnFail") && text.contains("PreTransaction")
}

/// Validates that `path` is a safe Android release keystore file to seal.
#[must_use]
pub fn validate_keystore_path(path: &Path, state_dir: &Path) -> bool {
    validate_keystore_path_in_home(path, state_dir, None)
}

/// Same as [`validate_keystore_path`], and when `home` is known the keystore must
/// sit strictly inside that user's home with no symlink components.
#[must_use]
pub fn validate_keystore_path_in_home(path: &Path, state_dir: &Path, home: Option<&Path>) -> bool {
    if !path.is_absolute() {
        return false;
    }
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return false;
    }
    if path.starts_with(state_dir) || state_dir.starts_with(path) {
        return false;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name == "debug.keystore" || name.is_empty() {
        return false;
    }
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = canon.to_string_lossy();
    if FORBIDDEN_KEYSTORE_PREFIXES
        .iter()
        .any(|prefix| s == *prefix || s.starts_with(&format!("{prefix}/")))
    {
        return false;
    }
    if let Some(home) = home {
        if !crate::safe_fs::no_symlink_components(home, path) {
            return false;
        }
        if !crate::safe_fs::confined_under_home(&canon, home) {
            return false;
        }
    } else if !no_symlink_ancestors(path) {
        return false;
    }
    true
}

fn no_symlink_ancestors(path: &Path) -> bool {
    let mut cursor = PathBuf::new();
    for component in path.components() {
        cursor.push(component);
        if let Ok(meta) = fs::symlink_metadata(&cursor)
            && meta.file_type().is_symlink()
        {
            return false;
        }
    }
    true
}

/// Auto-detects the Android release keystore for `username` by inspecting:
/// 1. Previously sealed keystore metadata (`paths.keystore_seal_file`)
/// 2. `LOCKIN_KEYSTORE_PATH` env var
/// 3. `key.properties` / `.env` in common Lock-In checkout locations under the user's home
/// 4. Common default keystore paths under `~/.android` and `~/.config/lockin`
#[must_use]
pub fn detect_android_keystore(
    paths: &LinuxPaths,
    username: Option<&str>,
    extra_roots: &[PathBuf],
) -> Option<PathBuf> {
    if let Some(seal) = load_keystore_seal(paths) {
        let p = PathBuf::from(&seal.path);
        if validate_keystore_path_in_home(
            &p,
            &paths.state_dir,
            username.and_then(resolve_user_home).as_deref(),
        ) {
            return Some(p);
        }
    }

    let home = username.and_then(resolve_user_home);

    if let Ok(env_val) = std::env::var("LOCKIN_KEYSTORE_PATH") {
        if let Some(p) = resolve_candidate(&env_val, home.as_deref(), None)
            && validate_keystore_path_in_home(&p, &paths.state_dir, home.as_deref())
        {
            return Some(p);
        }
    }

    let mut repo_candidates: Vec<PathBuf> = extra_roots.to_vec();
    if let Some(ref h) = home {
        for rel in [
            "Engineering/lock-in",
            "lock-in",
            "dev/lock-in",
            "src/lock-in",
            "Projects/lock-in",
        ] {
            repo_candidates.push(h.join(rel));
        }
    }

    for repo in &repo_candidates {
        let android_dir = repo.join("app/apps/lockin/android");
        let key_props = android_dir.join("key.properties");
        if let Some(raw) = parse_prop_value(
            &key_props,
            &["storeFile", "keystorePath", "LOCKIN_KEYSTORE_PATH"],
        ) && let Some(p) = resolve_candidate(&raw, home.as_deref(), Some(&android_dir))
            && validate_keystore_path_in_home(&p, &paths.state_dir, home.as_deref())
        {
            return Some(p);
        }
        let env_file = repo.join(".env");
        if let Some(raw) = parse_prop_value(&env_file, &["LOCKIN_KEYSTORE_PATH"])
            && let Some(p) = resolve_candidate(&raw, home.as_deref(), Some(repo))
            && validate_keystore_path_in_home(&p, &paths.state_dir, home.as_deref())
        {
            return Some(p);
        }
    }

    if let Some(ref h) = home {
        for rel in [
            ".android/lockin-release.keystore",
            ".android/lockin-release.jks",
            ".android/lockin.keystore",
            ".android/lockin.jks",
            ".config/lockin/lockin-release.keystore",
            ".config/lockin/lockin-release.jks",
        ] {
            let candidate = h.join(rel);
            if validate_keystore_path_in_home(&candidate, &paths.state_dir, Some(h)) {
                return Some(candidate);
            }
        }
    }

    None
}

/// Engages App Overwrite Protection: pacman hook (on Arch/pacman systems only),
/// binary/unit immutability, SHA-256 manifest, and sealing the auto-detected Android
/// release keystore.
///
/// # Errors
/// Returns an IO error if required protection metadata or the pacman hook cannot be written.
pub fn engage(
    paths: &LinuxPaths,
    username: Option<&str>,
    extra_roots: &[PathBuf],
) -> io::Result<()> {
    engage_with_pacman(
        paths,
        username,
        extra_roots,
        crate::update::supports_pacman(),
    )
}

static THAWED: AtomicBool = AtomicBool::new(false);

fn engage_with_pacman(
    paths: &LinuxPaths,
    username: Option<&str>,
    extra_roots: &[PathBuf],
    pacman_installed: bool,
) -> io::Result<()> {
    let prod = paths.is_production();
    THAWED.store(false, Ordering::SeqCst);
    if pacman_installed {
        let hook = render_pacman_hook();
        if !pacman_hook_stays_scoped(&hook) {
            return Err(io::Error::other("pacman hook failed scope check"));
        }
        write_protected(&paths.pacman_hook_file, hook.as_bytes(), 0o644, true, prod)?;
    }

    if !paths.overwrite_manifest_file.exists() {
        let manifest = compute_manifest(paths);
        let bytes = serde_json::to_vec_pretty(&manifest).map_err(io::Error::other)?;
        write_protected(&paths.overwrite_manifest_file, &bytes, 0o644, true, prod)?;
    }

    if let Some(ks) = detect_android_keystore(paths, username, extra_roots) {
        let _ = seal_keystore(paths, &ks);
    }

    if prod && claim_freeze_attempt() {
        set_installed_immutability(paths, true);
    }
    Ok(())
}

/// Releases App Overwrite Protection: removes pacman hook, clears binary/unit `+i`,
/// deletes manifest, and restores the sealed Android keystore ownership/permissions.
///
/// # Errors
/// Returns an IO error if removing protected state files fails.
pub fn release(paths: &LinuxPaths) -> io::Result<()> {
    let prod = paths.is_production();
    let had_state = paths.overwrite_manifest_file.exists()
        || paths.pacman_hook_file.exists()
        || paths.keystore_seal_file.exists();
    FREEZE_STARTED.store(false, Ordering::SeqCst);
    if prod && (had_state || !THAWED.swap(true, Ordering::SeqCst)) {
        set_installed_immutability(paths, false);
        THAWED.store(true, Ordering::SeqCst);
    }
    let _ = unseal_keystore(paths);
    remove_protected(&paths.pacman_hook_file, prod)?;
    remove_protected(&paths.overwrite_manifest_file, prod)?;
    canary_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    Ok(())
}

/// Periodic canary tick: checks binary metadata, `+i` attributes, pacman hook, unit shadows,
/// and keystore seal; runs full SHA-256 immediately on startup, on any `inotify` or `stat()`
/// change, or on a 5-minute full verification sweep.
#[must_use]
pub fn tick_canaries(paths: &LinuxPaths, active: bool) -> Vec<String> {
    tick_canaries_with_pacman(paths, active, crate::update::supports_pacman())
}

fn tick_canaries_with_pacman(
    paths: &LinuxPaths,
    active: bool,
    pacman_installed: bool,
) -> Vec<String> {
    if !active {
        return Vec::new();
    }
    let prod = paths.is_production();
    let mut tampered = Vec::new();
    let now = Instant::now();
    let mut cache = canary_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let inotify_dirty = cache.drain_inotify();
    let sweep_due = cache
        .last_full_sweep
        .is_none_or(|at| now.saturating_duration_since(at) >= FULL_HASH_SWEEP_INTERVAL);
    let force_hash = inotify_dirty || sweep_due;

    if pacman_installed {
        let expected_hook = render_pacman_hook();
        let hook_altered = match fs::read_to_string(&paths.pacman_hook_file) {
            Ok(actual) => actual != expected_hook,
            Err(_) => true,
        };
        if hook_altered || (prod && !chattr_denied() && !is_immutable(&paths.pacman_hook_file)) {
            tampered.push(format!(
                "Pacman overwrite guard altered: {}",
                paths.pacman_hook_file.display()
            ));
            let _ = write_protected(
                &paths.pacman_hook_file,
                expected_hook.as_bytes(),
                0o644,
                true,
                prod,
            );
        }
    }

    for shadow_name in ["lockind.service", "lockind-watchdog.service"] {
        let shadow = paths.systemd_etc_dir.join(shadow_name);
        if shadow.exists() {
            tampered.push(format!(
                "Systemd unit shadow detected: {}",
                shadow.display()
            ));
            let _ = remove_protected(&shadow, prod);
        }
    }

    if let Some(manifest) = load_manifest(paths) {
        for (path_str, expected_hash) in &manifest.files {
            let p = Path::new(path_str);
            if !p.exists() {
                cache.verified.remove(p);
                tampered.push(format!("Protected binary missing: {path_str}"));
                continue;
            }
            cache.ensure_watch(p);
            if prod
                && !chattr_denied()
                && !is_immutable(p)
                && !FREEZE_STARTED.load(Ordering::Relaxed)
            {
                tampered.push(format!("Protected binary thawed: {path_str}"));
                let _ = set_immutable(p, true);
            }
            let stamp = FileStatStamp::of(p);
            let cached_ok = !force_hash
                && stamp.is_some()
                && cache
                    .verified
                    .get(p)
                    .is_some_and(|(s, h)| Some(*s) == stamp && h == expected_hash);
            if !cached_ok && let Ok(actual) = sha256_file(p) {
                if &actual != expected_hash {
                    cache.verified.remove(p);
                    tampered.push(format!("Protected binary overwritten: {path_str}"));
                } else if let Some(st) = stamp {
                    cache.verified.insert(p.to_path_buf(), (st, actual));
                }
            }
        }
    }

    if prod
        && !chattr_denied()
        && paths.lib_dir.is_dir()
        && !is_immutable(&paths.lib_dir)
        && claim_freeze_attempt()
    {
        tampered.push(format!(
            "Protected directory thawed: {}",
            paths.lib_dir.display()
        ));
        let _ = set_tree_immutable(&paths.lib_dir, true);
    }

    if let Some(seal) = load_keystore_seal(paths) {
        let ks = Path::new(&seal.path);
        if !ks.exists() {
            cache.verified.remove(ks);
            tampered.push(format!("Sealed Android keystore missing: {}", seal.path));
        } else {
            cache.ensure_watch(ks);
            let mut needs_reseal = false;
            if prod && !chattr_denied() && !is_immutable(ks) {
                tampered.push(format!("Sealed Android keystore thawed: {}", seal.path));
                needs_reseal = true;
            }
            if prod
                && let Ok(meta) = fs::metadata(ks)
                && (meta.uid() != 0 || (meta.mode() & 0o777) != 0o600)
            {
                tampered.push(format!(
                    "Sealed Android keystore permissions altered: {}",
                    seal.path
                ));
                needs_reseal = true;
            }
            let stamp = FileStatStamp::of(ks);
            let cached_ok = !force_hash
                && stamp.is_some()
                && cache
                    .verified
                    .get(ks)
                    .is_some_and(|(s, h)| Some(*s) == stamp && h == &seal.sha256);
            if !cached_ok && let Ok(actual) = sha256_file(ks) {
                if actual != seal.sha256 {
                    cache.verified.remove(ks);
                    tampered.push(format!("Sealed Android keystore modified: {}", seal.path));
                } else if let Some(st) = stamp {
                    cache.verified.insert(ks.to_path_buf(), (st, actual));
                }
            }
            if needs_reseal {
                let _ = apply_keystore_lock_attrs(ks);
            }
        }
    }
    if sweep_due {
        cache.last_full_sweep = Some(now);
    }

    tampered
}

/// Temporarily unlocks the two systemd drop-in directories before `systemd::engage`/`release`
/// updates `lockin-protect.conf` inside them.
pub fn unlock_dropin_dirs(paths: &LinuxPaths) {
    if !paths.is_production() {
        return;
    }
    for dir in dropin_dirs(paths) {
        if dir.is_dir() && is_immutable(&dir) {
            let _ = set_immutable(&dir, false);
        }
    }
}

fn protected_regular_files(paths: &LinuxPaths) -> Vec<PathBuf> {
    let mut files = vec![
        paths.bin_dir.join("lockind"),
        paths.bin_dir.join("lockind-watchdog"),
        paths.bin_dir.join("lockin-tray"),
        paths.bin_dir.join("lockin"),
        paths.systemd_unit_dir.join("lockind.service"),
        paths.systemd_unit_dir.join("lockind-watchdog.service"),
        paths.systemd_unit_dir.join("lockind-watchdog.timer"),
        paths.lib_dir.join("liblockin_ffi.so"),
        paths.lib_dir.join("app/lockin"),
        paths.lib_dir.join("lockin-apply-update.sh"),
        paths.lib_dir.join("release-pubkey.txt"),
    ];
    files.extend(paths.native_messaging_manifests.iter().cloned());
    files
        .into_iter()
        .filter(|p| {
            fs::symlink_metadata(p)
                .map(|m| m.file_type().is_file())
                .unwrap_or(false)
        })
        .collect()
}

fn dropin_dirs(paths: &LinuxPaths) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(p) = paths.systemd_lockind_dropin.parent() {
        dirs.push(p.to_path_buf());
    }
    if let Some(p) = paths.systemd_watchdog_dropin.parent() {
        dirs.push(p.to_path_buf());
    }
    dirs
}

fn set_installed_immutability(paths: &LinuxPaths, freeze: bool) {
    if !freeze {
        for dir in dropin_dirs(paths) {
            if dir.is_dir() {
                let _ = set_immutable(&dir, false);
            }
        }
        if paths.lib_dir.is_dir() {
            let _ = set_tree_immutable(&paths.lib_dir, false);
        }
        for file in protected_regular_files(paths) {
            let _ = set_immutable(&file, false);
        }
    } else {
        for file in protected_regular_files(paths) {
            let _ = set_immutable(&file, true);
        }
        if paths.lib_dir.is_dir() {
            let _ = set_tree_immutable(&paths.lib_dir, true);
        }
        for dir in dropin_dirs(paths) {
            if dir.is_dir() {
                let _ = set_immutable(&dir, true);
            }
        }
    }
}

fn set_tree_immutable(root: &Path, freeze: bool) -> io::Result<()> {
    if freeze {
        if !crate::hardening::fs_ops::chattr_tree_permitted(root) {
            return Err(io::Error::other("chattr is not permitted"));
        }
    }
    let flag = if freeze { "+i" } else { "-i" };
    let status = Command::new("find")
        .arg("-P")
        .arg(root)
        .arg("-xdev")
        .args([
            "(", "-type", "f", "-o", "-type", "d", ")", "-exec", "chattr", flag, "{}", "+",
        ])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("find/chattr {flag} failed")))
    }
}

fn compute_manifest(paths: &LinuxPaths) -> OverwriteManifest {
    let mut files = BTreeMap::new();
    for p in protected_regular_files(paths) {
        if let Ok(hash) = sha256_file(&p) {
            files.insert(p.to_string_lossy().into_owned(), hash);
        }
    }
    OverwriteManifest { files }
}

fn load_manifest(paths: &LinuxPaths) -> Option<OverwriteManifest> {
    let text = fs::read_to_string(&paths.overwrite_manifest_file).ok()?;
    serde_json::from_str(&text).ok()
}

fn load_keystore_seal(paths: &LinuxPaths) -> Option<KeystoreSeal> {
    let text = fs::read_to_string(&paths.keystore_seal_file).ok()?;
    serde_json::from_str(&text).ok()
}

fn seal_keystore(paths: &LinuxPaths, ks: &Path) -> io::Result<()> {
    let prod = paths.is_production();
    if load_keystore_seal(paths).is_none() {
        let meta = fs::metadata(ks)?;
        let hash = sha256_file(ks)?;
        let seal = KeystoreSeal {
            path: ks.to_string_lossy().into_owned(),
            orig_uid: meta.uid(),
            orig_gid: meta.gid(),
            orig_mode: meta.mode() & 0o777,
            sha256: hash,
        };
        let bytes = serde_json::to_vec_pretty(&seal).map_err(io::Error::other)?;
        write_protected(&paths.keystore_seal_file, &bytes, 0o644, true, prod)?;
    }
    if prod {
        apply_keystore_lock_attrs(ks)?;
    }
    Ok(())
}

fn apply_keystore_lock_attrs(ks: &Path) -> io::Result<()> {
    let _ = set_immutable(ks, false);
    let _ = Command::new("chown")
        .args(["-h", "--", "0:0"])
        .arg(ks)
        .status();
    crate::safe_fs::fchmod_nofollow(ks, 0o600)?;
    set_immutable(ks, true)
}

fn unseal_keystore(paths: &LinuxPaths) -> io::Result<()> {
    let prod = paths.is_production();
    if let Some(seal) = load_keystore_seal(paths) {
        let ks = Path::new(&seal.path);
        if ks.exists() && prod {
            let _ = set_immutable(ks, false);
            let owner = format!("{}:{}", seal.orig_uid, seal.orig_gid);
            let _ = Command::new("chown")
                .args(["-h", "--"])
                .arg(owner)
                .arg(ks)
                .status();
            let _ = crate::safe_fs::fchmod_nofollow(ks, seal.orig_mode);
        }
    }
    remove_protected(&paths.keystore_seal_file, prod)
}

fn sha256_file(path: &Path) -> io::Result<String> {
    use std::fmt::Write as _;
    let bytes = fs::read(path)?;
    let digest = Sha256::digest(&bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

fn resolve_user_home(username: &str) -> Option<PathBuf> {
    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let mut parts = line.split(':');
            if parts.next() == Some(username)
                && let Some(home) = parts.nth(4)
                && !home.is_empty()
            {
                return Some(PathBuf::from(home));
            }
        }
    }
    let fallback = PathBuf::from(format!("/home/{username}"));
    fallback.is_dir().then_some(fallback)
}

fn parse_prop_value(path: &Path, keys: &[&str]) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let k = k.trim();
        if keys.contains(&k) {
            let mut val = v.trim();
            if (val.starts_with('"') && val.ends_with('"'))
                || (val.starts_with('\'') && val.ends_with('\''))
            {
                val = &val[1..val.len().saturating_sub(1)];
            }
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

fn resolve_candidate(raw: &str, home: Option<&Path>, base_dir: Option<&Path>) -> Option<PathBuf> {
    let expanded = if let Some(rest) = raw.strip_prefix("~/") {
        home?.join(rest)
    } else {
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            p
        } else {
            base_dir?.join(p)
        }
    };
    fs::canonicalize(&expanded).ok().or(Some(expanded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacman_hook_is_strictly_scoped_to_lockin() {
        let hook = render_pacman_hook();
        assert!(pacman_hook_stays_scoped(&hook));
        assert!(hook.contains("Target = lockin"));
        assert!(!hook.contains("Target = *"));
    }

    #[test]
    fn keystore_validation_blocks_system_and_debug_keystores() {
        let tmp = tempfile::tempdir().expect("tmp");
        let paths = LinuxPaths::sandbox(tmp.path());
        let debug_ks = tmp.path().join("debug.keystore");
        fs::write(&debug_ks, b"debug").expect("write");
        assert!(!validate_keystore_path(&debug_ks, &paths.state_dir));

        let release_ks = tmp.path().join("lockin-release.keystore");
        fs::write(&release_ks, b"release").expect("write");
        // Under /tmp, validate rejects FORBIDDEN_KEYSTORE_PREFIXES ("/tmp")!
        assert!(!validate_keystore_path(&release_ks, &paths.state_dir));
    }

    #[test]
    fn sandbox_engage_release_and_canary_detect_tamper() {
        let tmp = tempfile::tempdir().expect("tmp");
        let paths = LinuxPaths::sandbox(tmp.path());
        fs::create_dir_all(&paths.bin_dir).expect("bin");
        let fake_daemon = paths.bin_dir.join("lockind");
        fs::write(&fake_daemon, b"original-lockind").expect("write bin");

        engage_with_pacman(&paths, None, &[], true).expect("engage");
        assert!(paths.pacman_hook_file.exists());
        assert!(paths.overwrite_manifest_file.exists());
        assert_eq!(
            tick_canaries_with_pacman(&paths, true, true),
            Vec::<String>::new()
        );

        // Overwrite the binary and drop a systemd shadow file.
        fs::write(&fake_daemon, b"tampered-lockind").expect("tamper");
        fs::create_dir_all(&paths.systemd_etc_dir).expect("etc systemd");
        let shadow = paths.systemd_etc_dir.join("lockind.service");
        fs::write(&shadow, b"[Unit]\n").expect("shadow");

        let hits = tick_canaries_with_pacman(&paths, true, true);
        assert!(
            hits.iter().any(|h| h.contains("overwritten")),
            "expected overwrite hit, got {hits:?}"
        );
        assert!(
            hits.iter().any(|h| h.contains("shadow")),
            "expected shadow hit, got {hits:?}"
        );
        assert!(!shadow.exists(), "shadow unit should be removed");

        // Restore the binary, then verify altering the pacman hook content is detected
        // and restored cleanly without firing again on the next tick.
        fs::write(&fake_daemon, b"original-lockind").expect("restore bin");
        fs::write(&paths.pacman_hook_file, "tampered hook").expect("tamper hook");
        let hook_hits = tick_canaries_with_pacman(&paths, true, true);
        assert!(
            hook_hits
                .iter()
                .any(|h| h.contains("Pacman overwrite guard")),
            "expected pacman hook tamper hit, got {hook_hits:?}"
        );
        assert_eq!(
            fs::read_to_string(&paths.pacman_hook_file).expect("restored hook"),
            render_pacman_hook()
        );
        assert_eq!(
            tick_canaries_with_pacman(&paths, true, true),
            Vec::<String>::new()
        );

        release(&paths).expect("release");
        assert!(!paths.pacman_hook_file.exists());
        assert!(!paths.overwrite_manifest_file.exists());
    }

    #[test]
    fn non_pacman_distro_skips_pacman_hook() {
        let tmp = tempfile::tempdir().expect("tmp");
        let paths = LinuxPaths::sandbox(tmp.path());
        fs::create_dir_all(&paths.bin_dir).expect("bin");
        let fake_daemon = paths.bin_dir.join("lockind");
        fs::write(&fake_daemon, b"original-lockind").expect("write bin");

        engage_with_pacman(&paths, None, &[], false).expect("engage without pacman");
        assert!(!paths.pacman_hook_file.exists());
        assert!(paths.overwrite_manifest_file.exists());
        assert_eq!(
            tick_canaries_with_pacman(&paths, true, false),
            Vec::<String>::new()
        );
        release(&paths).expect("release");
        assert!(!paths.overwrite_manifest_file.exists());
    }
}
