use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::Path;

/// Blocked hostnames. A name matches itself and any subdomain.
///
/// `names` are manual blocks. `rules` are replaced as a set. `except` names
/// are not blocked by `rules`. A manual block still wins. `lists` are mapped
/// host indexes. Their hosts are not copied into `rules`.
/// `app_allow` lets companion packages (e.g. Namida) through selected suffixes.
/// `global_allow` and `user_app_allow` hold user-approved overrides from
/// `NetworkPolicy.allowed_hosts` (any-app or per-app) that punch through site
/// lists and rule host blocks without touching app-level UI blocks.
#[derive(Debug, Default)]
pub(crate) struct NameSet {
    names: HashSet<String>,
    rules: HashSet<String>,
    except: HashSet<String>,
    lists: Vec<InstalledList>,
    app_allow: HashMap<String, HashSet<String>>,
    global_allow: HashSet<String>,
    user_app_allow: HashMap<String, HashSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BlockReason {
    Manual,
    SiteList(String),
    HostRule,
}

#[derive(Debug)]
struct InstalledList {
    id: String,
    index: HostIndex,
    skip: HashSet<String>,
}

impl NameSet {
    pub(crate) fn block(&mut self, name: &str) {
        if let Some(lower) = owned_lower(name) {
            self.names.insert(lower);
        }
    }

    pub(crate) fn unblock(&mut self, name: &str) {
        if let Some(lower) = owned_lower(name) {
            self.names.remove(&lower);
        }
    }

    pub(crate) fn blocked(&self, name: &str) -> bool {
        self.blocked_for("", name)
    }

    /// Like [`Self::blocked`], but an app on `app_allow` or `user_app_allow` may pass matching suffixes.
    pub(crate) fn blocked_for(&self, app_id: &str, name: &str) -> bool {
        let mut buf = [0u8; 256];
        let Some(lower) = lowercase_name(name, &mut buf) else {
            return true;
        };
        self.block_reason_lower(app_id, lower).is_some()
    }

    /// Explains why `name` would be blocked for `app_id`, or `None` when allowed.
    pub(crate) fn block_reason_for(&self, app_id: &str, name: &str) -> Option<BlockReason> {
        let mut buf = [0u8; 256];
        let lower = lowercase_name(name, &mut buf)?;
        self.block_reason_lower(app_id, lower)
    }

    fn block_reason_lower(&self, app_id: &str, lower: &str) -> Option<BlockReason> {
        if suffix_hit(&self.names, lower) {
            return Some(BlockReason::Manual);
        }
        if suffix_hit(&self.global_allow, lower) {
            return None;
        }
        if !app_id.is_empty() {
            if self
                .user_app_allow
                .get(app_id)
                .is_some_and(|allow| suffix_hit(allow, lower))
            {
                return None;
            }
            if self
                .app_allow
                .get(app_id)
                .is_some_and(|allow| suffix_hit(allow, lower))
            {
                return None;
            }
        }
        for list in &self.lists {
            if list.index.contains_lower(lower) && !suffix_hit(&list.skip, lower) {
                return Some(BlockReason::SiteList(list.id.clone()));
            }
        }
        if suffix_hit(&self.rules, lower) && !suffix_hit(&self.except, lower) {
            return Some(BlockReason::HostRule);
        }
        None
    }

    /// Replaces user-approved domain overrides (`(host, app_id)` pairs).
    /// Empty `app_id` allows the domain for any app; non-empty restricts it to that app.
    pub(crate) fn set_allowed_hosts(&mut self, entries: &[(String, String)]) {
        self.global_allow.clear();
        self.user_app_allow.clear();
        for (host, app_id) in entries {
            let Some(lower) = owned_lower(host) else {
                continue;
            };
            let app = app_id.trim();
            if app.is_empty() {
                self.global_allow.insert(lower);
            } else {
                self.user_app_allow
                    .entry(app.to_owned())
                    .or_default()
                    .insert(lower);
            }
        }
    }

