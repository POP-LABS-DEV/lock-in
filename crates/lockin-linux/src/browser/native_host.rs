//! Browser native-messaging hub: authoritative `/proc/<pid>/exe` browser identification,
//! `BrowserRegistrations` heartbeat store, `CapabilityReport` cache, `PolicyPush` builder,
//! `PageCheck` evaluation via `lockin_ffi::browser_page_check`, and `ViewportCaptureRequest` bridge.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lockin_proto::browser::v1::{
    BrowserProxyReport, BrowserRegistration, BrowserRegistrations, BrowserStatus, BrowserWelcome,
    CapabilityReport, ExtensionToHost, HostToExtension, PageCheckResult, PolicyPush,
    ScreenBlockRequest, ViewportCaptureRequest, ViewportCaptureResult, extension_to_host,
    host_to_extension,
};
use lockin_proto::buddy::v1::PartnershipStatus;
use lockin_proto::common::v1::Platform;
use lockin_proto::policy::v1::{
    EvalContext, Event, HitSource, SelectorHit, Verdict, event as event_kind,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use tokio::sync::{mpsc, oneshot};

const REGISTRATIONS_FILE: &str = "browser-registrations.pb";
const BUDDY_VAULT_FILE: &str = "synced-buddy-vault.pb";
const BUDDY_SIGNERS_FILE: &str = "buddy-signers";
const BUDDY_BROWSING_DEDUP_MS: i64 = 15_000;
const HEARTBEAT_SECONDS: i32 = 15;

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
    ctime: i64,
    ctime_nsec: i64,
}

impl FileStamp {
    fn of(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        Some(Self {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            mtime: meta.mtime(),
            mtime_nsec: meta.mtime_nsec(),
            ctime: meta.ctime(),
            ctime_nsec: meta.ctime_nsec(),
        })
    }
}

/// Authoritatively maps a parent browser executable path & cgroup to a canonical Linux `app_id`.
#[must_use]
pub fn resolve_browser_app_id(exe_path: &str, cgroup: &str, reported_app_id: &str) -> String {
    let exe_lower = Path::new(exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(exe_path)
        .to_ascii_lowercase();
    let cg_lower = cgroup.to_ascii_lowercase();
    let checks: &[(&str, &str)] = &[
        ("zen-bin", "zen"),
        ("zen-browser", "zen"),
        ("zen-alpha", "zen"),
        ("zen-beta", "zen"),
        ("librewolf", "librewolf"),
        ("floorp", "floorp"),
        ("waterfox", "waterfox"),
        ("firefox", "firefox"),
        ("brave", "brave-browser"),
        ("vivaldi", "vivaldi-stable"),
        ("msedge", "microsoft-edge"),
        ("chromium", "chromium"),
        ("chrome", "google-chrome"),
        ("opera", "opera"),
        ("epiphany", "epiphany"),
    ];
    for (needle, app_id) in checks {
        if exe_lower.contains(needle) || cg_lower.contains(needle) {
            return (*app_id).to_owned();
        }
    }
    if exe_lower == "zen" {
        return "zen".to_owned();
    }
    if !reported_app_id.trim().is_empty() {
        return reported_app_id.trim().to_ascii_lowercase();
    }
    exe_lower
}

/// Active browser native-host session registry shared across IPC streams and screen watch.
#[derive(Clone, Default)]
pub struct BrowserHub {
    inner: Arc<Mutex<BrowserHubInner>>,
}

#[derive(Default)]
struct BrowserHubInner {
    state_dir: PathBuf,
    registrations: HashMap<String, BrowserRegistration>,
    capabilities: HashMap<String, CapabilityReport>,
    proxy_reports: HashMap<String, BrowserProxyReport>,
    senders: HashMap<String, mpsc::Sender<HostToExtension>>,
    pending_captures: HashMap<String, oneshot::Sender<ViewportCaptureResult>>,
    /// Buffered 5s browser foreground ticks keyed by `(app_id, normalized_host, local_hour)`.
    pending_usage: HashMap<(String, String, i64), (i64, i64)>,
    /// Cached buddy browsing visibility check keyed by `(vault_stamp, signers_stamp)`.
    browsing_visibility_cache: Option<(Option<FileStamp>, Option<FileStamp>, bool)>,
    /// Last `(app_id, url, timestamp)` enqueued into the buddy browsing outbox.
    last_buddy_browsing: Option<(String, String, i64)>,
    capture_seq: u64,
    latched_dirty: bool,
}

struct PendingCapture<'a> {
    hub: &'a BrowserHub,
    id: &'a str,
}

impl Drop for PendingCapture<'_> {
    fn drop(&mut self) {
        self.hub
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_captures
            .remove(self.id);
    }
}

impl BrowserHub {
    #[must_use]
    pub fn open(state_dir: &Path) -> Self {
        let mut inner = BrowserHubInner {
            state_dir: state_dir.to_path_buf(),
            ..BrowserHubInner::default()
        };
        if let Ok(bytes) = fs::read(state_dir.join(REGISTRATIONS_FILE))
            && let Ok(list) = BrowserRegistrations::decode(bytes.as_slice())
        {
            for reg in list.browsers {
                inner.registrations.insert(reg.app_id.clone(), reg);
            }
        }
        Self {
            inner: Arc::new(Mutex::new(inner)),
        }
    }

