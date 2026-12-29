//! Packages this device decided are browsers and that are not in the catalog.
//!
//! The list is `unsupported-browsers.pb` beside the policy bundle. Partial votes stay
//! in `unsupported-browsers-watch.txt`. Forgetting a package while the lock is on queues
//! one challenge.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use prost::Message;

use crate::CoreError;
use lockin_policy::{address_matches, host_site};
use lockin_proto::browser::v1::{UnsupportedBrowser, UnsupportedBrowsers, UnsupportedReason};

const FILE: &str = "unsupported-browsers.pb";
const WATCH_FILE: &str = "unsupported-browsers-watch.txt";
/// Partial site sets stop here. Classification needs far fewer.
const WATCH_CAP: usize = 32;

static STORE: std::sync::LazyLock<Mutex<Store>> =
    std::sync::LazyLock::new(|| Mutex::new(Store::empty()));

#[derive(Default)]
struct Watch {
    web: BTreeSet<String>,
    traffic: BTreeSet<String>,
    address: bool,
    web_view: bool,
}

struct Store {
    dir: PathBuf,
    known: HashSet<String>,
    saved: UnsupportedBrowsers,
    watch: HashMap<String, Watch>,
}

impl Store {
    fn empty() -> Self {
        Self {
            dir: PathBuf::new(),
            known: HashSet::new(),
            saved: UnsupportedBrowsers {
                browsers: Vec::new(),
            },
            watch: HashMap::new(),
        }
    }

    fn ready(&self) -> bool {
        !self.dir.as_os_str().is_empty()
    }

    fn open(&mut self, dir: PathBuf, known: impl IntoIterator<Item = String>) {
        let known: HashSet<String> = known.into_iter().filter(|id| !id.is_empty()).collect();
        let disk_saved = read_file(&dir);
        let disk_watch = read_watch(&dir);
        let same = self.ready() && self.dir == dir;
        self.dir = dir;
        self.known = known;
        if !same {
            self.saved = disk_saved;
            self.watch = disk_watch;
            let saved_before = self.saved.browsers.len();
            let mut watch_pruned = false;
            self.saved
                .browsers
                .retain(|row| !should_skip(&self.known, &row.app_id) && kept_reason(row.reason));
            let saved_ids: HashSet<String> = self
                .saved
                .browsers
                .iter()
                .map(|row| row.app_id.clone())
                .collect();
            self.watch.retain(|id, _| {
                let keep = !should_skip(&self.known, id) && !saved_ids.contains(id);
                if !keep {
                    watch_pruned = true;
                }
                keep
            });
            if self.saved.browsers.len() != saved_before {
                self.persist();
            }
            if watch_pruned {
                self.persist_watch();
            }
            return;
        }
        // A deleted file must not drop browsers or site counts still held in memory.
        let disk_ids: HashSet<String> = disk_saved
            .browsers
            .iter()
            .map(|row| row.app_id.clone())
            .collect();
        self.saved
            .browsers
            .retain(|row| !should_skip(&self.known, &row.app_id) && kept_reason(row.reason));
        for row in disk_saved.browsers {
            if !self.skip(&row.app_id) && kept_reason(row.reason) && !self.saved(&row.app_id) {
                self.saved.browsers.push(row);
            }
        }
        let disk_watch_ids: HashSet<String> = disk_watch.keys().cloned().collect();
        self.watch.retain(|id, _| !should_skip(&self.known, id));
        for (app_id, disk) in disk_watch {
            if self.skip(&app_id) || self.saved(&app_id) {
                continue;
            }
            merge_watch(self.watch.entry(app_id).or_default(), disk);
        }
        let saved_ids: HashSet<String> = self
            .saved
            .browsers
            .iter()
            .map(|row| row.app_id.clone())
            .collect();
        self.watch.retain(|id, _| !saved_ids.contains(id));
        if saved_ids != disk_ids {
            self.persist();
        }
        let watch_differs = self
            .watch
            .iter()
            .any(|(id, watch)| durable(watch) && !disk_watch_ids.contains(id))
            || disk_watch_ids
                .iter()
                .any(|id| self.skip(id) || saved_ids.contains(id));
        if watch_differs {
            self.persist_watch();
        }
    }