    /// Replaces the allow suffixes for one app. Empty `hosts` clears that app.
    pub(crate) fn set_app_allow(&mut self, app_id: &str, hosts: &[String]) {
        if app_id.is_empty() {
            return;
        }
        if hosts.is_empty() {
            self.app_allow.remove(app_id);
            return;
        }
        let mut allow = HashSet::new();
        for name in hosts {
            if let Some(lower) = owned_lower(name) {
                allow.insert(lower);
            }
        }
        if allow.is_empty() {
            self.app_allow.remove(app_id);
        } else {
            self.app_allow.insert(app_id.to_owned(), allow);
        }
    }

    /// True when this app's companion or user allow list matches `name`.
    pub(crate) fn allow_hit(&self, app_id: &str, name: &str) -> bool {
        if app_id.is_empty() {
            return false;
        }
        let mut buf = [0u8; 256];
        let Some(lower) = lowercase_name(name, &mut buf) else {
            return false;
        };
        self.user_app_allow
            .get(app_id)
            .is_some_and(|allow| suffix_hit(allow, lower))
            || self
                .app_allow
                .get(app_id)
                .is_some_and(|allow| suffix_hit(allow, lower))
    }

    /// True when any companion or per-app user allow matches `name`.
    ///
    /// Global allows are not included: those already pass for every app.
    pub(crate) fn app_allow_covers(&self, name: &str) -> bool {
        let mut buf = [0u8; 256];
        let Some(lower) = lowercase_name(name, &mut buf) else {
            return false;
        };
        self.app_allow
            .values()
            .any(|allow| suffix_hit(allow, lower))
            || self
                .user_app_allow
                .values()
                .any(|allow| suffix_hit(allow, lower))
    }

    /// Replaces mapped list indexes. Rule names and manual blocks stay.
    pub(crate) fn install_lists(&mut self, lists: Vec<(HostIndex, Vec<String>)>) {
        self.install_named_lists(
            lists
                .into_iter()
                .map(|(index, skip)| (String::new(), index, skip))
                .collect(),
        );
    }

    /// Replaces mapped list indexes along with their list slugs for block attribution.
    pub(crate) fn install_named_lists(&mut self, lists: Vec<(String, HostIndex, Vec<String>)>) {
        self.lists.clear();
        for (id, index, skip) in lists {
            let mut names = HashSet::new();
            for name in skip {
                if let Some(lower) = owned_lower(&name) {
                    names.insert(lower);
                }
            }
            self.lists.push(InstalledList {
                id,
                index,
                skip: names,
            });
        }
    }

    /// Drops the previous rule names and exceptions. Manual blocks stay.
    pub(crate) fn replace_rules(&mut self, blocks: &[String], exceptions: &[String]) {
        self.rules.clear();
        self.except.clear();
        for name in blocks {
            if let Some(lower) = owned_lower(name) {
                self.rules.insert(lower);
            }
        }
        for name in exceptions {
            if let Some(lower) = owned_lower(name) {
                self.except.insert(lower);
            }
        }
    }
}

fn suffix_hit(set: &HashSet<String>, lower: &str) -> bool {
    let mut rest = lower;
    loop {
        if set.contains(rest) {
            return true;
        }
        let Some(dot) = rest.find('.') else {
            return false;
        };
        rest = &rest[dot + 1..];
        if rest.is_empty() {
            return false;
        }
    }
}

fn owned_lower(name: &str) -> Option<String> {
    let mut buf = [0u8; 256];
    let lower = lowercase_name(name, &mut buf)?;
    Some(lower.to_owned())
}

pub(crate) fn lowercase_name<'a>(name: &str, buf: &'a mut [u8; 256]) -> Option<&'a str> {
    let trimmed = name.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed.len() > 255 || !trimmed.is_ascii() {
        return None;
    }
    for (index, byte) in trimmed.bytes().enumerate() {
        if byte == b'.' && (index == 0 || trimmed.as_bytes().get(index - 1) == Some(&b'.')) {
            return None;
        }
        buf[index] = byte.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..trimmed.len()]).ok()
}

const MAGIC: &[u8; 4] = b"LIH1";

/// A mapped or owned `LIH1` host index. Host text stays in `bytes`.
#[derive(Debug)]
pub struct HostIndex {
    bytes: IndexBytes,
    offsets: Vec<u32>,
}

