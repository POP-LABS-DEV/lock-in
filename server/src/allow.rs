//! Device ids allowed to call the model.
//!
//! `LOCKIN_AUTHOR_ALLOW_FILE` is one id per line. `LOCKIN_AUTHOR_ALLOW` is a
//! comma-separated extra list. The file is read again when it changes. An
//! empty list allows nobody.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

pub struct AllowList {
    inner: Mutex<Inner>,
}

struct Inner {
    path: Option<PathBuf>,
    extra: HashSet<String>,
    cached: Option<String>,
    cached_ids: HashSet<String>,
    last_error: Option<String>,
    cached_mtime: Option<SystemTime>,
    checked_at: Option<Instant>,
}

pub struct AllowSummary {
    pub allowed: usize,
    pub file: Option<String>,
}

impl AllowList {
    /// These device ids, and no file.
    #[must_use]
    pub fn only(ids: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let extra = ids
            .into_iter()
            .map(|id| normalize(id.as_ref()))
            .filter(|id| valid_id(id))
            .collect();
        Self::new(None, extra)
    }

    /// File from `LOCKIN_AUTHOR_ALLOW_FILE`, or `author-allow.txt` under
    /// `LOCKIN_STATE_DIR` when that is set. Ids in `LOCKIN_AUTHOR_ALLOW` are
    /// included too.
    #[must_use]
    pub fn from_env() -> Self {
        let path = std::env::var("LOCKIN_AUTHOR_ALLOW_FILE")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("LOCKIN_STATE_DIR")
                    .ok()
                    .map(|dir| dir.trim().to_owned())
                    .filter(|dir| !dir.is_empty())
                    .map(|dir| Path::new(&dir).join("author-allow.txt"))
            });
        let extra = std::env::var("LOCKIN_AUTHOR_ALLOW").map_or_default(|text| parse_list(&text).0);
        Self::new(path, extra)
    }

    #[must_use]
    pub fn permits(&self, device_id: &str) -> bool {
        let id = normalize(device_id);
        if !valid_id(&id) {
            return false;
        }
        let mut inner = self.lock();
        inner.reload();
        inner.extra.contains(&id) || inner.cached_ids.contains(&id)
    }

    #[must_use]
    pub fn summary(&self) -> AllowSummary {
        let mut inner = self.lock();
        inner.reload();
        let mut ids = inner.extra.clone();
        ids.extend(inner.cached_ids.iter().cloned());
        AllowSummary {
            allowed: ids.len(),
            file: inner.path.as_ref().map(|path| path.display().to_string()),
        }
    }

    fn new(path: Option<PathBuf>, extra: HashSet<String>) -> Self {
        Self {
            inner: Mutex::new(Inner {
                path,
                extra,
                cached: None,
                cached_ids: HashSet::new(),
                last_error: None,
                cached_mtime: None,
                checked_at: None,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Inner {
    fn reload(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        let mtime = std::fs::metadata(&path)
            .ok()
            .and_then(|meta| meta.modified().ok());
        if self.cached_mtime == mtime
            && self
                .checked_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.checked_at = Some(Instant::now());
        self.cached_mtime = mtime;
        match std::fs::read_to_string(&path) {
            Ok(text) => self.apply(text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.miss(),
            Err(err) => {
                let message = err.to_string();
                if self.last_error.as_deref() != Some(message.as_str()) {
                    tracing::warn!(file = %path.display(), %err, "author allow list");
                    self.last_error = Some(message);
                }
            }
        }
    }

    fn apply(&mut self, text: String) {
        if self.cached.as_ref() == Some(&text) {
            return;
        }
        let (ids, skipped) = parse_list(&text);
        if skipped > 0 {
            tracing::warn!(skipped, "author allow list skipped a line");
        }
        self.cached = Some(text);
        self.cached_ids = ids;
        self.last_error = None;
    }

    fn miss(&mut self) {
        if self.cached.is_none() && self.cached_ids.is_empty() {
            return;
        }
        self.cached = None;
        self.cached_ids.clear();
        self.last_error = None;
    }
}

fn normalize(id: &str) -> String {
    id.trim().to_ascii_lowercase()
}

fn valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty() && bytes.len() <= 64 && bytes.iter().all(u8::is_ascii_graphic)
}

fn parse_list(text: &str) -> (HashSet<String>, usize) {
    let mut ids = HashSet::new();
    let mut skipped = 0;
    for line in text.lines() {
        let Some(line) = line.split('#').next() else {
            continue;
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        for part in line.split(|c: char| c == ',' || c.is_whitespace()) {
            let id = normalize(part);
            if id.is_empty() {
                continue;
            }
            if valid_id(&id) {
                ids.insert(id);
            } else {
                skipped += 1;
            }
        }
    }
    (ids, skipped)
}

#[cfg(test)]
mod tests {
    use super::AllowList;

    #[test]
    fn a_new_line_allows_the_device() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("author-allow.txt");
        let allow = AllowList::from_path_for_test(&path);
        assert!(!allow.permits("pixel"));
        std::fs::write(&path, "# phone\nPIXEL\n").expect("write");
        assert!(allow.permits("pixel"));
        assert!(!allow.permits("other"));
        std::fs::remove_file(&path).expect("remove");
        assert!(!allow.permits("pixel"));
    }

    #[test]
    fn commas_and_comments_are_ids() {
        let allow = AllowList::only([" Pixel ", "desktop"]);
        assert!(allow.permits("pixel"));
        assert!(allow.permits("DESKTOP"));
        assert!(!allow.permits(""));
        let (ids, skipped) = super::parse_list(
            "pixel, desktop\n# no\n\nabcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijklm\n",
        );
        assert!(ids.contains("pixel"));
        assert!(ids.contains("desktop"));
        assert!(!ids.contains("abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijklm"));
        assert_eq!(skipped, 1);
    }

    impl AllowList {
        fn from_path_for_test(path: &std::path::Path) -> Self {
            Self::new(Some(path.to_path_buf()), std::collections::HashSet::new())
        }
    }
}