    fn skip(&self, app_id: &str) -> bool {
        should_skip(&self.known, app_id)
    }

    fn saved(&self, app_id: &str) -> bool {
        self.saved.browsers.iter().any(|row| row.app_id == app_id)
    }

    fn ids(&self) -> Vec<String> {
        self.saved
            .browsers
            .iter()
            .map(|row| row.app_id.clone())
            .collect()
    }

    fn remember(&mut self, app_id: &str, reason: UnsupportedReason, now: i64) -> bool {
        if !self.ready() || self.skip(app_id) || self.saved(app_id) {
            return false;
        }
        self.saved.browsers.push(UnsupportedBrowser {
            app_id: app_id.to_owned(),
            reason: i32::from(reason),
            noted_unix_ms: now,
        });
        self.watch.remove(app_id);
        self.persist();
        self.persist_watch();
        true
    }

    fn note_screen(
        &mut self,
        app_id: &str,
        web_hosts: &[String],
        bar_hosts: &[String],
        has_webview: bool,
        _now: i64,
    ) -> bool {
        if !self.ready() || self.skip(app_id) || self.saved(app_id) {
            return false;
        }
        let changed = {
            let watch = self.watch.entry(app_id.to_owned()).or_default();
            let mut changed = false;
            if has_webview && !watch.web_view {
                watch.web_view = true;
                changed = true;
            }
            for host in web_hosts {
                if watch.web.len() >= WATCH_CAP {
                    break;
                }
                if let Some(domain) = host_site(host) {
                    changed |= watch.web.insert(domain);
                }
            }
            if !watch.address {
                let webs: Vec<String> = watch.web.iter().cloned().collect();
                let matched =
                    address_matches(web_hosts, bar_hosts) || address_matches(&webs, bar_hosts);
                if matched {
                    watch.address = true;
                    changed = true;
                }
            }
            changed
        };
        if changed {
            self.persist_watch();
        }
        false
    }

    fn note_traffic(&mut self, app_id: &str, host: &str, _now: i64) -> bool {
        if !self.ready() || self.skip(app_id) || self.saved(app_id) {
            return false;
        }
        let Some(domain) = host_site(host) else {
            return false;
        };
        let changed = {
            let watch = self.watch.entry(app_id.to_owned()).or_default();
            if watch.traffic.len() >= WATCH_CAP {
                false
            } else {
                watch.traffic.insert(domain)
            }
        };
        if changed && self.watch.get(app_id).is_some_and(durable) {
            self.persist_watch();
        }
        false
    }

    fn forget(&mut self, app_id: &str, _grant: &[u8], now: i64) -> Result<(), CoreError> {
        if !self.ready() {
            return Err(CoreError::Store {
                reason: "unknown browsers are not open".to_owned(),
            });
        }
        if protection_on(&self.dir) {
            let edit = crate::edit::queue_one(
                &self.dir,
                lockin_policy::pending_browser_forget(app_id),
                now,
            )?;
            return Err(crate::edit::edit_challenge(&edit));
        }
        self.drop_id(app_id);
        Ok(())
    }

    fn drop_id(&mut self, app_id: &str) {
        self.saved.browsers.retain(|row| row.app_id != app_id);
        self.watch.remove(app_id);
        self.persist();
        self.persist_watch();
    }

    fn persist(&self) {
        if self.ready() {
            let _ = std::fs::write(self.dir.join(FILE), self.saved.encode_to_vec());
        }
    }

    fn persist_watch(&self) {
        if !self.ready() {
            return;
        }
        let mut lines = Vec::new();
        for (app_id, watch) in &self.watch {
            if !durable(watch) || app_id.bytes().any(|byte| byte == b'\t' || byte == b'\n') {
                continue;
            }
            lines.push(format!(
                "{app_id}\t{}\t{}\t{}\t{}",
                u8::from(watch.web_view),
                u8::from(watch.address),
                watch.web.iter().cloned().collect::<Vec<_>>().join(","),
                watch.traffic.iter().cloned().collect::<Vec<_>>().join(","),
            ));
        }
        let _ = std::fs::write(self.dir.join(WATCH_FILE), lines.join("\n"));
    }

