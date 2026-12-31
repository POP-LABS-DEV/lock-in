//! Shared daemon state and local Unix-domain-socket gRPC IPC modules.

pub mod dispatch_device;
pub mod dispatch_enforcer;
pub mod peer;
pub mod relay;
pub mod rpc_value;
pub mod server;
mod socket_access;
pub mod sync_drive;

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use lockin_proto::common::v1::Platform;
use lockin_proto::ipc::v1::{
    SyncLinkedDevice, SyncStatusEvent, TrayState, WatchEventsResponse, watch_events_response,
};
use lockin_proto::network::v1::{NetworkClientState, NetworkMode, TunnelProtocol, TunnelSummary};
use lockin_proto::sync::v1::{DeviceAppInventory, PolicyBundle, SyncedAppEntry};
use lockin_runtime::identity::DeviceIdentity;
use lockin_sync::engine::SyncEngine;
use lockin_sync::state_merge::{effective_signals, summarize_synced_facts};
use lockin_sync::store::SyncStore;
use prost::Message;
use tokio::sync::broadcast;

use crate::browser::native_host::BrowserHub;
use crate::companions::alarms::AlarmAudioPlayer;
use crate::companions::calendar::LocalCalendarStore;
use crate::companions::download_guard::DownloadGuard;
use crate::hardening;
use crate::net_controller::{LinuxVpnController, extract_endpoint};
use crate::paths::LinuxPaths;
use crate::window::session_env::GraphicalSession;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BundleFileStamp {
    ino: u64,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
    ctime: i64,
    ctime_nsec: i64,
}

impl BundleFileStamp {
    fn of(state_dir: &Path) -> Option<Self> {
        let store = state_dir.join("policy_store.pb");
        let meta = fs::metadata(&store)
            .or_else(|_| fs::metadata(state_dir.join("policy_bundle.pb")))
            .ok()?;
        Some(Self {
            ino: meta.ino(),
            len: meta.len(),
            mtime: meta.mtime(),
            mtime_nsec: meta.mtime_nsec(),
            ctime: meta.ctime(),
            ctime_nsec: meta.ctime_nsec(),
        })
    }
}

struct CachedBundle {
    stamp: Option<BundleFileStamp>,
    bytes: Vec<u8>,
    decoded: Arc<PolicyBundle>,
}

/// Central shared runtime state held by `lockind` and accessed by all IPC RPCs & background loops.
#[derive(Clone)]
pub struct DaemonState {
    pub paths: LinuxPaths,
    pub device_id: String,
    pub session: Option<GraphicalSession>,
    pub events_tx: broadcast::Sender<WatchEventsResponse>,
    pub browsers: BrowserHub,
    pub downloads: DownloadGuard,
    pub calendar: LocalCalendarStore,
    pub alarm_audio: AlarmAudioPlayer,
    pub capture_guard: Arc<tokio::sync::Mutex<()>>,
    pub screen_reconcile_lock: Arc<tokio::sync::Mutex<()>>,
    pub sync_lock: Arc<tokio::sync::Mutex<()>>,
    /// Buddy, profile, usage, and the desktop app list. A manual sync does not hold this.
    pub sync_tail_lock: Arc<tokio::sync::Mutex<()>>,
    pub local_bundle_seq: Arc<AtomicU64>,
    pub sync_status: Arc<Mutex<SyncStatusEvent>>,
    pub net_meta: Arc<Mutex<LinuxNetMeta>>,
    pub vpn: LinuxVpnController,
    bundle_cache: Arc<Mutex<Option<CachedBundle>>>,
}

/// Lightweight network metadata mirroring `NetworkClientState` fields managed alongside `lockin_ffi::net`.
#[derive(Debug, Clone, Default)]
pub struct LinuxNetMeta {
    pub running: bool,
    pub note: String,
    pub dns_only: bool,
    pub force_slot: bool,
    pub lan_bypass: bool,
    pub coexist_mode: bool,
    pub coexist_fallback_dns_guard: bool,
    pub coexist_other_vpn_iface: String,
    pub domain_allow_enabled: bool,
    pub domain_allow_names: Vec<String>,
    pub on_demand_bytes: Vec<u8>,
    pub manual_disconnect: bool,
    pub included: Vec<String>,
    pub excluded: Vec<String>,
    pub tunnel_names: std::collections::HashMap<String, String>,
    pub tunnel_configs: std::collections::HashMap<String, String>,
    pub tunnel_protocols: std::collections::HashMap<String, i32>,
    pub tunnel_signatures: std::collections::HashMap<String, String>,
    pub hops: Vec<String>,
    pub active_id: String,
}

