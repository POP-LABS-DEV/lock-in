//! Linux `~/Downloads` and `~/Namida/Downloads` watcher and quarantine queue (`DownloadProtectionConfig`).

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use lockin_proto::builtin::v1::{
    DownloadProtectionConfig, DownloadQueueItem, DownloadQueueSnapshot,
};
use prost::Message;

use crate::companions::namida::{is_video_download_path, namida_download_roots};

const NAMIDA_PACKAGE: &str = "com.msob7y.namida";
const QUARANTINE_MAX_BYTES: u64 = 128 * 1024 * 1024;
const QUARANTINE_MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const QUARANTINE_MAX_FILES: usize = 100;
const QUARANTINE_EMERGENCY_BYTES: u64 = 512 * 1024 * 1024;
const MEDIA_EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "avi", "mov", "m4v", "jpg", "jpeg", "png", "gif", "webp", "torrent",
    "apk", "appimage",
];

#[derive(Clone, Default)]
pub struct DownloadGuard {
    inner: Arc<Mutex<DownloadGuardInner>>,
}

#[derive(Default)]
struct DownloadGuardInner {
    downloads_dir: PathBuf,
    quarantine_dir: PathBuf,
    cleared_ids: HashSet<String>,
    items: Vec<DownloadQueueItem>,
}

impl DownloadGuard {
    #[must_use]
    pub fn new(downloads_dir: PathBuf, state_dir: &Path) -> Self {
        Self {
            inner: Arc::new(Mutex::new(DownloadGuardInner {
                downloads_dir,
                quarantine_dir: state_dir.join("quarantine"),
                cleared_ids: HashSet::new(),
                items: Vec::new(),
            })),
        }
    }

    /// Scans `~/Downloads` and Namida download roots against `cfg` and refreshes the queue.
    /// When `cfg` is `Some`, disallowed Namida video/tempv downloads are moved straight to
    /// daemon-private quarantine so they cannot be opened later.
    pub fn refresh(&self, cfg: Option<&DownloadProtectionConfig>) {
        let max_files = cfg
            .map(|c| c.library_scan_max_files)
            .filter(|n| *n > 0)
            .unwrap_or(200);
        let max_count = usize::try_from(max_files).unwrap_or(200);
        let detect_youtube = cfg.is_none_or(|c| c.detect_youtube_media);
        let mime_watch = cfg.map(|c| c.mime_watch.as_slice()).unwrap_or(&[]);
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut found = Vec::new();
        let mut seen_paths = HashSet::new();
        let downloads_dir = guard.downloads_dir.clone();
        let quarantine_dir = guard.quarantine_dir.clone();
        enforce_quarantine_budget(
            &quarantine_dir,
            0,
            QUARANTINE_MAX_BYTES,
            QUARANTINE_MAX_FILES,
            QUARANTINE_EMERGENCY_BYTES,
        );

        let home_for_scan = infer_home(&downloads_dir).map(Path::to_path_buf);
        if let Some(home) = home_for_scan.as_deref()
            && root_is_safe_dir(&downloads_dir, Some(home))
            && let Ok(entries) = fs::read_dir(&downloads_dir)
        {
            for entry in entries.flatten().take(max_count) {
                let path = entry.path();
                if !regular_nofollow(&path) || !seen_paths.insert(path.clone()) {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_owned();
                let id = format!("dl:{name}");
                if guard.cleared_ids.contains(&id) {
                    continue;
                }
                let is_youtube = detect_youtube
                    && name.contains('[')
                    && name.contains(']')
                    && matches!(ext.as_str(), "mp4" | "mkv" | "webm");
                let risky = MEDIA_EXTS.contains(&ext.as_str()) || is_youtube;
                if !risky {
                    continue;
                }
                let mime = guess_mime(&ext);
                if !mime_watched(mime, mime_watch) {
                    continue;
                }
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
                let mut tags = vec![ext];
                if is_youtube {
                    tags.push("youtube_media".to_owned());
                }
                found.push(DownloadQueueItem {
                    id,
                    path: path.to_string_lossy().into_owned(),
                    display_name: name,
                    mime: mime.to_owned(),
                    source_package: "linux.downloads".to_owned(),
                    tags,
                    observed_at_unix_ms: modified,
                    risky: true,
                });
            }
        }

        if let Some(home) = infer_home(&downloads_dir) {
            let mut namida_files = Vec::new();
            for root in namida_download_roots(home) {
                if !root_is_safe_dir(&root, Some(home)) || root == downloads_dir {
                    continue;
                }
                collect_regular_files(&root, &mut namida_files, max_count);
                for path in namida_files.drain(..) {
                    if !seen_paths.insert(path.clone()) {
                        continue;
                    }
                    let rel = path.strip_prefix(&root).unwrap_or(&path);
                    let is_video = is_video_download_path(rel);
                    if cfg.is_some() && is_video && detect_youtube {
                        let _ = move_to_quarantine(&path, &quarantine_dir);
                        continue;
                    }
                    if !is_video {
                        continue;
                    }
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_owned();
                    let id = format!("namida:{}", path.to_string_lossy());
                    if guard.cleared_ids.contains(&id) {
                        continue;
                    }
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(str::to_ascii_lowercase)
                        .unwrap_or_default();
                    let modified = fs::metadata(&path)
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
                    let mut tags = vec!["source_namida".to_owned(), "video".to_owned()];
                    if detect_youtube {
                        tags.push("youtube_media".to_owned());
                    }
                    found.push(DownloadQueueItem {
                        id,
                        path: path.to_string_lossy().into_owned(),
                        display_name: name,
                        mime: guess_mime(&ext).to_owned(),
                        source_package: NAMIDA_PACKAGE.to_owned(),
                        tags,
                        observed_at_unix_ms: modified,
                        risky: true,
                    });
                }
            }
        }

        guard.items = found;
    }

    #[must_use]
    pub fn snapshot_bytes(&self) -> Vec<u8> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        DownloadQueueSnapshot {
            items: guard.items.clone(),
            watcher_ok: guard.downloads_dir.exists(),
            shizuku_up: false,
            fault: String::new(),
        }
        .encode_to_vec()
    }