#[derive(Debug)]
enum IndexBytes {
    Owned(Vec<u8>),
    Mapped(memmap2::Mmap),
}

impl HostIndex {
    /// Builds an index from encoded bytes. `None` when the layout is wrong.
    #[must_use]
    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        let offsets = offsets_of(&bytes)?;
        Some(Self {
            bytes: IndexBytes::Owned(bytes),
            offsets,
        })
    }

    /// Maps `path` for the rest of this index's life.
    ///
    /// # Errors
    ///
    /// Returns `None` when the file cannot be mapped or the layout is wrong.
    #[must_use]
    pub fn map(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let mapped = map_file(&file)?;
        let offsets = offsets_of(&mapped)?;
        Some(Self {
            bytes: IndexBytes::Mapped(mapped),
            offsets,
        })
    }

    #[must_use]
    pub fn host_count(&self) -> usize {
        self.offsets.len()
    }

    /// Every host in this index, in the stored order.
    #[must_use]
    pub fn host_list(&self) -> Vec<String> {
        self.hosts()
            .into_iter()
            .filter_map(|host| std::str::from_utf8(host).ok().map(str::to_owned))
            .collect()
    }

    /// SHA-256 of the host sequence, one lowercase host and a newline each.
    #[must_use]
    pub fn content_hash(&self) -> [u8; 32] {
        hash_host_sequence(self.hosts())
    }

    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        let mut buf = [0u8; 256];
        let Some(lower) = lowercase_name(name, &mut buf) else {
            return false;
        };
        self.contains_lower(lower)
    }

    fn contains_lower(&self, lower: &str) -> bool {
        let mut rest = lower;
        loop {
            if self.binary_has(rest) {
                return true;
            }
            let Some(dot) = rest.find('.') else {
                return false;
            };
            rest = &rest[dot + 1..];
            if rest.is_empty() {
                return false;
            }
        }
    }

    fn hosts(&self) -> Vec<&[u8]> {
        let bytes = self.as_bytes();
        self.offsets
            .iter()
            .filter_map(|offset| {
                let start = usize::try_from(*offset).ok()?;
                let len = usize::from(*bytes.get(start.checked_sub(1)?)?);
                bytes.get(start..start + len)
            })
            .collect()
    }

    fn binary_has(&self, needle: &str) -> bool {
        let bytes = self.as_bytes();
        let needle = needle.as_bytes();
        let mut lo = 0usize;
        let mut hi = self.offsets.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let Some(host) = host_at(bytes, self.offsets[mid]) else {
                return false;
            };
            match host.cmp(needle) {
                std::cmp::Ordering::Equal => return true,
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        false
    }

    fn as_bytes(&self) -> &[u8] {
        match &self.bytes {
            IndexBytes::Owned(bytes) => bytes,
            IndexBytes::Mapped(mapped) => mapped,
        }
    }
}

/// Lowercases with [`lowercase_name`] and returns an owned host.
#[must_use]
pub fn canonical_host(name: &str) -> Option<String> {
    owned_lower(name)
}

/// `LIH1`, a little-endian count, then length-prefixed hosts.
#[must_use]
pub fn encode_hosts(hosts: &[String]) -> Vec<u8> {
    let mut out =
        Vec::with_capacity(8 + hosts.iter().map(String::len).sum::<usize>() + hosts.len());
    out.extend_from_slice(MAGIC);
    let count = u32::try_from(hosts.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for host in hosts {
        let bytes = host.as_bytes();
        let len = u8::try_from(bytes.len()).unwrap_or(u8::MAX);
        out.push(len);
        out.extend_from_slice(&bytes[..usize::from(len)]);
    }
    out
}

/// SHA-256 of `host\n` for each host, in the order given.
#[must_use]
pub fn hash_host_sequence<'a>(hosts: impl IntoIterator<Item = &'a [u8]>) -> [u8; 32] {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    for host in hosts {
        ctx.update(host);
        ctx.update(b"\n");
    }
    let digest = ctx.finish();
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

fn offsets_of(bytes: &[u8]) -> Option<Vec<u32>> {
    if bytes.len() < 8 || bytes.get(..4) != Some(MAGIC) {
        return None;
    }
    let count = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?);
    let count = usize::try_from(count).ok()?;
    // Each host occupies at least a length byte plus one payload byte.
    if count > bytes.len().saturating_sub(8) / 2 {
        return None;
    }
    let mut offsets = Vec::with_capacity(count);
    let mut cursor = 8usize;
    for _ in 0..count {
        let len = usize::from(*bytes.get(cursor)?);
        cursor = cursor.checked_add(1)?;
        if len == 0 || cursor.checked_add(len)? > bytes.len() {
            return None;
        }
        offsets.push(u32::try_from(cursor).ok()?);
        cursor += len;
    }
    if cursor != bytes.len() {
        return None;
    }
    Some(offsets)
}