    fn notes(&self) -> Vec<UnsupportedBrowserNote> {
        self.saved
            .browsers
            .iter()
            .map(|row| UnsupportedBrowserNote {
                app_id: row.app_id.clone(),
                reason: reason_name(row.reason),
            })
            .collect()
    }
}

fn should_skip(known: &HashSet<String>, app_id: &str) -> bool {
    app_id.is_empty() || is_provider(app_id) || is_companion(app_id) || known.contains(app_id)
}

/// Screen and traffic rows were ordinary apps that showed a web page. Drop them.
fn kept_reason(reason: i32) -> bool {
    matches!(
        UnsupportedReason::try_from(reason),
        Ok(UnsupportedReason::Engine | UnsupportedReason::Links)
    )
}

fn is_provider(app_id: &str) -> bool {
    app_id == "com.google.android.webview"
        || app_id == "com.android.webview"
        || app_id.starts_with("com.google.android.trichromelibrary")
}

/// Supported Lock-In companion apps that legitimately embed `WebViews` or query many domains.
fn is_companion(app_id: &str) -> bool {
    matches!(
        app_id,
        crate::hosts::NAMIDA_PACKAGE | "com.chrisalexanderpop.lychnikon"
    )
}

fn read_file(dir: &Path) -> UnsupportedBrowsers {
    let bytes = std::fs::read(dir.join(FILE)).unwrap_or_default();
    UnsupportedBrowsers::decode(bytes.as_slice()).unwrap_or_default()
}

fn durable(watch: &Watch) -> bool {
    watch.web_view || watch.address || !watch.web.is_empty()
}

fn merge_watch(into: &mut Watch, disk: Watch) {
    into.web_view |= disk.web_view;
    into.address |= disk.address;
    for site in disk.web {
        if into.web.len() >= WATCH_CAP {
            break;
        }
        into.web.insert(site);
    }
    for site in disk.traffic {
        if into.traffic.len() >= WATCH_CAP {
            break;
        }
        into.traffic.insert(site);
    }
}

fn read_watch(dir: &Path) -> HashMap<String, Watch> {
    let text = std::fs::read_to_string(dir.join(WATCH_FILE)).unwrap_or_default();
    let mut watch = HashMap::new();
    for line in text.lines() {
        if line.len() > 4096 {
            continue;
        }
        let mut parts = line.split('\t');
        let Some(app_id) = parts.next().filter(|id| {
            !id.is_empty()
                && !id
                    .bytes()
                    .any(|byte| byte == b'\t' || byte == b'\n' || byte == b',')
        }) else {
            continue;
        };
        let Some(web_view) = parts.next() else {
            continue;
        };
        let Some(address) = parts.next() else {
            continue;
        };
        let Some(web) = parts.next() else {
            continue;
        };
        let Some(traffic) = parts.next() else {
            continue;
        };
        if parts.next().is_some() {
            continue;
        }
        watch.insert(
            app_id.to_owned(),
            Watch {
                web: split_sites(web),
                traffic: split_sites(traffic),
                address: address == "1",
                web_view: web_view == "1",
            },
        );
    }
    watch
}

fn split_sites(field: &str) -> BTreeSet<String> {
    field
        .split(',')
        .filter(|site| {
            !site.is_empty()
                && site.len() <= 253
                && site
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':'))
        })
        .take(WATCH_CAP)
        .map(str::to_owned)
        .collect()
}

fn reason_name(reason: i32) -> String {
    match UnsupportedReason::try_from(reason).unwrap_or(UnsupportedReason::Unspecified) {
        UnsupportedReason::Engine => "engine",
        UnsupportedReason::Links => "links",
        UnsupportedReason::Screen => "screen",
        UnsupportedReason::Traffic => "traffic",
        UnsupportedReason::Unspecified => "unspecified",
    }
    .to_owned()
}

fn lock() -> std::sync::MutexGuard<'static, Store> {
    STORE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn reason_token(token: &str) -> Option<UnsupportedReason> {
    match token {
        "engine" => Some(UnsupportedReason::Engine),
        "links" => Some(UnsupportedReason::Links),
        _ => None,
    }
}

/// Loads the remembered list and the catalog app ids that must not be added to it.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn open_unknown_browsers(files_dir: String, known_app_ids: Vec<String>) {
    lock().open(PathBuf::from(files_dir), known_app_ids);
}

