//! Namida companion: audio-only settings pin, video-playback disable, and download sweep.
//!
//! The installed id is `lock-in.extension.com.msob7y.namida`. Older builds
//! looked for `lockin.builtin.namida` and never ran.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use lockin_proto::extension::v1::{InstalledExtension, NamidaDownloadGuard, NamidaInstall};
use prost::Message;
use serde_json::{Map, Value};

const NAMIDA_EXTENSION: &str = "lock-in.extension.com.msob7y.namida";
const NAMIDA_BUILTIN: &str = "lockin.builtin.namida";
const AUDIO_TEMP: &str = ".tempa_";
const VIDEO_TEMP: &str = ".tempv_";
const VIDEO_EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "3gp", "ts", "mpeg", "mpg",
];
const NAMIDA_SWEEP_ALLOW: &[&str] = &["Namida", "Download", "Downloads", "Music"];

/// What the installed Namida companion asked this desktop to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamidaJob {
    pub audio_only: bool,
    pub sweep_videos: bool,
    pub sweep_all: bool,
}

/// Reads the enabled Namida row. Empty config matches the phone: audio-only on,
/// video downloads removed.
#[must_use]
pub fn job_from_extensions(extensions: &[InstalledExtension]) -> Option<NamidaJob> {
    let row = extensions.iter().find(|row| {
        row.enabled
            && row.manifest.as_ref().is_some_and(|manifest| {
                manifest.id == NAMIDA_EXTENSION || manifest.id == NAMIDA_BUILTIN
            })
    })?;
    Some(job_from_config(&row.config))
}

fn job_from_config(bytes: &[u8]) -> NamidaJob {
    if bytes.is_empty() {
        return NamidaJob {
            audio_only: true,
            sweep_videos: true,
            sweep_all: false,
        };
    }
    let Ok(install) = NamidaInstall::decode(bytes) else {
        return NamidaJob {
            audio_only: true,
            sweep_videos: true,
            sweep_all: false,
        };
    };
    let (sweep_videos, sweep_all) = match NamidaDownloadGuard::try_from(install.download_guard) {
        Ok(NamidaDownloadGuard::BlockAll) => (false, true),
        Ok(NamidaDownloadGuard::AudioOnly) => (true, false),
        _ => (install.delete_video_downloads, false),
    };
    NamidaJob {
        audio_only: install.audio_only,
        sweep_videos,
        sweep_all,
    }
}

/// Applies `job` under `home`. Returns how many download files were removed.
pub fn enforce_namida(home: &Path, job: &NamidaJob) -> usize {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    enforce_namida_with(home, *job, now_ms, &mut send_sigterm)
}

fn enforce_namida_with(
    home: &Path,
    job: NamidaJob,
    now_ms: i64,
    terminate: &mut dyn FnMut(u32),
) -> usize {
    let mut restart_player = apply_youtube_audio_only(home, job.audio_only, now_ms);
    let pin_download_audio_only = job.sweep_videos || job.sweep_all;
    if apply_main_settings(home, job.audio_only, pin_download_audio_only, now_ms) {
        restart_player = true;
    }
    if restart_player {
        for pid in find_namida_player_pids(Path::new("/proc"), std::process::id()) {
            terminate(pid);
        }
    }
    if !job.sweep_videos && !job.sweep_all {
        return 0;
    }
    let mut removed = 0usize;
    for dir in namida_download_roots(home) {
        if !is_safe_sweep_root(&dir, home) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        removed += sweep_dir(&dir, job);
    }
    removed
}

/// Returns all safe Namida download roots under `home`, including any valid
/// `ytDownloadLocation` configured in Namida's YouTube settings JSON.
#[must_use]
pub(crate) fn namida_download_roots(home: &Path) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut roots = Vec::new();
    for settings in youtube_settings_files(home) {
        if let Some(configured) = read_yt_download_location(&settings, home)
            && seen.insert(configured.clone())
        {
            roots.push(configured);
        }
    }
    for candidate in [
        home.join("Namida/Downloads"),
        home.join(".local/share/namida/downloads"),
        home.join("Music/Namida"),
        home.join("Downloads/Namida"),
    ] {
        if seen.insert(candidate.clone()) {
            roots.push(candidate);
        }
    }
    roots
}