impl DaemonState {
    /// Initializes daemon state, ensures device identity & startup bundle exist.
    ///
    /// # Errors
    /// Returns an IO error if state directories or device identity cannot be initialized.
    pub fn open(paths: LinuxPaths) -> std::io::Result<Self> {
        fs::create_dir_all(&paths.state_dir)?;
        let identity = DeviceIdentity::load_or_create(&paths.state_dir)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let device_id = identity.device_id.clone();

        // Seed the startup bundle only on a machine that has never stored a policy.
        // `policy_bundle.pb` is the legacy import name. The live file is `policy_store.pb`.
        // Checking only the legacy name re-seeded on every boot and replaced the real
        // bundle with the empty startup document.
        if should_seed_linux_bundle(&paths.state_dir) {
            let initial = lockin_runtime::linux_seed::linux_startup_bundle().encode_to_vec();
            let _ = lockin_ffi::flow_edit::publish_bundle(
                paths.state_dir.to_string_lossy().into_owned(),
                initial,
            );
        }
        restore_saved_rules_if_wiped(&paths.state_dir);

        // Initialize runtime dir note (for screen-watch strike persistence), site-list dir,
        // unknown browser tracker, and network store.
        let _ = lockin_ffi::read_runtime(paths.state_dir.to_string_lossy().into_owned());
        lockin_ffi::lists::note_site_list_dir(paths.state_dir.to_string_lossy().into_owned());
        lockin_ffi::unknown_browser::open_unknown_browsers(
            paths.state_dir.to_string_lossy().into_owned(),
            crate::browser::unmanaged::MANAGED_LINUX_BROWSERS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        );
        let _ =
            lockin_ffi::net::net_open(identity.ed25519_public().to_vec(), Vec::new(), Vec::new());
        lockin_ffi::net::net_set_blocked_log_dir(paths.state_dir.to_string_lossy().into_owned());
        lockin_netlinux::async_carrier::install_linux_socket_protect();

        let session = GraphicalSession::discover(None);
        let downloads_dir = session
            .as_ref()
            .map_or_else(|| PathBuf::from("/tmp"), |s| s.home.join("Downloads"));

        let (events_tx, _) = broadcast::channel(128);
        let browsers = BrowserHub::open(&paths.state_dir);
        let downloads = DownloadGuard::new(downloads_dir, &paths.state_dir);
        let calendar = LocalCalendarStore::open(&paths.state_dir);

        let sync_store = SyncStore::new(&paths.state_dir);
        let sync_state = sync_store.load_meta().unwrap_or_default();
        let relay_addr = sync_store.relay_addr();
        let cached_runtime = sync_store.load_runtime_state();
        let now_open = Self::now_unix_ms();
        let offset = Self::local_utc_offset_minutes();
        let initial_signals = effective_signals(&cached_runtime, now_open, offset);
        let initial_facts = summarize_synced_facts(&cached_runtime, now_open, offset);
        let host_fallback = fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Linux Desktop".to_owned());
        let initial_display_name = sync_store.effective_display_name(&host_fallback);
        let initial_sync = SyncStatusEvent {
            connected: !sync_state.account_id.is_empty() && !relay_addr.is_empty(),
            syncing: false,
            last_synced_unix_ms: sync_state.last_synced_unix_ms,
            account_id: sync_state.account_id,
            device_id: device_id.clone(),
            relay_addr,
            last_error: String::new(),
            linked_device_count: 0,
            devices: Vec::new(),
            synced_signal_count: i32::try_from(initial_signals.len()).unwrap_or(0),
            synced_facts_summary: initial_facts,
            display_name: initial_display_name,
        };

        let net_meta = Arc::new(Mutex::new(LinuxNetMeta::default()));
        let vpn = LinuxVpnController::new(paths.state_dir.clone(), paths.is_production());
        let persisted_net = vpn.restore_persisted(&net_meta);
        if persisted_net.running {
            net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .running = true;
        }

        Ok(Self {
            paths,
            device_id,
            session,
            events_tx,
            browsers,
            downloads,
            calendar,
            alarm_audio: AlarmAudioPlayer::default(),
            capture_guard: Arc::new(tokio::sync::Mutex::new(())),
            screen_reconcile_lock: Arc::new(tokio::sync::Mutex::new(())),
            sync_lock: Arc::new(tokio::sync::Mutex::new(())),
            sync_tail_lock: Arc::new(tokio::sync::Mutex::new(())),
            local_bundle_seq: Arc::new(AtomicU64::new(0)),
            sync_status: Arc::new(Mutex::new(initial_sync)),
            net_meta,
            vpn,
            bundle_cache: Arc::new(Mutex::new(None)),
        })
    }

    #[must_use]
    pub fn files_dir(&self) -> String {
        self.paths.state_dir.to_string_lossy().into_owned()
    }