    pub fn clear_item(&self, id: &str) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.cleared_ids.insert(id.to_owned());
        guard.items.retain(|i| i.id != id);
    }

    /// Moves a flagged download into root/daemon-private quarantine.
    ///
    /// # Errors
    /// Returns an IO error if the file cannot be moved.
    pub fn quarantine_item(&self, id: &str) -> io::Result<()> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(pos) = guard.items.iter().position(|i| i.id == id) else {
            return Ok(());
        };
        let src = PathBuf::from(&guard.items[pos].path);
        let Some(home) = infer_home(&guard.downloads_dir) else {
            return Ok(());
        };
        if !quarantine_src_allowed(&src, &guard.downloads_dir, home) {
            return Ok(());
        }
        guard.items.remove(pos);
        guard.cleared_ids.insert(id.to_owned());
        move_to_quarantine(&src, &guard.quarantine_dir)?;
        Ok(())
    }
}

fn infer_home(downloads_dir: &Path) -> Option<&Path> {
    let name = downloads_dir.file_name().and_then(|n| n.to_str())?;
    if name.eq_ignore_ascii_case("Downloads") {
        downloads_dir.parent()
    } else {
        None
    }
}

fn collect_regular_files(dir: &Path, out: &mut Vec<PathBuf>, cap: usize) {
    if out.len() >= cap {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= cap {
            return;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            out.push(path);
        } else if meta.is_dir() {
            collect_regular_files(&path, out, cap);
        }
    }
}

fn move_to_quarantine(src: &Path, quarantine_dir: &Path) -> io::Result<Option<PathBuf>> {
    move_to_quarantine_with_limits(
        src,
        quarantine_dir,
        QUARANTINE_MAX_BYTES,
        QUARANTINE_MAX_FILE_BYTES,
        QUARANTINE_MAX_FILES,
        QUARANTINE_EMERGENCY_BYTES,
    )
}