/// True when `path` is a Namida video download (`.tempv_*`, segments inside
/// `.tempv_*.parts/`, or a video container extension with optional `.part`/`.metadata`).
/// `.tempa_*` always returns `false` so audio temp files stay intact under audio-only.
#[must_use]
pub(crate) fn is_video_download_path(path: &Path) -> bool {
    let mut has_tempv = false;
    for comp in path.components() {
        let Component::Normal(os) = comp else {
            continue;
        };
        let s = os.to_string_lossy();
        if s.starts_with(AUDIO_TEMP) {
            return false;
        }
        if s.starts_with(VIDEO_TEMP) {
            has_tempv = true;
        }
    }
    if has_tempv {
        return true;
    }
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = file_name.to_ascii_lowercase();
    let base = lower
        .strip_suffix(".metadata")
        .or_else(|| lower.strip_suffix(".part"))
        .unwrap_or(&lower);
    let Some((_, ext)) = base.rsplit_once('.') else {
        return false;
    };
    VIDEO_EXTS.contains(&ext)
}

fn sweep_dir(root: &Path, job: NamidaJob) -> usize {
    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    collect_entries(root, &mut files, &mut subdirs);
    let mut removed = 0usize;
    for path in files {
        let rel = path.strip_prefix(root).unwrap_or(&path);
        let drop = job.sweep_all || (job.sweep_videos && is_video_download_path(rel));
        if drop && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    // Remove empty `.tempv_*` / `.parts` dirs deepest-first after dropping files.
    subdirs.sort_by_key(|dir| std::cmp::Reverse(dir.components().count()));
    for dir in subdirs {
        let rel = dir.strip_prefix(root).unwrap_or(&dir);
        let prune = job.sweep_all || (job.sweep_videos && is_video_download_path(rel));
        if prune {
            let _ = fs::remove_dir(&dir);
        }
    }
    removed
}

fn collect_entries(dir: &Path, files: &mut Vec<PathBuf>, subdirs: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            files.push(path);
        } else if meta.is_dir() {
            subdirs.push(path.clone());
            collect_entries(&path, files, subdirs);
        }
    }
}

fn read_yt_download_location(settings: &Path, home: &Path) -> Option<PathBuf> {
    let raw = read_settings(settings).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let text = value.get("ytDownloadLocation")?.as_str()?.trim();
    let normalized = normalize_absolute(text)?;
    if !is_safe_sweep_root(&normalized, home) {
        return None;
    }
    Some(normalized)
}

fn normalize_absolute(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() || raw.contains('\0') || !raw.starts_with('/') {
        return None;
    }
    let mut out = PathBuf::from("/");
    for seg in raw.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if !out.pop() {
                    return None;
                }
            }
            other => out.push(other),
        }
    }
    Some(out)
}

/// True when `path` is a Namida/download folder Lock-In may sweep as root.
///
/// User-writable `ytDownloadLocation` values under `~/Documents`, `~/DCIM`, or
/// an arbitrary home subdirectory are rejected. Allowed prefixes match the
/// Android companion: `Namida`, `Download`, `Downloads`, `Music`, plus the
/// Linux Namida data dir `~/.local/share/namida`.
#[must_use]
pub(crate) fn is_safe_sweep_root(path: &Path, home: &Path) -> bool {
    if path == Path::new("/") || path == home {
        return false;
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return false;
    }
    if !crate::safe_fs::no_symlink_components(home, path) {
        return false;
    }
    if !crate::safe_fs::confined_under_home(path, home) {
        return false;
    }
    namida_sweep_allowlisted(path, home)
}