    #[must_use]
    pub fn now_unix_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    /// Returns the trusted instant for `EvalContext::trusted_unix_ms`.
    ///
    /// Uses the anchored monotonic clock when present and falls back to `now_unix_ms`
    /// so `linux.lock_date_time` never collapses `policy_now` to `HELD_NOW_MS` (`i64::MIN`)
    /// and disables scheduled rules on Linux.
    #[must_use]
    pub fn trusted_unix_ms_for(files_dir: &str, now_unix_ms: i64) -> i64 {
        let anchored = lockin_ffi::clock::trusted_clock(files_dir.to_owned()).instant_unix_ms;
        if anchored > 0 { anchored } else { now_unix_ms }
    }

    /// Returns the trusted instant for this daemon's state directory.
    #[must_use]
    pub fn trusted_unix_ms(&self, now_unix_ms: i64) -> i64 {
        Self::trusted_unix_ms_for(&self.files_dir(), now_unix_ms)
    }

    /// Returns the host's local UTC offset in minutes (e.g. `-300` for EST) for `EvalContext`.
    #[must_use]
    pub fn local_utc_offset_minutes() -> i32 {
        crate::sys_native::local_utc_offset_minutes()
    }

    /// Returns the local usage day key (`"YYYY-MM-DD"`), honoring `day_starts_minute`.
    #[must_use]
    pub fn local_usage_day(day_starts_minute: i32) -> String {
        let now_s = Self::now_unix_ms() / 1000;
        let offset_s = i64::from(Self::local_utc_offset_minutes()) * 60;
        let shifted = now_s + offset_s - i64::from(day_starts_minute.max(0)) * 60;
        let days = shifted.div_euclid(86_400);
        // Howard Hinnant's civil-from-days algorithm (UTC epoch 1970-01-01 = day 0).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = if m <= 2 { y + 1 } else { y };
        format!("{year:04}-{m:02}-{d:02}")
    }

    /// Reads the current encoded `PolicyBundle` bytes, serving from an in-memory cache
    /// whenever the on-disk bundle store metadata has not changed.
    #[must_use]
    pub fn read_bundle_bytes(&self) -> Vec<u8> {
        self.read_bundle_cached().0
    }