fn move_to_quarantine_with_limits(
    src: &Path,
    quarantine_dir: &Path,
    max_total_bytes: u64,
    max_file_bytes: u64,
    max_files: usize,
    emergency_bytes: u64,
) -> io::Result<Option<PathBuf>> {
    let Ok(src_file) = crate::safe_fs::open_nofollow(src, true, false) else {
        return Ok(None);
    };
    let Ok(meta) = src_file.metadata() else {
        return Ok(None);
    };
    if !meta.file_type().is_file() {
        return Ok(None);
    }
    let file_size = meta.len();
    if file_size > max_file_bytes {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("file exceeds quarantine limit ({file_size} > {max_file_bytes})"),
        ));
    }
    fs::create_dir_all(quarantine_dir)?;
    let (remaining_bytes, remaining_files) = enforce_quarantine_budget(
        quarantine_dir,
        file_size,
        max_total_bytes,
        max_files,
        emergency_bytes,
    );
    if remaining_bytes.saturating_add(file_size) > max_total_bytes
        || remaining_files.saturating_add(1) > max_files
    {
        return Err(io::Error::other("quarantine budget exhausted"));
    }
    let file_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("file");
    let mut dst = quarantine_dir.join(file_name);
    if dst.exists() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        dst = quarantine_dir.join(format!("{stamp}-{file_name}"));
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tmp = quarantine_dir.join(format!(".quarantine-{stamp}.tmp"));
    if let Err(err) = crate::safe_fs::copy_opened_and_unlink(src_file, src, &tmp, max_file_bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, &dst) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(Some(dst))
}

fn regular_nofollow(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

fn root_is_safe_dir(root: &Path, home: Option<&Path>) -> bool {
    let Ok(meta) = fs::symlink_metadata(root) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return false;
    }
    match home {
        Some(home) => {
            crate::safe_fs::no_symlink_components(home, root)
                && crate::safe_fs::confined_under_home(root, home)
                && (root.starts_with(home.join("Downloads"))
                    || crate::companions::namida::is_safe_sweep_root(root, home))
        }
        None => true,
    }
}

fn quarantine_src_allowed(src: &Path, downloads_dir: &Path, home: &Path) -> bool {
    if src.exists() && !crate::safe_fs::no_symlink_components(home, src) {
        return false;
    }
    if !crate::safe_fs::confined_under_home(src, home) {
        return false;
    }
    if src.starts_with(downloads_dir) {
        return true;
    }
    namida_download_roots(home).into_iter().any(|root| {
        src.starts_with(&root) && crate::companions::namida::is_safe_sweep_root(&root, home)
    })
}

fn enforce_quarantine_budget(
    quarantine_dir: &Path,
    incoming_bytes: u64,
    max_total_bytes: u64,
    max_files: usize,
    emergency_bytes: u64,
) -> (u64, usize) {
    let Ok(entries) = fs::read_dir(quarantine_dir) else {
        return (0, 0);
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let is_tmp = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".tmp"));
        if is_tmp {
            let _ = fs::remove_file(&path);
            continue;
        }
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        files.push((path, meta.len(), modified));
    }
    let mut total_bytes: u64 = files.iter().map(|(_, len, _)| *len).sum();
    if total_bytes >= emergency_bytes {
        for (path, _, _) in &files {
            let _ = fs::remove_file(path);
        }
        return (0, 0);
    }
    let target_bytes = max_total_bytes.saturating_sub(incoming_bytes);
    let target_files = if incoming_bytes > 0 {
        max_files.saturating_sub(1)
    } else {
        max_files
    };
    if total_bytes > target_bytes || files.len() > target_files {
        files.sort_by_key(|(p, _, m)| (*m, p.clone()));
        let mut remaining_files = files.len();
        for (path, len, _) in files {
            if total_bytes <= target_bytes && remaining_files <= target_files {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total_bytes = total_bytes.saturating_sub(len);
                remaining_files = remaining_files.saturating_sub(1);
            }
        }
        return (total_bytes, remaining_files);
    }
    (total_bytes, files.len())
}

fn mime_watched(mime: &str, watch: &[String]) -> bool {
    if watch.is_empty() {
        return true;
    }
    let lower = mime.to_ascii_lowercase();
    for pattern in watch {
        let p = pattern.to_ascii_lowercase();
        if let Some(prefix) = p.strip_suffix("/*") {
            if lower.starts_with(&format!("{prefix}/")) {
                return true;
            }
        } else if lower == p {
            return true;
        }
    }
    false
}