/// Remembers `app_id` when `reason` is `engine` or `links`.
///
/// True when this call added it. A known catalog id, or the system `WebView`, is left out.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
#[must_use]
pub fn note_unknown_browser(app_id: String, reason: String, now_unix_ms: i64) -> bool {
    let Some(reason) = reason_token(&reason) else {
        return false;
    };
    lock().remember(&app_id, reason, now_unix_ms)
}

/// Package ids on the remembered list.
#[uniffi::export]
#[must_use]
pub fn unsupported_browsers() -> Vec<String> {
    lock().ids()
}

/// Drops `app_id` from the remembered list.
///
/// # Errors
///
/// [`CoreError::Transition`] with `EDIT_CHALLENGE` when the lock is on.
/// [`CoreError::Store`] when the list is not open.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn forget_unsupported_browser(
    app_id: String,
    grant: Vec<u8>,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    lock().forget(&app_id, &grant, now_unix_ms)
}

/// Drops `app_id` after its challenge has passed. Opens nothing.
///
/// # Errors
///
/// [`CoreError::Store`] when the remembered file cannot be written.
pub(crate) fn drop_browser_now(dir: &Path, app_id: &str) -> Result<(), CoreError> {
    let mut state = lock();
    if state.ready() && state.dir == dir {
        state.drop_id(app_id);
        return Ok(());
    }
    drop(state);
    let mut saved = read_file(dir);
    saved.browsers.retain(|row| row.app_id != app_id);
    std::fs::write(dir.join(FILE), saved.encode_to_vec()).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })
}

fn protection_on(dir: &Path) -> bool {
    let Ok(bytes) = crate::flow_edit::read_bundle(dir) else {
        return false;
    };
    let Ok(bundle) = lockin_proto::sync::v1::PolicyBundle::decode(bytes.as_slice()) else {
        return false;
    };
    crate::flows::protection_active(bundle.commitment.as_ref())
}

/// True when this foreground package should carry the unsupported-browser selector.
pub(crate) fn window_blocked(
    app_id: &str,
    web_hosts: &[String],
    bar_hosts: &[String],
    has_webview: bool,
    now: i64,
) -> bool {
    let mut store = lock();
    if !store.ready() || store.skip(app_id) {
        return false;
    }
    if store.saved(app_id) {
        return true;
    }
    store.note_screen(app_id, web_hosts, bar_hosts, has_webview, now);
    store.saved(app_id)
}

/// One remembered package and why it was classified.
#[derive(uniffi::Record)]
pub struct UnsupportedBrowserNote {
    pub app_id: String,
    pub reason: String,
}

/// Remembered packages, including the reason token (`engine`, `links`, `screen`, `traffic`).
#[uniffi::export]
#[must_use]
pub fn unsupported_browser_notes() -> Vec<UnsupportedBrowserNote> {
    lock().notes()
}