    /// Reads both encoded bytes and the cached decoded [`PolicyBundle`], avoiding repeated
    /// disk reads and protobuf decoding on periodic maintenance / enforcement ticks.
    #[must_use]
    pub fn read_bundle_cached(&self) -> (Vec<u8>, Arc<PolicyBundle>) {
        let stamp = BundleFileStamp::of(&self.paths.state_dir);
        if stamp.is_some() {
            let guard = self
                .bundle_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(cached) = guard.as_ref()
                && cached.stamp == stamp
            {
                return (cached.bytes.clone(), Arc::clone(&cached.decoded));
            }
        }
        let bytes = lockin_ffi::bundle_store::read_bundle(self.files_dir()).unwrap_or_default();
        let mut guard = self
            .bundle_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cached) = guard.as_mut()
            && cached.bytes == bytes
        {
            cached.stamp = stamp;
            return (cached.bytes.clone(), Arc::clone(&cached.decoded));
        }
        let decoded = Arc::new(PolicyBundle::decode(bytes.as_slice()).unwrap_or_default());
        *guard = Some(CachedBundle {
            stamp,
            bytes: bytes.clone(),
            decoded: Arc::clone(&decoded),
        });
        (bytes, decoded)
    }

    /// A rules success must not wipe a companion-signals failure.
    fn record_sync_result(
        status: &mut SyncStatusEvent,
        rules: &Result<(), String>,
        facts: &Result<(), String>,
        now: i64,
    ) {
        match rules {
            Ok(()) => {
                status.connected = true;
                status.last_synced_unix_ms = now;
                match facts {
                    Ok(()) => status.last_error.clear(),
                    Err(err) => status.last_error.clone_from(err),
                }
            }
            Err(err) => {
                status.last_error.clone_from(err);
            }
        }
    }

    /// Runs one multi-device sync cycle.
    ///
    /// A manual sync returns after rules and live signals. Buddy, profile, usage,
    /// and the desktop app list continue on the background pass. `sync_lock` covers
    /// only the front, so that button is not stuck behind the app list.
    ///
    /// Guarded by `local_bundle_seq` so an in-flight relay pull can NEVER overwrite
    /// a local rule toggle that landed while network RPCs were running.
    pub async fn sync_once(&self, explicit_trigger: bool) -> SyncStatusEvent {
        let (status, ready) = {
            let _front = self.sync_lock.lock().await;
            self.sync_rules_and_facts(explicit_trigger).await
        };
        if !ready {
            return status;
        }
        if explicit_trigger {
            let bg = self.clone();
            tokio::spawn(async move {
                let _tail = bg.sync_tail_lock.lock().await;
                bg.sync_rest().await;
            });
            return status;
        }
        let _tail = self.sync_tail_lock.lock().await;
        self.sync_rest().await;
        status
    }

    /// Pulls rules, then live signals, and records a facts failure on the status.
    ///
    /// Returns `ready = false` when this device is not on an account yet.
    async fn sync_rules_and_facts(&self, explicit_trigger: bool) -> (SyncStatusEvent, bool) {
        let store = SyncStore::new(&self.paths.state_dir);
        let meta = store.load_meta().unwrap_or_default();
        if meta.account_id.is_empty() {
            let mut status = self
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            status.connected = false;
            status.account_id.clear();
            status.devices.clear();
            status.linked_device_count = 0;
            if explicit_trigger {
                status.last_error =
                    "Not linked yet. Tap Show pair QR or enter a 6-digit code from your phone."
                        .to_owned();
            }
            return (status.clone(), false);
        }

        let host_fallback = fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Linux Desktop".to_owned());
        let display_name = store.effective_display_name(&host_fallback);
        let engine = SyncEngine::new(&self.paths.state_dir, Platform::Linux, &display_name);
        let _ = engine.check_key_rotation().await;
        if !store.has_account_key() {
            let mut status = self
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            status.account_id = meta.account_id;
            status.relay_addr = store.relay_addr();
            if explicit_trigger {
                status.last_error =
                    "Waiting for account key from your phone. Scan the pair QR to complete linking."
                        .to_owned();
            }
            return (status.clone(), false);
        }

        // Sync PolicyBundle first and re-check `local_bundle_seq` before writing to disk so
        // concurrent UI rule toggles are never clobbered by a stale pre-edit snapshot.
        let mut bundle_to_notify: Option<Vec<u8>> = None;
        let mut bundle_res: Result<(), String> = Ok(());
        for attempt in 0..3 {
            let seq_before = self.local_bundle_seq.load(Ordering::SeqCst);
            let local_bytes = self.read_bundle_bytes();
            let local_bundle = PolicyBundle::decode(local_bytes.as_slice()).unwrap_or_default();
            match engine.sync_policy_bundle(&local_bundle).await {
                Ok(merged) => {
                    // If a local edit occurred while the relay RPC was in flight, never write
                    // the stale merge over disk — retry with the fresher local bundle!
                    if self.local_bundle_seq.load(Ordering::SeqCst) != seq_before {
                        if attempt < 2 {
                            continue;
                        }
                        bundle_res = Ok(());
                        break;
                    }
                    let local_portable =
                        lockin_runtime::restore::portable_bundle_snapshot(&local_bundle);
                    // Device-local guard flows are stripped before upload. Comparing the
                    // raw store made every sync look dirty, so each one reloaded systemd.
                    // A matching body is not an edit: store a newer revision without
                    // broadcasting, so the rules screen is not rebuilt for nothing.
                    if lockin_sync::merge::same_policy_body(&merged, &local_portable) {
                        if merged.revision != local_bundle.revision {
                            let mut stored = local_bundle.clone();
                            stored.revision = merged.revision;
                            let _ = lockin_ffi::flow_edit::publish_bundle(
                                self.files_dir(),
                                stored.encode_to_vec(),
                            );
                        }
                    } else {
                        match lockin_ffi::commit_restore_bundle(
                            self.files_dir(),
                            merged.encode_to_vec(),
                            Self::now_unix_ms(),
                        ) {
                            Ok(outcome) => bundle_to_notify = Some(outcome.bundle),
                            Err(err) => {
                                bundle_res = Err(err.to_string());
                                break;
                            }
                        }
                    }
                    bundle_res = Ok(());
                    break;
                }
                Err(err) => {
                    bundle_res = Err(err.to_string());
                    break;
                }
            }
        }
        if let Some(bytes) = bundle_to_notify.take() {
            let state_bg = self.clone();
            let _ = tokio::task::spawn_blocking(move || {
                state_bg.notify_bundle_changed_inner(bytes, true);
            })
            .await;
        }

        let runtime_res = engine
            .sync_runtime_state(Self::local_utc_offset_minutes())
            .await;
        let now = Self::now_unix_ms();
        let runtime = match &runtime_res {
            Ok(rt) => rt.clone(),
            Err(_) => store.load_runtime_state(),
        };
        let offset = Self::local_utc_offset_minutes();
        let signals = effective_signals(&runtime, now, offset);
        let facts_summary = summarize_synced_facts(&runtime, now, offset);
        let facts_res = match &runtime_res {
            Ok(_) => Ok(()),
            Err(err) => Err(err.to_string()),
        };

        let snapshot = {
            let mut status = self
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            status.account_id = meta.account_id.clone();
            status.relay_addr = store.relay_addr();
            status.display_name.clone_from(&display_name);
            status.synced_signal_count = i32::try_from(signals.len()).unwrap_or(0);
            status.synced_facts_summary = facts_summary;
            Self::record_sync_result(&mut status, &bundle_res, &facts_res, now);
            status.clone()
        };

        let _ = self.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::SyncStatus(snapshot.clone())),
        });
        (snapshot, true)
    }

    /// Buddy vault, profile, usage, and the desktop app list.
    ///
    /// A facts error already on the status stays there. This pass does not
    /// treat a rules success as a finished sync.
    async fn sync_rest(&self) {
        let store = SyncStore::new(&self.paths.state_dir);
        let host_fallback = fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Linux Desktop".to_owned());
        let mut display_name = store.effective_display_name(&host_fallback);
        let engine = SyncEngine::new(&self.paths.state_dir, Platform::Linux, &display_name);
        crate::screen::publish_block_releases(&self.paths.state_dir, Self::now_unix_ms());
        let _ = engine.sync_buddy_vault().await;
        let _ = engine.sync_account_profile().await;
        display_name = store.effective_display_name(&host_fallback);
        let name_profile = store.load_account_profile();
        let self_label = lockin_sync::device_names::synced_device_label(
            &name_profile,
            &self.device_id,
            &display_name,
        );
        if !self_label.is_empty() {
            display_name = self_label;
        }
        let local_bundle =
            PolicyBundle::decode(self.read_bundle_bytes().as_slice()).unwrap_or_default();
        let day_starts = local_bundle
            .settings
            .as_ref()
            .map_or(0, |s| s.day_starts_minute);
        let usage_day = Self::local_usage_day(day_starts);
        let usage_now = Self::now_unix_ms();
        let usage_offset = Self::local_utc_offset_minutes();
        let local_counters = crate::window::usage_log::local_usage_counters(
            &self.paths.state_dir,
            usage_now,
            usage_offset,
        );
        let _ = engine
            .sync_day_usage_with_local(&usage_day, local_counters)
            .await;
        let discovered_session = GraphicalSession::discover(None);
        let home = discovered_session
            .as_ref()
            .or(self.session.as_ref())
            .map(|s| s.home.as_path());
        let local_desktop_apps = crate::window::desktop_apps::scan_desktop_apps(home);
        let local_inv = DeviceAppInventory {
            device_id: self.device_id.clone(),
            display_name: display_name.clone(),
            platform: i32::from(Platform::Linux),
            updated_at_unix_ms: 0,
            apps: local_desktop_apps
                .apps
                .into_iter()
                .map(|a| SyncedAppEntry {
                    app_id: a.package_name,
                    label: a.label,
                    icon: a.icon,
                })
                .collect(),
        };
        let _ = engine.sync_device_apps(local_inv).await;
        let devices_res = engine.list_devices().await;
        let snapshot = {
            let mut status = self
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            status.display_name = display_name;
            if let Ok(devs) = devices_res {
                status.linked_device_count = i32::try_from(devs.len()).unwrap_or(0);
                status.devices = devs
                    .into_iter()
                    .map(|d| {
                        let label = lockin_sync::device_names::synced_device_label(
                            &name_profile,
                            &d.device_id,
                            &d.display_name,
                        );
                        SyncLinkedDevice {
                            device_id: d.device_id,
                            display_name: if label.is_empty() {
                                d.display_name
                            } else {
                                label
                            },
                            platform: d.platform,
                            last_seen_unix_ms: d.last_seen_unix_ms,
                        }
                    })
                    .collect();
            }
            status.clone()
        };
        let _ = self.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::SyncStatus(snapshot)),
        });
    }

    /// Reconciles hardening, browser policies, network rules, and broadcasts bundle + tray updates.
    /// Bumps `local_bundle_seq` so an overlapping background sync never clobbers this local edit.
    pub fn notify_bundle_changed(&self, bundle_bytes: Vec<u8>) {
        self.notify_bundle_changed_inner(bundle_bytes, false);
    }

    /// Protection just turned on. Sweep root and publish the bundle.
    pub fn note_lock_engaged(&self) {
        if let Some(sess) = &self.session {
            crate::hardening::root_sweep::on_lock_transition(
                &sess.username,
                sess.uid,
                self.paths.is_production(),
            );
        }
        self.notify_bundle_changed(self.read_bundle_bytes());
    }

    fn notify_bundle_changed_inner(&self, bundle_bytes: Vec<u8>, from_sync: bool) {
        if !from_sync {
            self.local_bundle_seq.fetch_add(1, Ordering::SeqCst);
        }
        *self
            .bundle_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        let now = Self::now_unix_ms();
        let bundle = PolicyBundle::decode(bundle_bytes.as_slice()).unwrap_or_default();
        let locked = lockin_ffi::flows::protection_active(bundle.commitment.as_ref());
        let linux_prot = active_linux_protections(&bundle);
        let protect_overwrite =
            lockin_ffi::protect_app_overwrite_active(bundle.commitment.as_ref());

        let discovered_session = GraphicalSession::discover(None);
        let username = discovered_session
            .as_ref()
            .or(self.session.as_ref())
            .map(|s| s.username.as_str());
        let _ = hardening::reconcile(
            &self.paths,
            locked,
            &linux_prot,
            protect_overwrite,
            username,
            now,
        );
        let require_ext = crate::browser::unmanaged::require_browser_extension(&bundle);
        let block_browser_vpn = active_network_protections(&bundle).block_browser_vpn_extensions;
        let _ = crate::browser::policy_writer::reconcile_browser_policies(
            &self.paths,
            locked,
            require_ext,
            &linux_prot,
            bundle.web.as_ref(),
            block_browser_vpn,
        );
        let ctx = lockin_proto::policy::v1::EvalContext {
            now_unix_ms: now,
            trusted_unix_ms: self.trusted_unix_ms(now),
            utc_offset_minutes: Self::local_utc_offset_minutes(),
            device_id: self.device_id.clone(),
            platform: i32::from(lockin_proto::common::v1::Platform::Linux),
            ..lockin_proto::policy::v1::EvalContext::default()
        };
        let _ = lockin_ffi::hosts::net_apply_bundle_at(&bundle_bytes, &ctx);
        self.vpn.refresh_dns_block_table(&bundle_bytes);

        let _ = self.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::Bundle(bundle_bytes.clone())),
        });
        let tray = self.build_tray_state(&bundle, now);
        let _ = self.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::TrayState(tray)),
        });

        let browsers = self.browsers.clone();
        let screen_state = self.clone();
        let screen_bundle = bundle_bytes.clone();
        let list_state = self.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            crate::site_lists::spawn_sync_site_lists(list_state, &bundle_bytes, false);
            handle.spawn(async move {
                browsers.broadcast_policy(&bundle_bytes).await;
            });
            crate::screen::spawn_reconcile_screen_watch(screen_state, screen_bundle);
        }
    }

    #[must_use]
    pub fn build_tray_state(&self, bundle: &PolicyBundle, now_unix_ms: i64) -> TrayState {
        let locked = lockin_ffi::flows::protection_active(bundle.commitment.as_ref());
        let level_title = bundle
            .commitment
            .as_ref()
            .and_then(|c| {
                c.levels
                    .iter()
                    .find(|l| l.id == c.active_level_id)
                    .map(|l| l.title.clone())
            })
            .unwrap_or_else(|| {
                if locked {
                    "Protected".to_owned()
                } else {
                    "Off".to_owned()
                }
            });
        let lease = hardening::source_freeze::active_lease(&self.paths, now_unix_ms);
        let net_running = self
            .net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .running;
        TrayState {
            locked,
            level_title: level_title.clone(),
            active_profile: String::new(),
            vpn_connected: net_running,
            degraded: false,
            status_line: if locked {
                format!("Lock-In: {level_title}")
            } else {
                "Lock-In: Off".to_owned()
            },
            source_edit_active: lease.is_some(),
            source_edit_ends_at_unix_ms: lease.map_or(0, |l| l.ends_at_unix_ms),
        }
    }

    #[must_use]
    pub fn snapshot_net_state(&self) -> Vec<u8> {
        let meta = self
            .net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let ids = lockin_ffi::net::net_list_ids().unwrap_or_default();
        let active_id = lockin_ffi::net::net_active_id()
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| meta.active_id.clone());
        let tunnels = ids
            .into_iter()
            .map(|id| {
                let name = meta
                    .tunnel_names
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| id.clone());
                let protocol = meta
                    .tunnel_protocols
                    .get(&id)
                    .copied()
                    .unwrap_or_else(|| i32::from(TunnelProtocol::Wireguard));
                let endpoint = meta
                    .tunnel_configs
                    .get(&id)
                    .map(|c| extract_endpoint(c))
                    .unwrap_or_default();
                TunnelSummary {
                    active: id == active_id,
                    id,
                    name,
                    endpoint,
                    hops: meta.hops.clone(),
                    protocol,
                }
            })
            .collect();
        let health = lockin_ffi::net::net_health(Self::now_unix_ms())
            .ok()
            .and_then(|b| lockin_proto::network::v1::NetworkHealth::decode(b.as_slice()).ok());
        let byte_counts = lockin_ffi::net::net_uid_counts()
            .ok()
            .and_then(|b| lockin_proto::network::v1::UidByteCounts::decode(b.as_slice()).ok());
        let blocked_request_count = lockin_ffi::net::net_blocked_request_count();
        let tor_status = lockin_ffi::net::net_tor_status().unwrap_or_else(|_| "stopped".to_owned());
        let on_demand = if meta.on_demand_bytes.is_empty() {
            None
        } else {
            lockin_proto::network::v1::OnDemandRules::decode(meta.on_demand_bytes.as_slice()).ok()
        };
        let bundle = PolicyBundle::decode(self.read_bundle_bytes().as_slice()).unwrap_or_default();
        let require_vpn = bundle
            .commitment
            .as_ref()
            .and_then(|c| c.levels.iter().find(|l| l.id == c.active_level_id))
            .and_then(|l| l.protections.as_ref())
            .and_then(|p| p.network)
            .is_some_and(|n| n.require_vpn);
        let other_iface = if meta.coexist_other_vpn_iface.is_empty() {
            lockin_netlinux::primary_other_vpn_iface()
        } else {
            meta.coexist_other_vpn_iface
        };
        NetworkClientState {
            tunnels,
            active_id,
            health,
            byte_counts,
            included_packages: meta.included,
            excluded_packages: meta.excluded,
            domain_allow: Some(lockin_proto::network::v1::DomainAllow {
                enabled: meta.domain_allow_enabled,
                names: meta.domain_allow_names,
            }),
            lan_bypass: meta.lan_bypass,
            on_demand,
            lockdown: require_vpn,
            tailsocks_excepted: true,
            service_running: meta.running,
            service_note: meta.note,
            configured_mode: i32::from(if meta.dns_only {
                NetworkMode::DnsOnly
            } else {
                NetworkMode::FullVpn
            }),
            blocked_request_count,
            tor_status,
            coexist_mode: meta.coexist_mode,
            coexist_fallback_dns_guard: meta.coexist_fallback_dns_guard,
            coexist_other_vpn_iface: other_iface,
            ..NetworkClientState::default()
        }
        .encode_to_vec()
    }
}