    pub fn register_sender(&self, app_id: &str, tx: mpsc::Sender<HostToExtension>) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.capabilities.remove(app_id);
        guard.senders.insert(app_id.to_owned(), tx);
    }

    /// Returns true if a browser extension for `app_id` currently has a live native-host stream.
    #[must_use]
    pub fn is_connected(&self, app_id: &str) -> bool {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.senders.get(app_id).is_some_and(|tx| !tx.is_closed())
    }

    pub fn unregister_sender(&self, app_id: &str, tx: &mpsc::Sender<HostToExtension>) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_current = guard
            .senders
            .get(app_id)
            .is_some_and(|cur| cur.same_channel(tx));
        if !is_current {
            return;
        }
        guard.senders.remove(app_id);
        guard.capabilities.remove(app_id);
        tracing::info!(app_id, "browser extension disconnected");
        if let Some(reg) = guard.registrations.get_mut(app_id) {
            reg.status = i32::from(BrowserStatus::Stale);
            let payload = BrowserRegistrations {
                browsers: guard.registrations.values().cloned().collect(),
            }
            .encode_to_vec();
            let _ = fs::create_dir_all(&guard.state_dir);
            let _ = fs::write(guard.state_dir.join(REGISTRATIONS_FILE), payload);
        }
    }

    /// Handles one inbound `ExtensionToHost` message and returns an optional immediate reply.
    pub fn handle_message(
        &self,
        resolved_app_id: &str,
        device_id: &str,
        bundle_bytes: &[u8],
        msg: ExtensionToHost,
        now_unix_ms: i64,
        night_cover: bool,
    ) -> Option<HostToExtension> {
        let req_id = msg.request_id.clone();
        match msg.kind? {
            extension_to_host::Kind::Hello(hello) => {
                let app_id = if resolved_app_id.is_empty() {
                    hello.app_id
                } else {
                    resolved_app_id.to_owned()
                };
                tracing::info!(
                    app_id = %app_id,
                    version = %hello.extension_version,
                    "browser extension connected"
                );
                self.touch_registration(&app_id, &hello.extension_version, now_unix_ms, None);
                Some(HostToExtension {
                    request_id: req_id,
                    kind: Some(host_to_extension::Kind::Welcome(BrowserWelcome {
                        device_id: device_id.to_owned(),
                        heartbeat_seconds: HEARTBEAT_SECONDS,
                    })),
                })
            }
            extension_to_host::Kind::Heartbeat(_) => {
                self.touch_registration(resolved_app_id, "", now_unix_ms, None);
                self.apply_proxy_gate(resolved_app_id, bundle_bytes);
                None
            }
            extension_to_host::Kind::PolicyPull(_) => {
                let push = build_policy_push_in(&self.state_dir(), bundle_bytes);
                Some(HostToExtension {
                    request_id: req_id,
                    kind: Some(host_to_extension::Kind::PolicyPush(push)),
                })
            }
            extension_to_host::Kind::NightRouteRequest(_) => {
                if let Some(session) = crate::window::session_env::GraphicalSession::discover(None)
                {
                    let _ = crate::window::hyprland::build_session_cmd(
                        &session,
                        "lockin",
                        &["--route=/rules/night"],
                    )
                    .spawn();
                }
                None
            }
            extension_to_host::Kind::PageCheck(check) => {
                let verdict = evaluate_page_check(
                    &self.state_dir(),
                    bundle_bytes,
                    device_id,
                    resolved_app_id,
                    &check.url,
                    &check.page_selectors,
                    now_unix_ms,
                    night_cover,
                );
                Some(HostToExtension {
                    request_id: req_id,
                    kind: Some(host_to_extension::Kind::PageCheckResult(PageCheckResult {
                        verdict: Some(verdict),
                    })),
                })
            }
            extension_to_host::Kind::AppSignal(report) => {
                record_app_signal(&self.state_dir(), bundle_bytes, &report, now_unix_ms);
                None
            }
            extension_to_host::Kind::FrontendDetected(det) => {
                let state_dir = self.state_dir();
                if let Ok(true) = lockin_ffi::domain_profiles::record_frontend_detection(
                    state_dir.to_string_lossy().into_owned(),
                    det.host,
                    det.service_id,
                    det.frontend,
                    now_unix_ms,
                ) {
                    self.inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .latched_dirty = true;
                }
                let verdict = evaluate_page_check(
                    &state_dir,
                    bundle_bytes,
                    device_id,
                    resolved_app_id,
                    &det.url,
                    &[],
                    now_unix_ms,
                    night_cover,
                );
                Some(HostToExtension {
                    request_id: req_id,
                    kind: Some(host_to_extension::Kind::PageCheckResult(PageCheckResult {
                        verdict: Some(verdict),
                    })),
                })
            }
            extension_to_host::Kind::CapabilityReport(report) => {
                self.touch_registration(
                    resolved_app_id,
                    &report.extension_version,
                    now_unix_ms,
                    Some(&report),
                );
                let mut guard = self
                    .inner
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard
                    .capabilities
                    .insert(resolved_app_id.to_owned(), report);
                None
            }
            extension_to_host::Kind::Usage(usage) => {
                if !usage.is_private {
                    if usage.foreground_ms > 0 {
                        self.buffer_usage(
                            resolved_app_id,
                            &usage.host,
                            usage.foreground_ms,
                            now_unix_ms,
                        );
                    }
                    let url = format!("https://{}{}", usage.host, usage.path);
                    let at_unix_ms = usage.at_unix_ms.max(now_unix_ms);
                    if self.should_enqueue_buddy_browsing(resolved_app_id, &url, at_unix_ms) {
                        let _ = lockin_ffi::browsing::enqueue_buddy_browsing(
                            self.state_dir().to_string_lossy().into_owned(),
                            resolved_app_id.to_owned(),
                            url,
                            i32::from(lockin_proto::activity::v1::BrowsingEntryKind::PageVisit),
                            at_unix_ms,
                        );
                    }
                }
                None
            }
            extension_to_host::Kind::ViewportCaptureResult(res) => {
                let mut guard = self
                    .inner
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(tx) = guard.pending_captures.remove(&req_id) {
                    let _ = tx.send(res);
                }
                None
            }
            extension_to_host::Kind::ProxyReport(report) => {
                self.note_proxy_report(resolved_app_id, report, bundle_bytes);
                None
            }
            extension_to_host::Kind::NetworkControl(_)
            | extension_to_host::Kind::Media(_)
            | extension_to_host::Kind::ActionStatus(_)
            | extension_to_host::Kind::ScreenBlockResult(_)
            | extension_to_host::Kind::PageBlockResult(_) => None,
        }
    }

    fn buddy_browsing_visibility_active(&self) -> bool {
        let state_dir = self.state_dir();
        let vault_stamp = FileStamp::of(&state_dir.join(BUDDY_VAULT_FILE));
        let signers_stamp = FileStamp::of(&state_dir.join(BUDDY_SIGNERS_FILE));
        {
            let guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((cached_vault, cached_signers, active)) = guard.browsing_visibility_cache
                && cached_vault == vault_stamp
                && cached_signers == signers_stamp
            {
                return active;
            }
        }
        let active = compute_buddy_browsing_visibility(&state_dir, vault_stamp, signers_stamp);
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.browsing_visibility_cache = Some((vault_stamp, signers_stamp, active));
        active
    }

    fn should_enqueue_buddy_browsing(&self, app_id: &str, url: &str, at_unix_ms: i64) -> bool {
        if !self.buddy_browsing_visibility_active() {
            return false;
        }
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((last_app, last_url, last_at)) = guard.last_buddy_browsing.as_ref()
            && last_app == app_id
            && last_url == url
            && at_unix_ms >= *last_at
            && at_unix_ms.saturating_sub(*last_at) <= BUDDY_BROWSING_DEDUP_MS
        {
            return false;
        }
        guard.last_buddy_browsing = Some((app_id.to_owned(), url.to_owned(), at_unix_ms));
        true
    }

    fn buffer_usage(&self, app_id: &str, host: &str, foreground_ms: i64, now_unix_ms: i64) {
        if foreground_ms <= 0 {
            return;
        }
        let Some(host) = crate::window::usage_log::normalize_browser_host(host) else {
            return;
        };
        let app_id = app_id.trim().to_ascii_lowercase();
        let offset = crate::ipc::DaemonState::local_utc_offset_minutes();
        let local = now_unix_ms.saturating_add(i64::from(offset).saturating_mul(60_000));
        let hour = local.div_euclid(3_600_000);
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = guard
            .pending_usage
            .entry((app_id, host, hour))
            .or_insert((0, now_unix_ms));
        entry.0 = entry.0.saturating_add(foreground_ms);
        entry.1 = entry.1.max(now_unix_ms);
    }

    /// Drains all buffered browser foreground ticks for batched persistence.
    #[must_use]
    pub fn drain_pending_usage(&self) -> Vec<crate::window::usage_log::BrowserUsageSample> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.pending_usage.is_empty() {
            return Vec::new();
        }
        let mut drained: Vec<_> = guard
            .pending_usage
            .drain()
            .map(|((app_id, host, _), (foreground_ms, at_unix_ms))| {
                crate::window::usage_log::BrowserUsageSample {
                    app_id,
                    host,
                    foreground_ms,
                    at_unix_ms,
                }
            })
            .collect();
        drained.sort_by_key(|sample| sample.at_unix_ms);
        drained
    }

    /// Flushes any buffered browser foreground ticks to `activity.pb` using `bundle`.
    pub fn flush_pending_usage(&self, bundle: &PolicyBundle, now_unix_ms: i64) {
        let batch = self.drain_pending_usage();
        if batch.is_empty() {
            return;
        }
        let state_dir = self.state_dir();
        let offset = crate::ipc::DaemonState::local_utc_offset_minutes();
        if let Err(err) = crate::window::usage_log::record_browser_samples_with_bundle(
            &state_dir,
            &batch,
            bundle,
            now_unix_ms,
            offset,
        ) {
            tracing::warn!(error = %err, "batched browser usage samples were not saved");
        }
    }

    fn note_proxy_report(&self, app_id: &str, report: BrowserProxyReport, bundle_bytes: &[u8]) {
        if app_id.is_empty() {
            return;
        }
        {
            let mut guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.proxy_reports.insert(app_id.to_owned(), report);
        }
        self.apply_proxy_gate(app_id, bundle_bytes);
    }

    fn apply_proxy_gate(&self, app_id: &str, bundle_bytes: &[u8]) {
        if app_id.is_empty() {
            return;
        }
        let block_on = browser_vpn_block_on(bundle_bytes);
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let blocked = block_on
            && guard.proxy_reports.get(app_id).is_some_and(|report| {
                report.controlled_by_other || !report.proxy_extension_ids.is_empty()
            });
        let live = guard.senders.get(app_id).is_some_and(|tx| !tx.is_closed());
        if let Some(entry) = guard.registrations.get_mut(app_id) {
            if blocked {
                entry.status = i32::from(BrowserStatus::Stale);
            } else if live {
                entry.status = i32::from(BrowserStatus::Connected);
            }
        }
        let payload = BrowserRegistrations {
            browsers: guard.registrations.values().cloned().collect(),
        }
        .encode_to_vec();
        let _ = fs::create_dir_all(&guard.state_dir);
        let _ = fs::write(guard.state_dir.join(REGISTRATIONS_FILE), payload);
    }

    /// Returns and clears whether a newly latched alt-frontend requires a policy/network refresh.
    #[must_use]
    pub fn take_latched_dirty(&self) -> bool {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut guard.latched_dirty)
    }

    /// Broadcasts an updated `PolicyPush` to every connected browser extension.
    pub async fn broadcast_policy(&self, bundle_bytes: &[u8]) {
        let push = build_policy_push_in(&self.state_dir(), bundle_bytes);
        let senders: Vec<mpsc::Sender<HostToExtension>> = {
            let guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.senders.values().cloned().collect()
        };
        for tx in senders {
            let _ = tx
                .send(HostToExtension {
                    request_id: String::new(),
                    kind: Some(host_to_extension::Kind::PolicyPush(push.clone())),
                })
                .await;
        }
    }

    /// Ask connected browsers to recheck open tabs without changing the saved bundle.
    pub fn broadcast_night_recheck(&self) {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for tx in guard.senders.values() {
            let _ = tx.try_send(HostToExtension {
                request_id: String::new(),
                kind: Some(host_to_extension::Kind::NightRecheck(
                    lockin_proto::browser::v1::NightRecheck {},
                )),
            });
        }
    }

    /// Requests a viewport capture from a connected browser extension (preferred over desktop grab).
    pub async fn request_viewport_capture(
        &self,
        app_id: &str,
        max_edge_px: i32,
        jpeg_quality: i32,
    ) -> Option<(String, ViewportCaptureResult)> {
        let (tx, req_id, rx) = {
            let mut guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let tx = guard.senders.get(app_id)?.clone();
            guard.capture_seq = guard.capture_seq.saturating_add(1);
            let req_id = format!("vp-{}", guard.capture_seq);
            let (otx, orx) = oneshot::channel();
            guard.pending_captures.insert(req_id.clone(), otx);
            (tx, req_id, orx)
        };
        let res = {
            let _pending = PendingCapture {
                hub: self,
                id: &req_id,
            };
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                tx.send(HostToExtension {
                    request_id: req_id.clone(),
                    kind: Some(host_to_extension::Kind::ViewportCapture(
                        ViewportCaptureRequest {
                            tab_hint: 0,
                            max_edge_px,
                            jpeg_quality,
                        },
                    )),
                })
                .await
                .ok()?;
                rx.await.ok()
            })
            .await
            .ok()??
        };
        Some((req_id, res))
    }

    /// Redirects the offending browser tab to the extension's `blocked.html` page.
    pub async fn send_screen_block(
        &self,
        app_id: &str,
        viewport_request_id: &str,
        flow_id: &str,
        headline: &str,
        detail: &str,
    ) -> bool {
        let tx = {
            let guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.senders.get(app_id).cloned()
        };
        let Some(tx) = tx else {
            return false;
        };
        tx.send(HostToExtension {
            request_id: String::new(),
            kind: Some(host_to_extension::Kind::ScreenBlock(ScreenBlockRequest {
                viewport_request_id: viewport_request_id.to_owned(),
                flow_id: flow_id.to_owned(),
                headline: headline.to_owned(),
                detail: detail.to_owned(),
            })),
        })
        .await
        .is_ok()
    }

    /// Returns encoded `BrowserRegistrations` protobuf marking stale heartbeats (> 45s).
    #[must_use]
    pub fn registrations_bytes(&self, now_unix_ms: i64) -> Vec<u8> {
        self.registrations_bytes_opt(now_unix_ms, false)
    }

    /// Like [`Self::registrations_bytes`], but when `freeze_heartbeat_stale` is set (session
    /// locked), Connected rows are left Connected even if heartbeats paused — Firefox/Zen
    /// often throttle extension timers under hyprlock without uninstalling the extension.
    #[must_use]
    pub fn registrations_bytes_opt(
        &self,
        now_unix_ms: i64,
        freeze_heartbeat_stale: bool,
    ) -> Vec<u8> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let browsers = guard
            .registrations
            .values()
            .cloned()
            .map(|mut reg| {
                let stale_ms = i64::from(reg.heartbeat_seconds.max(HEARTBEAT_SECONDS)) * 3_000;
                if !freeze_heartbeat_stale
                    && reg.status == i32::from(BrowserStatus::Connected)
                    && now_unix_ms.saturating_sub(reg.last_heartbeat_unix_ms) > stale_ms
                {
                    reg.status = i32::from(BrowserStatus::Stale);
                }
                reg
            })
            .collect();
        BrowserRegistrations { browsers }.encode_to_vec()
    }

    /// Returns encoded `CapabilityReport` for `app_id`, or empty bytes if none reported yet.
    #[must_use]
    pub fn capabilities_bytes(&self, app_id: &str) -> Vec<u8> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .capabilities
            .get(app_id)
            .map(Message::encode_to_vec)
            .unwrap_or_default()
    }

    /// Only a live extension that understands reversible Night covers can own tabs.
    pub fn night_registrations_bytes(&self, registrations: &[u8]) -> Vec<u8> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut regs = BrowserRegistrations::decode(registrations).unwrap_or_default();
        regs.browsers.retain(|row| {
            guard
                .senders
                .get(&row.app_id)
                .is_some_and(|tx| !tx.is_closed())
                && guard
                    .capabilities
                    .get(&row.app_id)
                    .is_some_and(|report| report.night_cover)
        });
        regs.encode_to_vec()
    }

    fn state_dir(&self) -> PathBuf {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .state_dir
            .clone()
    }

    fn touch_registration(
        &self,
        app_id: &str,
        version: &str,
        now_unix_ms: i64,
        caps: Option<&CapabilityReport>,
    ) {
        if app_id.is_empty() {
            return;
        }
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = guard
            .registrations
            .entry(app_id.to_owned())
            .or_insert_with(|| BrowserRegistration {
                app_id: app_id.to_owned(),
                heartbeat_seconds: HEARTBEAT_SECONDS,
                ..BrowserRegistration::default()
            });
        entry.status = i32::from(BrowserStatus::Connected);
        entry.last_heartbeat_unix_ms = now_unix_ms;
        if !version.is_empty() {
            entry.extension_version = version.to_owned();
        }
        if let Some(c) = caps {
            entry.private_browsing_supported = c.private_browsing_supported;
            entry.private_browsing_granted = c.private_browsing_granted;
        }
        let payload = BrowserRegistrations {
            browsers: guard.registrations.values().cloned().collect(),
        }
        .encode_to_vec();
        let _ = fs::create_dir_all(&guard.state_dir);
        let _ = fs::write(guard.state_dir.join(REGISTRATIONS_FILE), payload);
    }
}