/// Records one DNS name. True when that name newly classified the package.
///
/// Names before a web view has been seen are ignored.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
#[must_use]
pub fn note_browser_traffic(app_id: String, host: String, now_unix_ms: i64) -> bool {
    lock().note_traffic(&app_id, &host, now_unix_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("lockin-unknown-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp");
        path
    }

    #[test]
    fn an_engine_is_remembered_and_a_catalog_id_is_not() {
        let path = dir("engine");
        let mut store = Store::empty();
        store.open(path.clone(), ["com.android.chrome".to_owned()]);
        assert!(!store.remember("com.android.chrome", UnsupportedReason::Engine, 5));
        assert!(store.remember("com.example.cromite", UnsupportedReason::Engine, 5));
        assert!(!store.remember("com.example.cromite", UnsupportedReason::Engine, 6));
        assert!(!store.remember("com.google.android.webview", UnsupportedReason::Engine, 5));
        let loaded = read_file(&path);
        assert_eq!(loaded.browsers.len(), 1);
        assert_eq!(loaded.browsers[0].app_id, "com.example.cromite");
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn screen_and_traffic_notes_do_not_remember_a_package() {
        let mut store = Store::empty();
        store.open(dir("screen"), std::iter::empty());
        let app = "com.example.shell";
        assert!(!store.note_traffic(app, "a.test", 1));
        assert!(!store.note_screen(app, &["https://a.test/".into()], &[], false, 1));
        assert!(!store.note_traffic(app, "b.test", 2));
        assert!(!store.note_screen(
            app,
            &["https://b.test/".into(), "https://c.test/x".into()],
            &[],
            false,
            3,
        ));
        assert!(!store.saved(app));

        let mut other = Store::empty();
        other.open(dir("traffic"), std::iter::empty());
        let shy = "com.example.shy";
        assert!(!other.note_screen(shy, &["https://one.test/".into()], &[], false, 1));
        for name in [
            "a.test", "b.test", "c.test", "d.test", "e.test", "f.test", "g.test", "h.test",
        ] {
            assert!(!other.note_traffic(shy, name, 2));
        }
        assert!(!other.saved(shy));
        let _ = std::fs::remove_dir_all(dir("screen"));
        let _ = std::fs::remove_dir_all(dir("traffic"));
    }

    #[test]
    fn a_hidden_web_view_lets_traffic_count_and_partial_sites_survive_reopen() {
        let path = dir("watch");
        let app = "com.example.hidden";
        {
            let mut store = Store::empty();
            store.open(path.clone(), std::iter::empty());
            assert!(!store.note_screen(app, &[], &[], true, 1));
            for name in ["a.test", "b.test"] {
                assert!(!store.note_traffic(app, name, 2));
            }
        }
        let mut reopened = Store::empty();
        reopened.open(path.clone(), std::iter::empty());
        for name in ["c.test", "d.test", "e.test", "f.test", "g.test", "h.test"] {
            reopened.note_traffic(app, name, 3);
        }
        assert!(!reopened.saved(app));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn many_public_names_do_not_classify_and_a_deleted_file_does_not_clear_memory() {
        let path = dir("alone");
        let mut store = Store::empty();
        store.open(path.clone(), std::iter::empty());
        let shy = "com.example.quiet";
        for index in 0..32 {
            assert!(!store.note_traffic(shy, &format!("{index}.example"), 1));
        }
        assert!(!store.saved(shy));
        assert!(store.remember("com.example.cromite", UnsupportedReason::Engine, 2));
        std::fs::write(path.join(FILE), []).expect("wipe");
        store.open(path.clone(), std::iter::empty());
        assert!(store.saved("com.example.cromite"));
        let restored = read_file(&path);
        assert_eq!(restored.browsers.len(), 1);
        assert!(!store.note_traffic(shy, "a.test\t.evil", 3));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn opening_drops_saved_screen_and_traffic_rows_and_keeps_an_engine() {
        let path = dir("prune-heuristic");
        let stale = UnsupportedBrowsers {
            browsers: vec![
                UnsupportedBrowser {
                    app_id: "com.wealthsimple.trade".to_owned(),
                    reason: i32::from(UnsupportedReason::Screen),
                    noted_unix_ms: 1,
                },
                UnsupportedBrowser {
                    app_id: "com.example.traffic".to_owned(),
                    reason: i32::from(UnsupportedReason::Traffic),
                    noted_unix_ms: 2,
                },
                UnsupportedBrowser {
                    app_id: "com.example.cromite".to_owned(),
                    reason: i32::from(UnsupportedReason::Engine),
                    noted_unix_ms: 3,
                },
            ],
        };
        std::fs::write(path.join(FILE), stale.encode_to_vec()).expect("seed file");
        let mut store = Store::empty();
        store.open(path.clone(), std::iter::empty());
        assert_eq!(store.ids(), vec!["com.example.cromite".to_owned()]);
        let persisted = read_file(&path);
        assert_eq!(persisted.browsers.len(), 1);
        assert_eq!(persisted.browsers[0].app_id, "com.example.cromite");
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn forgetting_is_not_restored_on_reopen() {
        let path = dir("forget-reopen");
        let mut store = Store::empty();
        store.open(path.clone(), std::iter::empty());
        assert!(store.remember("com.example.cromite", UnsupportedReason::Links, 2));
        store.forget("com.example.cromite", &[], 5).expect("off");
        store.open(path.clone(), std::iter::empty());
        assert!(!store.saved("com.example.cromite"));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn forgetting_while_the_lock_is_off_is_immediate() {
        let path = dir("grant");
        let mut store = Store::empty();
        store.open(path.clone(), std::iter::empty());
        assert!(store.remember("com.example.cromite", UnsupportedReason::Links, 2));
        store.forget("com.example.cromite", &[], 5).expect("off");
        assert!(!store.saved("com.example.cromite"));
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn forgetting_while_locked_waits() {
        let path = dir("locked");
        let mut commitment = crate::startup::device_commitment();
        commitment.active_level_id = crate::startup::DEMO_LEVEL_ID.to_owned();
        let bundle = lockin_proto::sync::v1::PolicyBundle {
            commitment: Some(commitment),
            ..lockin_proto::sync::v1::PolicyBundle::default()
        };
        crate::flow_edit::write_bundle(&path, &bundle.encode_to_vec()).expect("bundle");
        let mut store = Store::empty();
        store.open(path.clone(), std::iter::empty());
        assert!(store.remember("com.example.cromite", UnsupportedReason::Links, 2));
        let waiting = store.forget("com.example.cromite", &[], 5);
        assert!(
            waiting
                .expect_err("challenge")
                .to_string()
                .contains("EDIT_CHALLENGE")
        );
        assert!(store.saved("com.example.cromite"));
        drop_browser_now(&path, "com.example.cromite").expect("drop");
        let _ = std::fs::remove_dir_all(&path);
    }

    #[test]
    fn companions_and_known_ids_are_exempt_and_purged_from_disk_on_open() {
        let path = dir("companion-purge");
        let stale = UnsupportedBrowsers {
            browsers: vec![
                UnsupportedBrowser {
                    app_id: crate::hosts::NAMIDA_PACKAGE.to_owned(),
                    reason: i32::from(UnsupportedReason::Traffic),
                    noted_unix_ms: 1,
                },
                UnsupportedBrowser {
                    app_id: "com.chrisalexanderpop.lychnikon".to_owned(),
                    reason: i32::from(UnsupportedReason::Screen),
                    noted_unix_ms: 2,
                },
                UnsupportedBrowser {
                    app_id: "com.example.cromite".to_owned(),
                    reason: i32::from(UnsupportedReason::Engine),
                    noted_unix_ms: 3,
                },
            ],
        };
        std::fs::write(path.join(FILE), stale.encode_to_vec()).expect("seed file");
        std::fs::write(
            path.join(WATCH_FILE),
            format!(
                "{}\t1\t0\t\tyoutube.com,ytimg.com\ncom.example.other\t1\t0\t\ta.test\n",
                crate::hosts::NAMIDA_PACKAGE
            ),
        )
        .expect("seed watch");

        let mut store = Store::empty();
        store.open(path.clone(), std::iter::empty());
        assert_eq!(store.ids(), vec!["com.example.cromite".to_owned()]);
        let persisted = read_file(&path);
        assert_eq!(persisted.browsers.len(), 1);
        assert_eq!(persisted.browsers[0].app_id, "com.example.cromite");
        let persisted_watch = read_watch(&path);
        assert!(!persisted_watch.contains_key(crate::hosts::NAMIDA_PACKAGE));
        assert!(persisted_watch.contains_key("com.example.other"));

        // Future screen, traffic, and explicit engine/links notes ignore companion apps.
        assert!(!store.note_screen(crate::hosts::NAMIDA_PACKAGE, &[], &[], true, 10));
        for index in 0..35 {
            assert!(!store.note_traffic(
                crate::hosts::NAMIDA_PACKAGE,
                &format!("host{index}.example"),
                11,
            ));
        }
        assert!(!store.remember(crate::hosts::NAMIDA_PACKAGE, UnsupportedReason::Engine, 12));
        assert!(!store.saved(crate::hosts::NAMIDA_PACKAGE));

        // Re-opening on the same directory with a newly known app purges it from memory and disk.
        store.open(path.clone(), ["com.example.cromite".to_owned()]);
        assert_eq!(store.ids().len(), 0);
        assert_eq!(read_file(&path).browsers.len(), 0);
        let _ = std::fs::remove_dir_all(&path);
    }
}