/// True only when neither the live store nor the legacy bundle file exists.
#[must_use]
pub(crate) fn should_seed_linux_bundle(state_dir: &Path) -> bool {
    !lockin_ffi::flow_edit::has_policy_store(state_dir)
        && !state_dir.join(lockin_ffi::BUNDLE_NAME).is_file()
}

/// Puts `policy_flow_edits.pb` back when the live bundle has no saved rules.
///
/// A startup seed used to replace `policy_store.pb` and leave the edits mirror
/// behind. Those saved rules are the local copy and have to survive a bad seed.
fn restore_saved_rules_if_wiped(state_dir: &Path) {
    let Ok(bytes) = lockin_ffi::bundle_store::read_bundle(state_dir.to_string_lossy().into_owned())
    else {
        return;
    };
    let Ok(bundle) = PolicyBundle::decode(bytes.as_slice()) else {
        return;
    };
    if bundle_has_saved_rules(&bundle) {
        return;
    }
    let edits_path = state_dir.join(lockin_ffi::EDITS_NAME);
    let Ok(edit_bytes) = fs::read(&edits_path) else {
        return;
    };
    let Ok(edits) = PolicyBundle::decode(edit_bytes.as_slice()) else {
        return;
    };
    if !bundle_has_saved_rules(&edits) {
        return;
    }
    let _ = lockin_ffi::reapply_flow_edits(state_dir);
}

