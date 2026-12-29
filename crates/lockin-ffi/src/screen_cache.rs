//! Last frame remembered per window.
//!
//! One slot for the whole session lets a second window evict the first, so a split screen
//! re-scores both sides on every pass. This keeps a small fixed number of windows and drops
//! the one seen least recently.

/// Windows remembered at once. Older ones fall off the end.
const CAP: usize = 16;

struct Entry {
    app: String,
    window: String,
    phash: u64,
    /// Luma thumbnail of the last frame that was actually scored. Stays put when a later
    /// frame is dropped, so the change gate measures movement since the last scored frame.
    thumb: Option<Vec<u8>>,
}

pub(crate) struct FrameCache {
    entries: Vec<Entry>,
}

impl FrameCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn position(&self, app: &str, window: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.app == app && entry.window == window)
    }

    fn touch(&mut self, index: usize) {
        if index == 0 {
            return;
        }
        let entry = self.entries.remove(index);
        self.entries.insert(0, entry);
    }

    /// Hash of the last frame seen for this window, and mark the window recent.
    pub(crate) fn hash(&mut self, app: &str, window: &str) -> Option<u64> {
        let index = self.position(app, window)?;
        let phash = self.entries[index].phash;
        self.touch(index);
        Some(phash)
    }

    /// Thumbnail of the last scored frame. Does not change recency.
    pub(crate) fn thumb(&self, app: &str, window: &str) -> Option<&[u8]> {
        self.entries
            .iter()
            .find(|entry| entry.app == app && entry.window == window)
            .and_then(|entry| entry.thumb.as_deref())
    }

    /// Remember a frame that was not scored. Keeps the scored thumbnail.
    pub(crate) fn remember_hash(&mut self, app: &str, window: &str, phash: u64) {
        self.upsert(app, window, phash, None, false);
    }

    /// Remember a frame that was scored, thumbnail included.
    pub(crate) fn remember_scored(&mut self, app: &str, window: &str, phash: u64, thumb: Vec<u8>) {
        self.upsert(app, window, phash, Some(thumb), true);
    }

    fn upsert(
        &mut self,
        app: &str,
        window: &str,
        phash: u64,
        thumb: Option<Vec<u8>>,
        replace_thumb: bool,
    ) {
        if let Some(index) = self.position(app, window) {
            let entry = &mut self.entries[index];
            entry.phash = phash;
            if replace_thumb {
                entry.thumb = thumb;
            }
            self.touch(index);
            return;
        }
        self.entries.insert(
            0,
            Entry {
                app: app.to_owned(),
                window: window.to_owned(),
                phash,
                thumb,
            },
        );
        self.entries.truncate(CAP);
    }

    /// Forget one app, or every app when `app` is empty.
    pub(crate) fn clear(&mut self, app: &str) {
        if app.is_empty() {
            self.entries.clear();
        } else {
            self.entries.retain(|entry| entry.app != app);
        }
    }

    /// Keep both hash and thumbnail only for apps whose scoring settings still apply.
    pub(crate) fn retain_apps(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.entries.retain(|entry| keep(&entry.app));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

impl Default for FrameCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{CAP, FrameCache};

    #[test]
    fn the_least_recent_window_falls_off() {
        let mut cache = FrameCache::new();
        for index in 0..=CAP {
            let hash = u64::try_from(index).unwrap_or(0);
            cache.remember_hash("app", &hash.to_string(), hash);
        }
        assert_eq!(cache.len(), CAP);
        assert_eq!(
            cache.hash("app", "0"),
            None,
            "the oldest window was evicted"
        );
        let newest = u64::try_from(CAP).unwrap_or(0);
        assert_eq!(cache.hash("app", &newest.to_string()), Some(newest));
    }

    #[test]
    fn reading_a_window_keeps_it() {
        let mut cache = FrameCache::new();
        for index in 0..CAP {
            let hash = u64::try_from(index).unwrap_or(0);
            cache.remember_hash("app", &hash.to_string(), hash);
        }
        assert_eq!(cache.hash("app", "0"), Some(0), "touch the oldest");
        cache.remember_hash("app", "new", 99);
        assert_eq!(cache.hash("app", "0"), Some(0), "it was used, so it stays");
        assert_eq!(cache.hash("app", "1"), None, "the untouched one falls off");
    }

    #[test]
    fn a_dropped_frame_keeps_the_scored_thumbnail() {
        let mut cache = FrameCache::new();
        cache.remember_scored("app", "win", 1, vec![7, 7, 7]);
        cache.remember_hash("app", "win", 2);
        assert_eq!(cache.hash("app", "win"), Some(2));
        assert_eq!(cache.thumb("app", "win"), Some([7, 7, 7].as_slice()));
    }

    #[test]
    fn clearing_one_app_leaves_the_other() {
        let mut cache = FrameCache::new();
        cache.remember_hash("keep", "win", 1);
        cache.remember_hash("drop", "win", 2);
        cache.clear("drop");
        assert_eq!(cache.hash("keep", "win"), Some(1));
        assert_eq!(cache.hash("drop", "win"), None);
        cache.clear("");
        assert_eq!(cache.len(), 0);
    }
}