/// Builds a `PolicyPush` payload containing web-relevant flows & safe-search flags.
#[must_use]
pub fn build_policy_push(bundle_bytes: &[u8]) -> PolicyPush {
    build_policy_push_in(Path::new(""), bundle_bytes)
}

/// Builds a `PolicyPush` payload including synced/latched `service_hosts` from `state_dir`.
#[must_use]
pub fn build_policy_push_in(state_dir: &Path, bundle_bytes: &[u8]) -> PolicyPush {
    let bundle = PolicyBundle::decode(bundle_bytes).unwrap_or_default();
    let service_hosts = if state_dir.as_os_str().is_empty() {
        Vec::new()
    } else {
        lockin_ffi::alt_frontends::policy_push_service_hosts(state_dir, &bundle)
    };
    let locked = lockin_ffi::flows::protection_active(bundle.commitment.as_ref());
    let now_unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    let web_app_packs = lockin_ffi::browser_packs::project_web_app_packs(&bundle);
    let page_actions = lockin_ffi::browser_packs::project_page_actions(&bundle, now_unix_ms);
    let web = bundle.web.as_ref();
    let flows = bundle
        .flows
        .iter()
        .filter(|f| lockin_ffi::browser_packs::flow_is_browser_relevant(f, &bundle))
        .cloned()
        .collect();
    PolicyPush {
        revision: bundle.revision,
        flows,
        locked,
        force_safe_search: web.is_some_and(|w| w.force_safe_search),
        youtube_restricted_mode: web.is_some_and(|w| w.youtube_restricted_mode),
        require_private_browsing: web.is_some_and(|w| w.require_private_browsing),
        page_actions,
        service_hosts,
        web_app_packs,
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_page_check(
    state_dir: &Path,
    bundle_bytes: &[u8],
    device_id: &str,
    app_id: &str,
    url: &str,
    page_selectors: &[lockin_proto::extension::v1::SelectorRef],
    now_unix_ms: i64,
    night_cover: bool,
) -> Verdict {
    let bundle = PolicyBundle::decode(bundle_bytes).ok();
    let mut selectors = Vec::new();
    if let Some((host, path)) = page_host_and_path(url) {
        selectors.push(lockin_proto::extension::v1::SelectorRef {
            extension_id: "lockin.builtin.web".to_owned(),
            kind: "host".to_owned(),
            key: host.clone(),
            params: [("path".to_owned(), path.to_owned())].into(),
            ..Default::default()
        });
        selectors
            .extend(lockin_runtime::services::ServiceCatalog::global().host_alias_selectors(&host));
    }
    selectors.push(lockin_proto::extension::v1::SelectorRef {
        extension_id: "lockin.builtin.web".to_owned(),
        kind: "url".to_owned(),
        key: url.to_owned(),
        ..lockin_proto::extension::v1::SelectorRef::default()
    });
    if let Some(b) = &bundle {
        selectors.extend(lockin_ffi::browser_packs::web_url_pack_selectors(b, url));
    }
    for extra in page_selectors {
        if extra.extension_id.is_empty() || extra.kind.is_empty() || extra.key.is_empty() {
            continue;
        }
        // If DOM extraction resolved a concrete key, drop any __unknown__ placeholder for the same pair.
        if extra.key != lockin_ffi::browser_packs::UNKNOWN_SURFACE {
            selectors.retain(|s| {
                !(s.extension_id == extra.extension_id
                    && s.kind == extra.kind
                    && s.key == lockin_ffi::browser_packs::UNKNOWN_SURFACE)
            });
        }
        if !selectors.iter().any(|s| {
            s.extension_id == extra.extension_id
                && s.kind == extra.kind
                && s.key.eq_ignore_ascii_case(&extra.key)
        }) {
            selectors.push(extra.clone());
        }
    }
    let sync_store = lockin_sync::store::SyncStore::new(state_dir);
    let runtime = sync_store.load_runtime_state();
    let signals = lockin_sync::state_merge::effective_signals(
        &runtime,
        now_unix_ms,
        crate::ipc::DaemonState::local_utc_offset_minutes(),
    );
    let usage = lockin_sync::state_merge::combined_usage_counters(&sync_store.load_day_usage());
    let day_starts_minute = bundle
        .as_ref()
        .and_then(|b| b.settings.as_ref())
        .map_or(0, |s| s.day_starts_minute);
    let offset = crate::ipc::DaemonState::local_utc_offset_minutes();
    let mut grants = crate::screen::with_block_releases(
        runtime.active_grants,
        &state_dir.to_string_lossy(),
        now_unix_ms,
    );
    grants.extend(lockin_ffi::night_contract::effect_grants(
        &state_dir.to_string_lossy(),
        now_unix_ms,
        offset,
    ));
    let ctx = EvalContext {
        now_unix_ms,
        trusted_unix_ms: crate::ipc::DaemonState::trusted_unix_ms_for(
            &state_dir.to_string_lossy(),
            now_unix_ms,
        ),
        utc_offset_minutes: offset,
        day_starts_minute,
        signals,
        usage,
        grants,
        lockouts: runtime.lockouts,
        strikes: runtime.strikes,
        device_id: device_id.to_owned(),
        platform: i32::from(Platform::Linux),
        ..EvalContext::default()
    };
    let event = Event {
        at_unix_ms: now_unix_ms,
        kind: Some(event_kind::Kind::Hit(SelectorHit {
            selectors,
            app_id: app_id.to_owned(),
            source: i32::from(HitSource::Browser),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    if let Some(hold) = bundle
        .as_ref()
        .and_then(|bundle| crate::screen::holds::active(state_dir, bundle, &ctx, &event))
    {
        return hold;
    }
    let bundle_bytes = if !night_cover && let Some(mut bundle) = bundle.clone() {
        // An older extension would redirect a blocked tab and discard its state.
        bundle
            .flows
            .retain(|flow| !flow.tags.iter().any(|tag| tag == "night-device-site"));
        bundle.night_plans.clear();
        bundle.encode_to_vec()
    } else {
        bundle_bytes.to_vec()
    };
    let mut verdict = lockin_ffi::browser_page_check(
        state_dir.to_string_lossy().into_owned(),
        bundle_bytes,
        ctx.encode_to_vec(),
        event.encode_to_vec(),
    )
    .ok()
    .and_then(|bytes| Verdict::decode(bytes.as_slice()).ok())
    .unwrap_or_default();
    if let Some(bundle) = &bundle {
        lockin_ffi::night_contract::describe_block(bundle, now_unix_ms, offset, &mut verdict);
    }
    verdict
}

fn record_app_signal(
    state_dir: &Path,
    bundle_bytes: &[u8],
    report: &lockin_proto::browser::v1::AppSignalReport,
    now_unix_ms: i64,
) {
    use lockin_proto::common::v1::{Value as ProtoValue, value};
    use lockin_proto::extension::v1::SignalValue;

    if report.extension_id.is_empty() {
        return;
    }
    let observed_at = report.at_unix_ms.max(now_unix_ms);
    let expires_at = if report.active {
        observed_at.saturating_add(30_000)
    } else {
        0
    };
    let prefix = report.signal_prefix.as_str();
    let in_call_id = format!("{prefix}in_call");
    let minutes_today_id = format!("{prefix}call_minutes_today");
    let session_minutes_id = format!("{prefix}call_session_minutes");
    let target_id = format!("{prefix}call_target");

    let sync_store = lockin_sync::store::SyncStore::new(state_dir);
    let mut runtime = sync_store.load_runtime_state();
    let day_starts_minute = PolicyBundle::decode(bundle_bytes)
        .ok()
        .and_then(|b| b.settings)
        .map_or(0, |s| s.day_starts_minute);
    let offset_min = crate::ipc::DaemonState::local_utc_offset_minutes();
    let day_index = |ts_ms: i64| -> i64 {
        let local_min = ts_ms / 60_000 + i64::from(offset_min) - i64::from(day_starts_minute);
        local_min.div_euclid(1_440)
    };
    let today = day_index(observed_at);

    let prev_today = runtime
        .signals
        .iter()
        .find(|s| s.extension_id == report.extension_id && s.signal_id == minutes_today_id)
        .filter(|s| day_index(s.observed_at_unix_ms) == today)
        .and_then(|s| match s.value.as_ref().and_then(|v| v.kind.as_ref()) {
            Some(value::Kind::DoubleValue(n)) => Some(*n),
            _ => None,
        })
        .unwrap_or(0.0);
    let prev_session = runtime
        .signals
        .iter()
        .find(|s| s.extension_id == report.extension_id && s.signal_id == session_minutes_id)
        .filter(|s| observed_at.saturating_sub(s.observed_at_unix_ms) <= 30_000)
        .and_then(|s| match s.value.as_ref().and_then(|v| v.kind.as_ref()) {
            Some(value::Kind::DoubleValue(n)) => Some(*n),
            _ => None,
        })
        .unwrap_or(0.0);

    let delta_min = if report.active && report.elapsed_ms > 0 {
        f64::from(u32::try_from(report.elapsed_ms.clamp(0, 60_000)).unwrap_or(0)) / 60_000.0
    } else {
        0.0
    };
    let next_today = prev_today + delta_min;
    let next_session = if report.active {
        prev_session + delta_min
    } else {
        0.0
    };

    let upsert =
        |signals: &mut Vec<SignalValue>, sig_id: String, kind: value::Kind, exp_ms: i64| {
            signals.retain(|s| !(s.extension_id == report.extension_id && s.signal_id == sig_id));
            signals.push(SignalValue {
                extension_id: report.extension_id.clone(),
                signal_id: sig_id,
                key: String::new(),
                value: Some(ProtoValue { kind: Some(kind) }),
                observed_at_unix_ms: observed_at,
                expires_at_unix_ms: exp_ms,
            });
        };

    upsert(
        &mut runtime.signals,
        in_call_id,
        value::Kind::BoolValue(report.active),
        expires_at,
    );
    upsert(
        &mut runtime.signals,
        minutes_today_id,
        value::Kind::DoubleValue(next_today),
        0,
    );
    upsert(
        &mut runtime.signals,
        session_minutes_id,
        value::Kind::DoubleValue(next_session),
        expires_at,
    );
    if !report.target.is_empty() || !report.active {
        upsert(
            &mut runtime.signals,
            target_id,
            value::Kind::StringValue(if report.active {
                report.target.clone()
            } else {
                String::new()
            }),
            expires_at,
        );
    }
    let _ = sync_store.save_runtime_state(&runtime);
}

fn page_host_and_path(url: &str) -> Option<(String, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let host = authority.rsplit('@').next()?.split(':').next()?;
    let host = lockin_netcore::canonical_host(host.trim_end_matches('.'))?;
    let path = if tail.starts_with('/') {
        tail.split(['?', '#']).next().unwrap_or("/")
    } else {
        "/"
    };
    Some((host, path))
}

fn compute_buddy_browsing_visibility(
    state_dir: &Path,
    vault_stamp: Option<FileStamp>,
    signers_stamp: Option<FileStamp>,
) -> bool {
    if vault_stamp.is_some() {
        let vault = lockin_sync::store::SyncStore::new(state_dir).load_buddy_vault();
        if !vault.links.is_empty() {
            return vault.links.iter().any(|link| {
                link.status() != PartnershipStatus::Unlinked
                    && link
                        .sharing
                        .as_ref()
                        .is_some_and(|policy| policy.browsing_and_searches)
            });
        }
    }
    if signers_stamp.is_some()
        && let Ok(bytes) = fs::read(state_dir.join(BUDDY_SIGNERS_FILE))
        && bytes.len() >= 6
        && &bytes[..4] == b"LBS1"
    {
        return u16::from_le_bytes([bytes[4], bytes[5]]) > 0;
    }
    false
}

fn browser_vpn_block_on(bundle_bytes: &[u8]) -> bool {
    let bundle = PolicyBundle::decode(bundle_bytes).unwrap_or_default();
    let Some(commitment) = bundle.commitment.as_ref() else {
        return false;
    };
    commitment
        .levels
        .iter()
        .find(|level| level.id == commitment.active_level_id)
        .and_then(|level| level.protections.as_ref())
        .and_then(|protections| protections.network)
        .is_some_and(|network| network.block_browser_vpn_extensions)
}

impl BrowserHub {
    #[cfg(test)]
    fn registration_status(&self, app_id: &str) -> Option<i32> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.registrations.get(app_id).map(|entry| entry.status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancelling_viewport_capture_removes_the_pending_request() {
        let hub = BrowserHub::default();
        let (tx, mut rx) = mpsc::channel(1);
        hub.register_sender("zen", tx);
        let browser = hub.clone();
        let task =
            tokio::spawn(async move { browser.request_viewport_capture("zen", 640, 75).await });
        let request = rx.recv().await.unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(
            !hub.inner
                .lock()
                .unwrap()
                .pending_captures
                .contains_key(&request.request_id)
        );
    }

    #[test]
    fn page_checks_match_curated_hosts_outside_the_service_catalog() {
        use lockin_proto::extension::v1::{ExtensionManifest, InstalledExtension, SelectorRef};
        use lockin_proto::policy::v1::{Decision, Flow};

        let dir = tempfile::tempdir().expect("state dir");
        let lists = dir.path().join("site-lists");
        std::fs::create_dir(&lists).expect("list dir");
        std::fs::write(
            lists.join("anime-sites.idx"),
            lockin_netcore::encode_hosts(&["anime.example".to_owned()]),
        )
        .expect("index");
        let list_id = "lock-in.extension.list.anime-sites";
        let bundle = PolicyBundle {
            flows: vec![Flow {
                id: "apps-and-sites".to_owned(),
                enabled: true,
                selects: vec![SelectorRef {
                    extension_id: list_id.to_owned(),
                    kind: "list".to_owned(),
                    key: "anime-sites".to_owned(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            extensions: vec![InstalledExtension {
                enabled: true,
                manifest: Some(ExtensionManifest {
                    id: list_id.to_owned(),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        }
        .encode_to_vec();
        let page =
            |url| evaluate_page_check(dir.path(), &bundle, "test", "zen", url, &[], 1_000, false);
        let blocked = page("https://WATCH.Anime.Example.:443/show?x=1");
        assert_eq!(blocked.decision(), Decision::Block);
        assert_eq!(blocked.flow_id, "apps-and-sites");
        assert_eq!(
            page("https://not-anime.example/").decision(),
            Decision::Allow
        );
    }

    #[test]
    fn night_page_checks_use_live_local_occurrence_and_require_a_reversible_cover() {
        use lockin_proto::extension::v1::SelectorRef;
        use lockin_proto::night::v1::{NightDeviceSetup, NightPlan, NightTargetMode};
        use lockin_proto::policy::v1::{Decision, Flow, response_step};

        const MINUTE: i64 = 60_000;
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().to_str().unwrap();
        let device_id = lockin_ffi::sync_bridge::sync_device_id(files.to_owned()).unwrap();
        for plan in [
            NightPlan {
                id: "night".into(),
                schedule_only: true,
                shared_enabled: true,
                lights_out_minute: 22 * 60,
                wake_minute: 7 * 60,
                ..NightPlan::default()
            },
            NightPlan {
                id: format!("night@{device_id}"),
                device_setup: Some(NightDeviceSetup {
                    device_id: device_id.clone(),
                    schedule_id: "night".into(),
                    target_mode: NightTargetMode::BlockSelected.into(),
                    enabled: true,
                    sites: vec![SelectorRef {
                        extension_id: "lockin.builtin.web".into(),
                        kind: "host".into(),
                        key: "video.example".into(),
                        ..SelectorRef::default()
                    }],
                    ..NightDeviceSetup::default()
                }),
                ..NightPlan::default()
            },
        ] {
            lockin_ffi::bundle_store::apply_night_plan(files.to_owned(), plan.encode_to_vec())
                .unwrap();
        }
        let bundle = lockin_ffi::bundle_store::read_bundle(files.to_owned()).unwrap();
        assert_eq!(build_policy_push(&bundle).flows, Vec::<Flow>::new());
        let offset = crate::ipc::DaemonState::local_utc_offset_minutes();
        let bedtime = (22 * 60 - i64::from(offset)) * MINUTE;
        let wake = bedtime + 9 * 60 * MINUTE;
        let page = |now, capable| {
            evaluate_page_check(
                dir.path(),
                &bundle,
                &device_id,
                "firefox",
                "https://video.example/unsaved-draft",
                &[],
                now,
                capable,
            )
        };
        assert_eq!(page(bedtime - 1, true).decision(), Decision::Allow);
        assert_eq!(page(bedtime, false).decision(), Decision::Allow);
        let block = page(bedtime, true);
        assert_eq!(block.decision(), Decision::Block);
        assert_eq!(block.ends_at_unix_ms, wake);
        assert_eq!(
            block.explanation.unwrap().headline,
            "Night Contract is on until 7:00 AM"
        );
        assert!(matches!(
            block.step.unwrap().action,
            Some(response_step::Action::Block(action)) if !action.dismiss && !action.suspend_package
        ));
        assert_eq!(page(wake, true).decision(), Decision::Allow);
        lockin_ffi::night_contract::disarm_night(
            files.to_owned(),
            lockin_ffi::alarm::AlarmUnlock {
                passphrase: String::new(),
                sentence: String::new(),
                grant: Vec::new(),
                buddy_linked: false,
                now_unix_ms: bedtime + 1,
                trusted_secret: String::new(),
                utc_offset_minutes: offset,
                route_id: String::new(),
                typed: String::new(),
            },
        )
        .unwrap();
        assert_eq!(page(bedtime + 1, true).decision(), Decision::Allow);
        assert_eq!(page(wake - 1, true).decision(), Decision::Allow);
        assert_eq!(
            page(bedtime + 24 * 60 * MINUTE, true).decision(),
            Decision::Block
        );
    }

    #[test]
    fn proxy_report_marks_the_browser_stale_only_when_the_block_is_on() {
        let hub = BrowserHub::default();
        hub.touch_registration("zen", "1.0.3", 1, None);
        let off = PolicyBundle::default().encode_to_vec();
        hub.note_proxy_report(
            "zen",
            BrowserProxyReport {
                proxy_extension_ids: vec!["surfshark".to_owned()],
                controlled_by_other: true,
            },
            &off,
        );
        assert_eq!(
            hub.registration_status("zen"),
            Some(i32::from(BrowserStatus::Connected))
        );

        let bundle = PolicyBundle {
            commitment: Some(lockin_proto::commitment::v1::Commitment {
                active_level_id: "device-lock".to_owned(),
                levels: vec![lockin_proto::commitment::v1::CommitmentLevel {
                    id: "device-lock".to_owned(),
                    protections: Some(lockin_proto::commitment::v1::Protections {
                        network: Some(lockin_proto::commitment::v1::NetworkProtections {
                            block_browser_vpn_extensions: true,
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        hub.note_proxy_report(
            "zen",
            BrowserProxyReport {
                proxy_extension_ids: vec!["surfshark".to_owned()],
                controlled_by_other: true,
            },
            &bundle.encode_to_vec(),
        );
        assert_eq!(
            hub.registration_status("zen"),
            Some(i32::from(BrowserStatus::Stale))
        );

        let (tx, _rx) = mpsc::channel(1);
        hub.register_sender("zen", tx);
        hub.note_proxy_report(
            "zen",
            BrowserProxyReport {
                proxy_extension_ids: Vec::new(),
                controlled_by_other: false,
            },
            &bundle.encode_to_vec(),
        );
        assert_eq!(
            hub.registration_status("zen"),
            Some(i32::from(BrowserStatus::Connected))
        );
    }

    #[test]
    fn page_host_normalizes_authority_but_preserves_the_path() {
        assert_eq!(
            page_host_and_path("https://user@EXAMPLE.com.:443/a%20b?x=1#y"),
            Some(("example.com".to_owned(), "/a%20b"))
        );
        assert_eq!(
            page_host_and_path("https://example.com?x=1"),
            Some(("example.com".to_owned(), "/"))
        );
        assert!(page_host_and_path("file:///example.com").is_none());
    }

    #[test]
    fn resolves_brave_and_zen_authoritatively_from_exe() {
        assert_eq!(
            resolve_browser_app_id("/usr/lib/brave-bin/brave", "", "chrome"),
            "brave-browser"
        );
        assert_eq!(
            resolve_browser_app_id("/opt/zen-browser-bin/zen-bin", "", "firefox"),
            "zen"
        );
    }

    #[test]
    fn freeze_heartbeat_stale_keeps_connected_during_lock() {
        let dir = tempfile::tempdir().expect("tempdir");
        let hub = BrowserHub::open(dir.path());
        let connected_at = 1_700_000_000_000_i64;
        hub.touch_registration("zen", "0.3.10", connected_at, None);

        let stale_now = connected_at + 120_000;
        let thawed = BrowserRegistrations::decode(hub.registrations_bytes(stale_now).as_slice())
            .expect("decode");
        assert_eq!(
            thawed.browsers[0].status,
            i32::from(BrowserStatus::Stale),
            "silent heartbeats go stale when unlocked"
        );

        let frozen =
            BrowserRegistrations::decode(hub.registrations_bytes_opt(stale_now, true).as_slice())
                .expect("decode");
        assert_eq!(
            frozen.browsers[0].status,
            i32::from(BrowserStatus::Connected),
            "lock must not treat a paused heartbeat as uninstalled"
        );
    }

    #[test]
    fn frontend_detected_latches_domain_profile_and_blocks_against_youtube_rule() {
        use lockin_proto::extension::v1::SelectorRef;
        use lockin_proto::policy::v1::Flow;

        let dir = tempfile::tempdir().expect("tempdir");
        let hub = BrowserHub::open(dir.path());
        let bundle = PolicyBundle {
            flows: vec![Flow {
                id: "yt-web".to_owned(),
                title: "YouTube".to_owned(),
                enabled: true,
                selects: vec![SelectorRef {
                    extension_id: "lockin.builtin.web".to_owned(),
                    kind: "host".to_owned(),
                    key: "youtube.com".to_owned(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..PolicyBundle::default()
        };
        let bundle_bytes = bundle.encode_to_vec();
        let reply = hub
            .handle_message(
                "zen",
                "dev1",
                &bundle_bytes,
                ExtensionToHost {
                    request_id: "fd-1".to_owned(),
                    kind: Some(extension_to_host::Kind::FrontendDetected(
                        lockin_proto::browser::v1::FrontendDetected {
                            url: "https://unlisted-inv.example.org/watch?v=dQw4w9WgXcQ".to_owned(),
                            host: "unlisted-inv.example.org".to_owned(),
                            service_id: "youtube".to_owned(),
                            frontend: "invidious".to_owned(),
                            tab_id: 1,
                        },
                    )),
                },
                1_700_000_000_000,
                false,
            )
            .expect("reply");
        assert!(hub.take_latched_dirty());
        let Some(host_to_extension::Kind::PageCheckResult(res)) = reply.kind else {
            panic!("expected PageCheckResult");
        };
        assert_eq!(
            res.verdict.expect("verdict").decision(),
            lockin_proto::policy::v1::Decision::Block
        );
        let push = build_policy_push_in(dir.path(), &bundle_bytes);
        let yt_group = push
            .service_hosts
            .iter()
            .find(|g| g.service_id == "youtube")
            .expect("youtube group");
        assert!(
            yt_group
                .alias_hosts
                .iter()
                .any(|h| h == "unlisted-inv.example.org")
        );
    }

    #[test]
    fn usage_ticks_buffer_in_memory_until_flushed() {
        use lockin_proto::activity::v1::ActivityLog;
        use lockin_proto::browser::v1::PageUsage;

        let dir = tempfile::tempdir().expect("tempdir");
        let hub = BrowserHub::open(dir.path());
        let bundle = PolicyBundle::default();
        let bundle_bytes = bundle.encode_to_vec();
        let now = 1_700_000_000_000_i64;

        for step in 0..3 {
            hub.handle_message(
                "zen",
                "dev1",
                &bundle_bytes,
                ExtensionToHost {
                    request_id: format!("u-{step}"),
                    kind: Some(extension_to_host::Kind::Usage(PageUsage {
                        host: "www.example.com".to_owned(),
                        path: "/".to_owned(),
                        foreground_ms: 5_000,
                        at_unix_ms: now + step * 5_000,
                        is_private: false,
                    })),
                },
                now + step * 5_000,
                false,
            );
        }
        assert!(
            !dir.path().join("activity.pb").exists(),
            "5s usage ticks must buffer in memory rather than rewriting activity.pb"
        );

        hub.flush_pending_usage(&bundle, now + 15_000);
        let bytes = fs::read(dir.path().join("activity.pb")).expect("activity.pb");
        let log = ActivityLog::decode(bytes.as_slice()).expect("decode");
        assert_eq!(log.samples.len(), 1);
        assert_eq!(log.samples[0].host, "example.com");
        assert_eq!(log.samples[0].foreground_ms, 15_000);
        assert!(
            !dir.path().join("policy_store.pb").exists(),
            "usage ticks without an active buddy must not write policy_store.pb"
        );
    }

    #[test]
    fn buddy_browsing_outbox_gates_on_active_browsing_visibility() {
        use lockin_proto::browser::v1::PageUsage;
        use lockin_proto::buddy::v1::SharingPolicy;
        use lockin_proto::sync::v1::{SyncedBuddyLink, SyncedBuddyVault};

        let dir = tempfile::tempdir().expect("tempdir");
        let hub = BrowserHub::open(dir.path());
        let store = lockin_sync::store::SyncStore::new(dir.path());
        let bundle_bytes = PolicyBundle::default().encode_to_vec();
        let now = 1_700_000_000_000_i64;

        let make_link = |browsing_and_searches: bool| SyncedBuddyVault {
            links: vec![SyncedBuddyLink {
                partnership_id: "partner-1".to_owned(),
                status: i32::from(PartnershipStatus::Active),
                partner_ed25519_public_key: vec![1u8; 32],
                sharing: Some(SharingPolicy {
                    browsing_and_searches,
                    ..SharingPolicy::default()
                }),
                ..SyncedBuddyLink::default()
            }],
            ..SyncedBuddyVault::default()
        };

        // Active buddy with browsing_and_searches = false skips policy_store.pb commits.
        store.save_buddy_vault(&make_link(false)).expect("save off");
        hub.handle_message(
            "zen",
            "dev1",
            &bundle_bytes,
            ExtensionToHost {
                request_id: "b-off".to_owned(),
                kind: Some(extension_to_host::Kind::Usage(PageUsage {
                    host: "example.com".to_owned(),
                    path: "/page".to_owned(),
                    foreground_ms: 5_000,
                    at_unix_ms: now,
                    is_private: false,
                })),
            },
            now,
            false,
        );
        assert!(!dir.path().join("policy_store.pb").exists());

        // Enabling browsing_and_searches invalidates the stamp cache and enqueues the visit.
        store.save_buddy_vault(&make_link(true)).expect("save on");
        hub.handle_message(
            "zen",
            "dev1",
            &bundle_bytes,
            ExtensionToHost {
                request_id: "b-on-1".to_owned(),
                kind: Some(extension_to_host::Kind::Usage(PageUsage {
                    host: "example.com".to_owned(),
                    path: "/page".to_owned(),
                    foreground_ms: 5_000,
                    at_unix_ms: now + 5_000,
                    is_private: false,
                })),
            },
            now + 5_000,
            false,
        );
        // Same URL within 15s is deduplicated in memory without a second outbox row.
        hub.handle_message(
            "zen",
            "dev1",
            &bundle_bytes,
            ExtensionToHost {
                request_id: "b-on-dup".to_owned(),
                kind: Some(extension_to_host::Kind::Usage(PageUsage {
                    host: "example.com".to_owned(),
                    path: "/page".to_owned(),
                    foreground_ms: 5_000,
                    at_unix_ms: now + 10_000,
                    is_private: false,
                })),
            },
            now + 10_000,
            false,
        );
        let rows = lockin_ffi::runtime::read_buddy_outbox(
            dir.path().to_string_lossy().into_owned(),
            "partner-1".to_owned(),
            10,
        )
        .expect("outbox");
        assert_eq!(rows.len(), 1);
    }
}