fn bundle_has_saved_rules(bundle: &PolicyBundle) -> bool {
    bundle.flows.iter().any(|flow| {
        let guard = flow.tags.iter().any(|tag| tag == lockin_ffi::GUARD_TAG);
        !guard && !flow.id.is_empty() && flow.id != "blocking-defaults"
    })
}

/// Extracts active `LinuxProtections` from the active commitment level.
#[must_use]
pub fn active_linux_protections(
    bundle: &PolicyBundle,
) -> lockin_proto::commitment::v1::LinuxProtections {
    let Some(c) = bundle.commitment.as_ref() else {
        return lockin_proto::commitment::v1::LinuxProtections::default();
    };
    c.levels
        .iter()
        .find(|l| l.id == c.active_level_id)
        .and_then(|l| l.protections.as_ref())
        .and_then(|p| p.linux.clone())
        .unwrap_or_default()
}

/// Extracts active `NetworkProtections` from the active commitment level.
#[must_use]
pub fn active_network_protections(
    bundle: &PolicyBundle,
) -> lockin_proto::commitment::v1::NetworkProtections {
    let Some(c) = bundle.commitment.as_ref() else {
        return lockin_proto::commitment::v1::NetworkProtections::default();
    };
    c.levels
        .iter()
        .find(|l| l.id == c.active_level_id)
        .and_then(|l| l.protections.as_ref())
        .and_then(|p| p.network)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{restore_saved_rules_if_wiped, should_seed_linux_bundle};
    use lockin_proto::ipc::v1::SyncStatusEvent;
    use lockin_proto::policy::v1::Flow;
    use lockin_proto::sync::v1::PolicyBundle;
    use prost::Message;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("lockin-linux-seed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rules_success_keeps_a_facts_error() {
        let mut status = SyncStatusEvent {
            last_error: "old".into(),
            ..SyncStatusEvent::default()
        };
        super::DaemonState::record_sync_result(
            &mut status,
            &Ok(()),
            &Err("companion signals were not saved".into()),
            10,
        );
        assert!(status.connected);
        assert_eq!(status.last_synced_unix_ms, 10);
        assert_eq!(status.last_error, "companion signals were not saved");
    }

    #[test]
    fn rules_and_facts_success_clears_the_error() {
        let mut status = SyncStatusEvent {
            last_error: "old".into(),
            ..SyncStatusEvent::default()
        };
        super::DaemonState::record_sync_result(&mut status, &Ok(()), &Ok(()), 11);
        assert!(status.connected);
        assert_eq!(status.last_error.len(), 0);
        assert_eq!(status.last_synced_unix_ms, 11);
    }

    #[test]
    fn startup_seed_requires_an_empty_state_dir() {
        let dir = temp_dir("empty");
        assert!(should_seed_linux_bundle(&dir));

        std::fs::write(dir.join(lockin_ffi::BUNDLE_NAME), b"legacy").unwrap();
        assert!(!should_seed_linux_bundle(&dir));
        std::fs::remove_file(dir.join(lockin_ffi::BUNDLE_NAME)).unwrap();
        assert!(should_seed_linux_bundle(&dir));

        lockin_ffi::flow_edit::publish_bundle(
            dir.to_string_lossy().into_owned(),
            PolicyBundle::default().encode_to_vec(),
        )
        .unwrap();
        assert!(
            !should_seed_linux_bundle(&dir),
            "an existing policy_store.pb must not be replaced by the startup seed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wiped_store_gets_saved_rules_back_from_the_edits_mirror() {
        let dir = temp_dir("wipe");
        lockin_ffi::flow_edit::publish_bundle(
            dir.to_string_lossy().into_owned(),
            lockin_runtime::linux_seed::linux_startup_bundle().encode_to_vec(),
        )
        .unwrap();
        let saved = PolicyBundle {
            flows: vec![Flow {
                id: "rule-1".into(),
                title: "Site Blocks".into(),
                enabled: true,
                ..Flow::default()
            }],
            ..PolicyBundle::default()
        };
        std::fs::write(dir.join(lockin_ffi::EDITS_NAME), saved.encode_to_vec()).unwrap();

        restore_saved_rules_if_wiped(&dir);
        let bytes =
            lockin_ffi::bundle_store::read_bundle(dir.to_string_lossy().into_owned()).unwrap();
        let bundle = PolicyBundle::decode(bytes.as_slice()).unwrap();
        assert!(bundle.flows.iter().any(|flow| flow.id == "rule-1"));

        restore_saved_rules_if_wiped(&dir);
        let again =
            lockin_ffi::bundle_store::read_bundle(dir.to_string_lossy().into_owned()).unwrap();
        let bundle = PolicyBundle::decode(again.as_slice()).unwrap();
        assert_eq!(
            bundle
                .flows
                .iter()
                .filter(|flow| flow.id == "rule-1")
                .count(),
            1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_cache_reuses_decoded_arc_across_runtime_only_commits() {
        let dir = temp_dir("bundle-cache");
        let paths = crate::paths::LinuxPaths::sandbox(&dir);
        let state = super::DaemonState::open(paths).expect("daemon state");
        let (_, first_arc) = state.read_bundle_cached();

        // A runtime-only commit rewrites policy_store.pb (changing its inode/mtime)
        // without altering bundle_wire.
        let id = lockin_ffi::browsing::enqueue_buddy_browsing(
            dir.to_string_lossy().into_owned(),
            "zen".to_owned(),
            "https://example.com/path".to_owned(),
            i32::from(lockin_proto::activity::v1::BrowsingEntryKind::PageVisit),
            1_700_000_000_000,
        )
        .expect("runtime commit");
        assert_ne!(id, "");

        let (_, second_arc) = state.read_bundle_cached();
        assert!(
            std::sync::Arc::ptr_eq(&first_arc, &second_arc),
            "runtime-only policy_store.pb commits must not re-decode unchanged PolicyBundle"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