fn host_at(bytes: &[u8], offset: u32) -> Option<&[u8]> {
    let start = usize::try_from(offset).ok()?;
    let len = usize::from(*bytes.get(start.checked_sub(1)?)?);
    bytes.get(start..start + len)
}

#[allow(unsafe_code)]
fn map_file(file: &File) -> Option<memmap2::Mmap> {
    // The index is replaced by rename, so this map keeps the inode it opened.
    unsafe { memmap2::Mmap::map(file).ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_matches_subdomains_only() {
        let mut names = NameSet::default();
        names.block("Blocked.Example");
        assert!(names.blocked("blocked.example"));
        assert!(names.blocked("a.blocked.example."));
        assert!(!names.blocked("notblocked.example"));
        assert!(!names.blocked("example"));
        names.unblock("blocked.example");
        assert!(!names.blocked("a.blocked.example"));
    }

    #[test]
    fn app_allow_passes_blocked_suffix_for_that_app_only() {
        let mut names = NameSet::default();
        names.replace_rules(&["youtube.com".to_owned()], &[]);
        names.set_app_allow(
            "com.msob7y.namida",
            &["youtube.com".to_owned(), "googlevideo.com".to_owned()],
        );
        assert!(names.blocked("youtube.com"));
        assert!(!names.blocked_for("com.msob7y.namida", "youtube.com"));
        assert!(!names.blocked_for("com.msob7y.namida", "a.googlevideo.com"));
        assert!(names.blocked_for("com.android.chrome", "youtube.com"));
        assert!(names.blocked_for("", "youtube.com"));
        names.set_app_allow("com.msob7y.namida", &[]);
        assert!(names.blocked_for("com.msob7y.namida", "youtube.com"));
    }

    #[test]
    fn rule_names_replace_and_exceptions_leave_manual_blocks() {
        let mut names = NameSet::default();
        names.block("manual.example");
        names.replace_rules(&["old.example".to_owned()], &["ok.old.example".to_owned()]);
        assert!(names.blocked("old.example"));
        assert!(names.blocked("www.old.example"));
        assert!(!names.blocked("ok.old.example"));
        assert!(!names.blocked("a.ok.old.example"));
        assert!(names.blocked("manual.example"));
        names.replace_rules(&["new.example".to_owned()], &[]);
        assert!(!names.blocked("old.example"));
        assert!(names.blocked("new.example"));
        assert!(names.blocked("manual.example"));
        assert!(!names.blocked("example.com"));
    }

    #[test]
    fn a_thousand_list_hosts_stay_out_of_the_rule_set() {
        let mut names = NameSet::default();
        names.replace_rules(&["explicit.example".to_owned()], &[]);
        let mut hosts: Vec<String> = (0..1000).map(|index| format!("h{index}.example")).collect();
        hosts.sort();
        let index = HostIndex::from_bytes(encode_hosts(&hosts)).expect("index");
        names.install_lists(vec![(index, vec!["h1.example".to_owned()])]);
        assert_eq!(names.rules.len(), 1);
        assert!(names.rules.contains("explicit.example"));
        assert!(names.blocked("h42.example"));
        assert!(names.blocked("a.h42.example"));
        assert!(!names.blocked("h1.example"));
        assert!(!names.blocked("sub.h1.example"));
        assert!(!names.blocked("example"));
        assert!(names.blocked("explicit.example"));
    }
}