fn namida_sweep_allowlisted(path: &Path, home: &Path) -> bool {
    let checked = crate::safe_fs::canonicalize_if_exists(path);
    let home_canon = crate::safe_fs::canonicalize_if_exists(home);
    if checked == home_canon || !checked.starts_with(&home_canon) {
        return false;
    }
    if path_is_under(&checked, &home_canon.join(".local/share/namida")) {
        return true;
    }
    NAMIDA_SWEEP_ALLOW
        .iter()
        .any(|name| path_is_under(&checked, &home_canon.join(name)))
}

fn path_is_under(path: &Path, root: &Path) -> bool {
    path == root || path.starts_with(root)
}

fn youtube_settings_files(home: &Path) -> [PathBuf; 3] {
    [
        home.join(".namida/namida_settings_youtube.json"),
        home.join(".local/share/namida/namida_settings_youtube.json"),
        home.join(".local/share/com.msob7y.namida/files/namida_settings_youtube.json"),
    ]
}

fn main_settings_files(home: &Path) -> [PathBuf; 3] {
    [
        home.join(".namida/namida_settings.json"),
        home.join(".local/share/namida/namida_settings.json"),
        home.join(".local/share/com.msob7y.namida/files/namida_settings.json"),
    ]
}

fn marker_path(settings: &Path, suffix: &str) -> PathBuf {
    let mut name = settings
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("namida_settings.json")
        .to_owned();
    name.push_str(suffix);
    settings.with_file_name(name)
}