fn guess_mime(ext: &str) -> &'static str {
    match ext {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "torrent" => "application/x-bittorrent",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_protection_quarantines_namida_video_and_keeps_audio() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let downloads_dir = home.join("Downloads");
        let namida_dl = home.join("Namida/Downloads");
        let state_dir = home.join("state");
        fs::create_dir_all(&downloads_dir).unwrap();
        fs::create_dir_all(&namida_dl).unwrap();

        let video = namida_dl.join("talk.mp4");
        let tempv = namida_dl.join(".tempv_123_456.mp4");
        let audio = namida_dl.join("track.m4a");
        let user_file = downloads_dir.join("notes.pdf");
        fs::write(&video, b"video").unwrap();
        fs::write(&tempv, b"partial").unwrap();
        fs::write(&audio, b"audio").unwrap();
        fs::write(&user_file, b"pdf").unwrap();

        let guard = DownloadGuard::new(downloads_dir, &state_dir);
        let cfg = DownloadProtectionConfig {
            detect_youtube_media: true,
            ..DownloadProtectionConfig::default()
        };
        guard.refresh(Some(&cfg));

        assert!(!video.exists(), "namida video should be quarantined");
        assert!(!tempv.exists(), "namida tempv should be quarantined");
        assert!(audio.exists(), "namida audio should remain");
        assert!(user_file.exists(), "non-namida pdf should remain");
        assert!(state_dir.join("quarantine/talk.mp4").is_file());
        assert!(state_dir.join("quarantine/.tempv_123_456.mp4").is_file());
    }

    #[test]
    fn download_protection_respects_mime_watch_for_downloads() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let downloads_dir = home.join("Downloads");
        let state_dir = home.join("state");
        fs::create_dir_all(&downloads_dir).unwrap();
        fs::write(downloads_dir.join("clip.mp4"), b"v").unwrap();
        fs::write(downloads_dir.join("pic.png"), b"i").unwrap();

        let guard = DownloadGuard::new(downloads_dir, &state_dir);
        let cfg = DownloadProtectionConfig {
            mime_watch: vec!["image/*".to_owned()],
            detect_youtube_media: false,
            ..DownloadProtectionConfig::default()
        };
        guard.refresh(Some(&cfg));
        let snap = DownloadQueueSnapshot::decode(guard.snapshot_bytes().as_slice()).unwrap();
        assert_eq!(snap.items.len(), 1);
        assert_eq!(snap.items[0].display_name, "pic.png");
    }

    #[test]
    fn quarantine_refuses_oversized_file_and_enforces_budget() {
        let temp = tempfile::tempdir().unwrap();
        let src_dir = temp.path().join("src");
        let q_dir = temp.path().join("quarantine");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&q_dir).unwrap();

        let big = src_dir.join("huge.mp4");
        fs::write(&big, vec![1u8; 500]).unwrap();
        let err = move_to_quarantine_with_limits(&big, &q_dir, 1000, 200, 10, 5000);
        assert!(err.is_err(), "oversized file must be rejected");
        assert!(big.exists(), "rejected source file should remain untouched");

        let f1 = src_dir.join("a.mp4");
        let f2 = src_dir.join("b.mp4");
        let f3 = src_dir.join("c.mp4");
        fs::write(&f1, vec![2u8; 150]).unwrap();
        fs::write(&f2, vec![3u8; 150]).unwrap();
        fs::write(&f3, vec![4u8; 150]).unwrap();

        move_to_quarantine_with_limits(&f1, &q_dir, 320, 200, 10, 5000).unwrap();
        move_to_quarantine_with_limits(&f2, &q_dir, 320, 200, 10, 5000).unwrap();
        move_to_quarantine_with_limits(&f3, &q_dir, 320, 200, 10, 5000).unwrap();

        let total: u64 = fs::read_dir(&q_dir)
            .unwrap()
            .flatten()
            .filter_map(|e| e.metadata().ok().map(|m| m.len()))
            .sum();
        assert!(total <= 320, "quarantine total {total} must stay <= 320");
    }

    #[test]
    fn emergency_budget_purges_bloated_quarantine_and_tmp_files() {
        let temp = tempfile::tempdir().unwrap();
        let q_dir = temp.path().join("quarantine");
        fs::create_dir_all(&q_dir).unwrap();
        fs::write(q_dir.join("a.mp4"), vec![1u8; 400]).unwrap();
        fs::write(q_dir.join("b.mp4"), vec![2u8; 400]).unwrap();
        fs::write(q_dir.join(".quarantine-1.tmp"), vec![3u8; 100]).unwrap();

        let (rem_bytes, rem_files) = enforce_quarantine_budget(&q_dir, 0, 500, 10, 700);
        assert_eq!(rem_bytes, 0);
        assert_eq!(rem_files, 0);
        assert_eq!(fs::read_dir(&q_dir).unwrap().count(), 0);
    }
}