fn stamp_modified(object: &mut Map<String, Value>, key: &str, now_ms: i64) {
    let v2 = object
        .get("_v")
        .and_then(Value::as_i64)
        .is_some_and(|v| v >= 2);
    if !v2 && !object.contains_key("_m") {
        return;
    }
    let entry = object
        .entry("_m".to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(map) = entry {
        map.insert(key.to_owned(), Value::Number(now_ms.into()));
    }
}

/// Pins existing Namida YouTube settings files. Does not create one Namida will never read.
/// A marker beside the file is the only reason a later off switch clears the flags.
/// Returns `true` when any settings file was modified and the running player should restart.
fn apply_youtube_audio_only(home: &Path, audio_only: bool, now_ms: i64) -> bool {
    let mut changed_any = false;
    for path in youtube_settings_files(home) {
        let marker = marker_path(&path, ".lockin-audio-only");
        if audio_only {
            if !path.is_file() {
                continue;
            }
            match pin_youtube_settings(&path, home, now_ms) {
                PinOutcome::Changed => {
                    let _ = crate::safe_fs::atomic_write_user(&marker, home, b"1");
                    changed_any = true;
                }
                PinOutcome::AlreadyPinned => {
                    if !marker.is_file() {
                        let _ = crate::safe_fs::atomic_write_user(&marker, home, b"1");
                    }
                }
                PinOutcome::Skipped => {}
            }
        } else if marker.is_file() {
            if unpin_youtube_settings(&path, home, now_ms) {
                changed_any = true;
            }
            let _ = fs::remove_file(&marker);
        }
    }
    changed_any
}

/// Pins or releases `enableVideoPlayback` and `downloadAudioOnly` in `namida_settings.json`.
/// Returns `true` when any settings file was modified and the running player should restart.
fn apply_main_settings(
    home: &Path,
    disable_video_playback: bool,
    pin_download_audio_only: bool,
    now_ms: i64,
) -> bool {
    let mut changed_any = false;
    for path in main_settings_files(home) {
        if !path.is_file() {
            continue;
        }
        let Ok(raw) = read_settings(&path) else {
            continue;
        };
        let Ok(mut value) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(object) = value.as_object_mut() else {
            continue;
        };
        let video_marker = marker_path(&path, ".lockin-video-playback");
        let download_marker = marker_path(&path, ".lockin-download-audio-only");
        let mut changed = false;

        if disable_video_playback {
            let currently_enabled = object
                .get("enableVideoPlayback")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if currently_enabled || !object.contains_key("enableVideoPlayback") {
                object.insert("enableVideoPlayback".to_owned(), Value::Bool(false));
                stamp_modified(object, "enableVideoPlayback", now_ms);
                changed = true;
                let _ = crate::safe_fs::atomic_write_user(&video_marker, home, b"1");
            }
        } else if video_marker.is_file() {
            let currently_enabled = object
                .get("enableVideoPlayback")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if !currently_enabled {
                object.insert("enableVideoPlayback".to_owned(), Value::Bool(true));
                stamp_modified(object, "enableVideoPlayback", now_ms);
                changed = true;
            }
            let _ = fs::remove_file(&video_marker);
        }

        if pin_download_audio_only {
            let currently_audio_only = object
                .get("downloadAudioOnly")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !currently_audio_only {
                object.insert("downloadAudioOnly".to_owned(), Value::Bool(true));
                stamp_modified(object, "downloadAudioOnly", now_ms);
                changed = true;
                let _ = crate::safe_fs::atomic_write_user(&download_marker, home, b"1");
            }
        } else if download_marker.is_file() {
            let currently_audio_only = object
                .get("downloadAudioOnly")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if currently_audio_only {
                object.insert("downloadAudioOnly".to_owned(), Value::Bool(false));
                stamp_modified(object, "downloadAudioOnly", now_ms);
                changed = true;
            }
            let _ = fs::remove_file(&download_marker);
        }

        if changed && write_json(&path, home, &value) {
            changed_any = true;
        }
    }
    changed_any
}

enum PinOutcome {
    Changed,
    AlreadyPinned,
    Skipped,
}

fn pin_youtube_settings(path: &Path, home: &Path, now_ms: i64) -> PinOutcome {
    let Ok(raw) = read_settings(path) else {
        return PinOutcome::Skipped;
    };
    let Ok(mut value) = serde_json::from_str::<Value>(&raw) else {
        return PinOutcome::Skipped;
    };
    let Some(object) = value.as_object_mut() else {
        return PinOutcome::Skipped;
    };
    let audio_ok = object
        .get("isAudioOnlyMode")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let remember_ok = object
        .get("rememberAudioOnly")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if audio_ok && remember_ok {
        return PinOutcome::AlreadyPinned;
    }
    object.insert("isAudioOnlyMode".to_owned(), Value::Bool(true));
    object.insert("rememberAudioOnly".to_owned(), Value::Bool(true));
    stamp_modified(object, "isAudioOnlyMode", now_ms);
    stamp_modified(object, "rememberAudioOnly", now_ms);
    if write_json(path, home, &value) {
        PinOutcome::Changed
    } else {
        PinOutcome::Skipped
    }
}

fn unpin_youtube_settings(path: &Path, home: &Path, now_ms: i64) -> bool {
    let Ok(raw) = read_settings(path) else {
        return false;
    };
    let Ok(mut value) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    let Some(object) = value.as_object_mut() else {
        return false;
    };
    let audio_on = object
        .get("isAudioOnlyMode")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let remember_on = object
        .get("rememberAudioOnly")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !audio_on && !remember_on {
        return false;
    }
    object.insert("isAudioOnlyMode".to_owned(), Value::Bool(false));
    object.insert("rememberAudioOnly".to_owned(), Value::Bool(false));
    stamp_modified(object, "isAudioOnlyMode", now_ms);
    stamp_modified(object, "rememberAudioOnly", now_ms);
    write_json(path, home, &value)
}

fn read_settings(path: &Path) -> std::io::Result<String> {
    let bytes = crate::safe_fs::read_nofollow(path, 1024 * 1024)?;
    String::from_utf8(bytes)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
}

fn write_json(path: &Path, home: &Path, value: &Value) -> bool {
    let Ok(text) = serde_json::to_string_pretty(value) else {
        return false;
    };
    crate::safe_fs::atomic_write_user(path, home, format!("{text}\n").as_bytes()).is_ok()
}

fn is_namida_player(exe_name: &str, cmdline: &str) -> bool {
    if exe_name == "namida" {
        return true;
    }
    let argv0 = cmdline.split('\0').next().unwrap_or("").trim();
    if argv0.is_empty() {
        return false;
    }
    argv0.rsplit('/').next() == Some("namida")
}

fn find_namida_player_pids(proc_root: &Path, self_pid: u32) -> Vec<u32> {
    let mut pids = Vec::new();
    let Ok(entries) = fs::read_dir(proc_root) else {
        return pids;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Ok(pid) = name.to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid <= 1 || pid == self_pid {
            continue;
        }
        let dir = entry.path();
        let exe_name = fs::read_link(dir.join("exe"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .map(|n| n.strip_suffix(" (deleted)").unwrap_or(&n).to_owned())
            .unwrap_or_default();
        let cmdline = fs::read(dir.join("cmdline"))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        if is_namida_player(&exe_name, &cmdline) {
            pids.push(pid);
        }
    }
    pids
}

fn send_sigterm(pid: u32) {
    let _ = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::extension::v1::ExtensionManifest;

    fn row(id: &str, config: Vec<u8>, enabled: bool) -> InstalledExtension {
        InstalledExtension {
            manifest: Some(ExtensionManifest {
                id: id.to_owned(),
                ..ExtensionManifest::default()
            }),
            enabled,
            config,
            ..InstalledExtension::default()
        }
    }

    #[test]
    fn reads_the_installed_extension_id() {
        let config = NamidaInstall {
            app_id: "com.msob7y.namida".to_owned(),
            audio_only: false,
            delete_video_downloads: false,
            download_guard: i32::from(NamidaDownloadGuard::BlockAll),
        }
        .encode_to_vec();
        let job = job_from_extensions(&[row(NAMIDA_EXTENSION, config, true)]).expect("job");
        assert!(!job.audio_only);
        assert!(job.sweep_all);
        assert!(!job.sweep_videos);
    }

    #[test]
    fn skips_a_disabled_row() {
        let config = NamidaInstall {
            audio_only: true,
            ..NamidaInstall::default()
        }
        .encode_to_vec();
        assert!(job_from_extensions(&[row(NAMIDA_EXTENSION, config, false)]).is_none());
    }

    #[test]
    fn empty_config_matches_the_phone_default() {
        let job = job_from_extensions(&[row(NAMIDA_BUILTIN, Vec::new(), true)]).expect("job");
        assert!(job.audio_only);
        assert!(job.sweep_videos);
    }

    #[test]
    fn pins_dot_namida_youtube_and_main_settings_and_releases_them() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let dir = home.join(".namida");
        fs::create_dir_all(&dir).unwrap();
        let yt = dir.join("namida_settings_youtube.json");
        let main = dir.join("namida_settings.json");
        fs::write(&yt, r#"{"_v":2,"ytDownloadLocation":"/tmp/n"}"#).unwrap();
        fs::write(
            &main,
            r#"{"_v":2,"enableVideoPlayback":true,"downloadAudioOnly":false,"pitchBlack":true}"#,
        )
        .unwrap();

        let on = NamidaJob {
            audio_only: true,
            sweep_videos: true,
            sweep_all: false,
        };
        let mut killed = Vec::new();
        assert_eq!(
            enforce_namida_with(home, on, 1234, &mut |p| killed.push(p)),
            0
        );

        let pinned_yt: Value = serde_json::from_str(&fs::read_to_string(&yt).unwrap()).unwrap();
        assert_eq!(pinned_yt["isAudioOnlyMode"], true);
        assert_eq!(pinned_yt["rememberAudioOnly"], true);
        assert_eq!(pinned_yt["ytDownloadLocation"], "/tmp/n");
        assert_eq!(pinned_yt["_m"]["isAudioOnlyMode"], 1234);
        assert_eq!(pinned_yt["_m"]["rememberAudioOnly"], 1234);
        assert!(marker_path(&yt, ".lockin-audio-only").is_file());

        let pinned_main: Value = serde_json::from_str(&fs::read_to_string(&main).unwrap()).unwrap();
        assert_eq!(pinned_main["enableVideoPlayback"], false);
        assert_eq!(pinned_main["downloadAudioOnly"], true);
        assert_eq!(pinned_main["pitchBlack"], true);
        assert_eq!(pinned_main["_m"]["enableVideoPlayback"], 1234);
        assert_eq!(pinned_main["_m"]["downloadAudioOnly"], 1234);
        assert!(marker_path(&main, ".lockin-video-playback").is_file());
        assert!(marker_path(&main, ".lockin-download-audio-only").is_file());

        let off = NamidaJob {
            audio_only: false,
            sweep_videos: false,
            sweep_all: false,
        };
        enforce_namida_with(home, off, 5678, &mut |p| killed.push(p));

        let released_yt: Value = serde_json::from_str(&fs::read_to_string(&yt).unwrap()).unwrap();
        assert_eq!(released_yt["isAudioOnlyMode"], false);
        assert_eq!(released_yt["rememberAudioOnly"], false);
        assert!(!marker_path(&yt, ".lockin-audio-only").is_file());

        let released_main: Value =
            serde_json::from_str(&fs::read_to_string(&main).unwrap()).unwrap();
        assert_eq!(released_main["enableVideoPlayback"], true);
        assert_eq!(released_main["downloadAudioOnly"], false);
        assert_eq!(released_main["pitchBlack"], true);
        assert!(!marker_path(&main, ".lockin-video-playback").is_file());
        assert!(!marker_path(&main, ".lockin-download-audio-only").is_file());
    }

    #[test]
    fn off_does_not_create_or_clear_a_file_lock_in_did_not_pin() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let dir = home.join(".local/share/namida");
        fs::create_dir_all(&dir).unwrap();
        let settings = dir.join("namida_settings_youtube.json");
        let original = r#"{"isAudioOnlyMode":true,"rememberAudioOnly":true}"#;
        fs::write(&settings, original).unwrap();
        let main = dir.join("namida_settings.json");
        let original_main = r#"{"enableVideoPlayback":false}"#;
        fs::write(&main, original_main).unwrap();

        let off = NamidaJob {
            audio_only: false,
            sweep_videos: false,
            sweep_all: false,
        };
        enforce_namida_with(home, off, 100, &mut |_| {});
        assert_eq!(fs::read_to_string(&settings).unwrap(), original);
        assert_eq!(fs::read_to_string(&main).unwrap(), original_main);

        let missing =
            home.join(".local/share/com.msob7y.namida/files/namida_settings_youtube.json");
        let on = NamidaJob {
            audio_only: true,
            ..off
        };
        enforce_namida_with(home, on, 200, &mut |_| {});
        assert!(!missing.exists());
    }

    #[test]
    fn corrupt_json_is_not_overwritten() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let dir = home.join(".namida");
        fs::create_dir_all(&dir).unwrap();
        let yt = dir.join("namida_settings_youtube.json");
        fs::write(&yt, "{not-json").unwrap();
        let on = NamidaJob {
            audio_only: true,
            sweep_videos: false,
            sweep_all: false,
        };
        enforce_namida_with(home, on, 100, &mut |_| {});
        assert_eq!(fs::read_to_string(&yt).unwrap(), "{not-json");
    }

    #[test]
    fn sweeps_default_and_custom_namida_download_roots_and_respects_temp_prefixes() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let default_dl = home.join("Namida/Downloads");
        let parts = default_dl.join(".tempv_405900165_331716945.mp4.parts");
        fs::create_dir_all(&parts).unwrap();
        let video_temp = default_dl.join(".tempv_405900165_331716945.mp4");
        let tempv_part = parts.join("0");
        let audio_temp = default_dl.join(".tempa_111_222.mp4");
        let audio_file = default_dl.join("song.m4a");
        let video_file = default_dl.join("clip.mp4.part");
        for f in [
            &video_temp,
            &tempv_part,
            &audio_temp,
            &audio_file,
            &video_file,
        ] {
            fs::write(f, b"data").unwrap();
        }

        let custom_dl = home.join("Downloads/CustomYT");
        fs::create_dir_all(&custom_dl).unwrap();
        let custom_video = custom_dl.join("movie.webm");
        fs::write(&custom_video, b"vid").unwrap();
        let yt_dir = home.join(".namida");
        fs::create_dir_all(&yt_dir).unwrap();
        fs::write(
            yt_dir.join("namida_settings_youtube.json"),
            serde_json::json!({ "ytDownloadLocation": custom_dl.to_string_lossy() }).to_string(),
        )
        .unwrap();

        let audio_only = NamidaJob {
            audio_only: true,
            sweep_videos: true,
            sweep_all: false,
        };
        let removed = enforce_namida_with(home, audio_only, 100, &mut |_| {});
        assert_eq!(removed, 4);
        assert!(!video_temp.exists());
        assert!(!tempv_part.exists());
        assert!(!parts.exists());
        assert!(!video_file.exists());
        assert!(!custom_video.exists());
        assert!(audio_temp.exists());
        assert!(audio_file.exists());

        let block_all = NamidaJob {
            audio_only: false,
            sweep_videos: false,
            sweep_all: true,
        };
        let removed_all = enforce_namida_with(home, block_all, 200, &mut |_| {});
        assert_eq!(removed_all, 2);
        assert!(!audio_temp.exists());
        assert!(!audio_file.exists());
    }

    #[test]
    fn rejects_namida_sweep_roots_outside_download_allowlist() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let documents = home.join("Documents");
        let custom = home.join("CustomYT");
        fs::create_dir_all(&documents).unwrap();
        fs::create_dir_all(&custom).unwrap();
        let secret = documents.join("notes.mp4");
        let custom_video = custom.join("movie.webm");
        fs::write(&secret, b"keep").unwrap();
        fs::write(&custom_video, b"keep").unwrap();
        let yt_dir = home.join(".namida");
        fs::create_dir_all(&yt_dir).unwrap();
        fs::write(
            yt_dir.join("namida_settings_youtube.json"),
            serde_json::json!({ "ytDownloadLocation": documents.to_string_lossy() }).to_string(),
        )
        .unwrap();

        let audio_only = NamidaJob {
            audio_only: true,
            sweep_videos: true,
            sweep_all: false,
        };
        let removed = enforce_namida_with(home, audio_only, 100, &mut |_| {});
        assert_eq!(removed, 0);
        assert!(secret.exists());
        assert!(custom_video.exists());
        assert!(!is_safe_sweep_root(&documents, home));
        assert!(!is_safe_sweep_root(&custom, home));
        assert!(is_safe_sweep_root(&home.join("Downloads/CustomYT"), home));
        assert!(is_safe_sweep_root(
            &home.join(".local/share/namida/downloads"),
            home
        ));
    }

    #[test]
    fn signals_only_namida_player_not_sync() {
        let temp = tempfile::tempdir().unwrap();
        let proc_root = temp.path();

        let player = proc_root.join("4201");
        fs::create_dir_all(&player).unwrap();
        fs::write(player.join("cmdline"), b"/opt/namida/namida\0--foo").unwrap();

        let sync = proc_root.join("4202");
        fs::create_dir_all(&sync).unwrap();
        fs::write(sync.join("cmdline"), b"/usr/bin/namida-sync\0").unwrap();

        let pids = find_namida_player_pids(proc_root, 9999);
        assert_eq!(pids, vec![4201]);
    }
}
