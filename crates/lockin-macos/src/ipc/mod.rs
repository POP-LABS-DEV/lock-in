//! Shared daemon state and Unix-domain-socket gRPC IPC.

pub mod dispatch_device;
pub mod dispatch_enforcer;
pub mod peer;
pub mod relay;
pub mod rpc_value;
pub mod server;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use lockin_proto::common::v1::Platform;
use lockin_proto::ipc::v1::{
    SyncStatusEvent, TrayState, WatchEventsResponse, watch_events_response,
};
use lockin_proto::network::v1::{NetworkClientState, TunnelProtocol, TunnelSummary};
use lockin_proto::sync::v1::PolicyBundle;
use lockin_runtime::identity::DeviceIdentity;
use lockin_sync::engine::SyncEngine;
use lockin_sync::store::SyncStore;
use prost::Message;
use tokio::sync::broadcast;

use crate::browser::BrowserHub;
use crate::hardening::{self, active_mac_protections};
use crate::net::{MacVpnController, extract_endpoint};
use crate::paths::MacPaths;
use crate::seed::macos_startup_bundle;

/// Bluetooth row used by DeviceApi.
#[derive(Clone, Debug, Default)]
pub struct BtDev {
    pub id: String,
    pub name: String,
    pub address: String,
}

pub use crate::companions::{DownloadGuard, LocalCalendarEntry, LocalCalendarStore};

/// Graphical session for the logged-in Mac user.
#[derive(Clone, Debug, Default)]
pub struct GraphicalSession {
    pub home: PathBuf,
    pub username: String,
    pub uid: u32,
}

impl GraphicalSession {
    #[must_use]
    pub fn discover(_hint: Option<&str>) -> Option<Self> {
        let uid = console_uid();
        let home = console_home(uid).or_else(|| std::env::var("HOME").ok().map(PathBuf::from))?;
        let username = std::env::var("USER").unwrap_or_else(|_| {
            home.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("user")
                .to_owned()
        });
        Some(Self {
            home,
            username,
            uid,
        })
    }
}

fn console_uid() -> u32 {
    let output = std::process::Command::new("stat")
        .args(["-f", "%u", "/dev/console"])
        .output()
        .ok();
    output
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or_else(|| {
            std::process::Command::new("id")
                .arg("-u")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0)
        })
}

fn console_home(uid: u32) -> Option<PathBuf> {
    let output = std::process::Command::new("dscl")
        .args([".", "-search", "/Users", "UniqueID", &uid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let user = text.split_whitespace().next()?;
    let home = std::process::Command::new("dscl")
        .args([".", "-read", &format!("/Users/{user}"), "NFSHomeDirectory"])
        .output()
        .ok()?;
    let line = String::from_utf8_lossy(&home.stdout);
    line.split_whitespace().nth(1).map(PathBuf::from)
}

/// Alarm preview using `afplay`.
#[derive(Clone, Default)]
pub struct AlarmAudioPlayer;

impl AlarmAudioPlayer {
    pub fn play(
        &self,
        state_dir: &std::path::Path,
        _session: Option<&GraphicalSession>,
        sound_id: &str,
        _volume_percent: i32,
    ) {
        let sounds = state_dir.join("sounds");
        let target = if crate::companions::is_single_component_filename(sound_id) {
            let path = sounds.join(sound_id);
            match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.file_type().is_file() => {
                    let inside = std::fs::canonicalize(&sounds)
                        .ok()
                        .zip(std::fs::canonicalize(&path).ok())
                        .is_some_and(|(root, canon)| canon.starts_with(root));
                    if inside {
                        path
                    } else {
                        std::path::PathBuf::from("/System/Library/Sounds/Glass.aiff")
                    }
                }
                _ => std::path::PathBuf::from("/System/Library/Sounds/Glass.aiff"),
            }
        } else {
            std::path::PathBuf::from("/System/Library/Sounds/Glass.aiff")
        };
        let _ = std::process::Command::new("afplay").arg(target).spawn();
    }
    pub fn stop(&self) {
        let _ = std::process::Command::new("killall").arg("afplay").status();
    }
}

/// Central shared runtime state.
#[derive(Clone)]
pub struct DaemonState {
    pub paths: MacPaths,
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
    pub sync_tail_lock: Arc<tokio::sync::Mutex<()>>,
    pub local_bundle_seq: Arc<AtomicU64>,
    pub sync_status: Arc<Mutex<SyncStatusEvent>>,
    pub net_meta: Arc<Mutex<MacNetMeta>>,
    pub vpn: MacVpnController,
}

/// Network metadata mirroring Linux.
#[derive(Debug, Clone, Default)]
pub struct MacNetMeta {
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
    /// Open state, seed a bundle if needed.
    ///
    /// # Errors
    /// IO error creating the state directory.
    pub fn open(paths: MacPaths) -> std::io::Result<Self> {
        fs::create_dir_all(&paths.state_dir)?;
        let identity = DeviceIdentity::load_or_create(&paths.state_dir)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let device_id = identity.device_id.clone();
        if !lockin_ffi::flow_edit::has_policy_store(&paths.state_dir) {
            let initial = macos_startup_bundle().encode_to_vec();
            let _ = lockin_ffi::flow_edit::publish_bundle(
                paths.state_dir.to_string_lossy().into_owned(),
                initial,
            );
        }
        let _ = lockin_ffi::read_runtime(paths.state_dir.to_string_lossy().into_owned());
        lockin_ffi::lists::note_site_list_dir(paths.state_dir.to_string_lossy().into_owned());
        let _ =
            lockin_ffi::net::net_open(identity.ed25519_public().to_vec(), Vec::new(), Vec::new());
        lockin_ffi::net::net_set_blocked_log_dir(paths.state_dir.to_string_lossy().into_owned());

        let session = GraphicalSession::discover(None);
        let downloads_dir = session.as_ref().map_or_else(
            || paths.state_dir.join("downloads"),
            |s| s.home.join("Downloads"),
        );
        let (events_tx, _) = broadcast::channel(128);
        let browsers = BrowserHub::open(&paths.state_dir);
        let downloads = DownloadGuard::new(downloads_dir, &paths.state_dir);
        let calendar = LocalCalendarStore::open(&paths.state_dir);
        let sync_store = SyncStore::new(&paths.state_dir);
        let sync_state = sync_store.load_meta().unwrap_or_default();
        let relay_addr = sync_store.relay_addr();
        let host_fallback = hostname();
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
            synced_signal_count: 0,
            synced_facts_summary: String::new(),
            display_name: initial_display_name,
        };
        let net_meta = Arc::new(Mutex::new(MacNetMeta::default()));
        let vpn = MacVpnController::new(paths.state_dir.clone(), paths.is_production());
        let persisted = vpn.restore_persisted(&net_meta);
        if persisted.running {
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
            alarm_audio: AlarmAudioPlayer,
            capture_guard: Arc::new(tokio::sync::Mutex::new(())),
            screen_reconcile_lock: Arc::new(tokio::sync::Mutex::new(())),
            sync_lock: Arc::new(tokio::sync::Mutex::new(())),
            sync_tail_lock: Arc::new(tokio::sync::Mutex::new(())),
            local_bundle_seq: Arc::new(AtomicU64::new(0)),
            sync_status: Arc::new(Mutex::new(initial_sync)),
            net_meta,
            vpn,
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

    #[must_use]
    pub fn trusted_unix_ms_for(files_dir: &str, now_unix_ms: i64) -> i64 {
        let anchored = lockin_ffi::clock::trusted_clock(files_dir.to_owned()).instant_unix_ms;
        if anchored > 0 { anchored } else { now_unix_ms }
    }

    #[must_use]
    pub fn trusted_unix_ms(&self, now_unix_ms: i64) -> i64 {
        Self::trusted_unix_ms_for(&self.files_dir(), now_unix_ms)
    }

    #[must_use]
    pub fn local_utc_offset_minutes() -> i32 {
        let Ok(out) = std::process::Command::new("date").arg("+%z").output() else {
            return 0;
        };
        let s = String::from_utf8_lossy(&out.stdout);
        let t = s.trim();
        if t.len() != 5 {
            return 0;
        }
        let sign = if t.starts_with('-') { -1 } else { 1 };
        let hours: i32 = t[1..3].parse().unwrap_or(0);
        let mins: i32 = t[3..5].parse().unwrap_or(0);
        sign * (hours * 60 + mins)
    }

    #[must_use]
    pub fn read_bundle_bytes(&self) -> Vec<u8> {
        lockin_ffi::bundle_store::read_bundle(self.files_dir()).unwrap_or_default()
    }

    pub fn notify_bundle_changed(&self, bundle_bytes: Vec<u8>) {
        self.local_bundle_seq.fetch_add(1, Ordering::SeqCst);
        let now = Self::now_unix_ms();
        let bundle = PolicyBundle::decode(bundle_bytes.as_slice()).unwrap_or_default();
        let locked = lockin_ffi::flows::protection_active(bundle.commitment.as_ref());
        let prot = active_mac_protections(&bundle);
        hardening::reconcile(&self.paths, locked, &prot);
        let _ = self.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::Bundle(bundle_bytes.clone())),
        });
        let tray = self.build_tray_state(&bundle, now);
        let _ = self.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::TrayState(tray)),
        });
        crate::screen::spawn_reconcile_screen_watch(self.clone(), bundle_bytes.clone());
        self.vpn.refresh_dns_block_table(&bundle_bytes);
        crate::browser::install::write_safari_projection(&self.paths.state_dir, &bundle_bytes, now);
        crate::on_demand::evaluate_and_apply(self);
    }

    pub fn note_lock_engaged(&self) {
        self.notify_bundle_changed(self.read_bundle_bytes());
    }

    #[must_use]
    pub fn build_tray_state(&self, bundle: &PolicyBundle, _now_unix_ms: i64) -> TrayState {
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
            degraded: !crate::screen::permission_granted(),
            status_line: if locked {
                format!("Lock-In: {level_title}")
            } else {
                "Lock-In: Off".to_owned()
            },
            source_edit_active: false,
            source_edit_ends_at_unix_ms: 0,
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
        NetworkClientState {
            tunnels,
            active_id,
            included_packages: meta.included,
            excluded_packages: meta.excluded,
            lan_bypass: meta.lan_bypass,
            service_running: meta.running,
            ..NetworkClientState::default()
        }
        .encode_to_vec()
    }

    /// Best-effort sync. Unpaired devices stay local.
    pub async fn sync_once(&self, explicit_trigger: bool) -> SyncStatusEvent {
        let store = SyncStore::new(&self.paths.state_dir);
        let meta = store.load_meta().unwrap_or_default();
        if meta.account_id.is_empty() {
            let mut status = self
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            status.connected = false;
            if explicit_trigger {
                status.last_error =
                    "Not linked yet. Pair this Mac from the phone or enter a 6-digit code."
                        .to_owned();
            }
            return status.clone();
        }
        let display = store.effective_display_name(&hostname());
        let engine = SyncEngine::new(&self.paths.state_dir, Platform::Macos, &display);
        let local = PolicyBundle::decode(self.read_bundle_bytes().as_slice()).unwrap_or_default();
        let mut status = self
            .sync_status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        match engine.sync_policy_bundle(&local).await {
            Ok(merged) => {
                let bytes = merged.encode_to_vec();
                let _ = lockin_ffi::flow_edit::publish_bundle(self.files_dir(), bytes.clone());
                self.notify_bundle_changed(bytes);
                status.connected = true;
                status.last_synced_unix_ms = Self::now_unix_ms();
                status.last_error.clear();
            }
            Err(err) => {
                status.last_error = err.to_string();
            }
        }
        *self
            .sync_status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status.clone();
        status
    }
}

/// Active Mac protections helper used by copied Linux dispatch.
#[must_use]
pub fn active_linux_protections(
    bundle: &PolicyBundle,
) -> lockin_proto::commitment::v1::LinuxProtections {
    let mac = active_mac_protections(bundle);
    lockin_proto::commitment::v1::LinuxProtections {
        protect_daemon_lifecycle: mac.protect_daemon_lifecycle,
        source_roots: mac.source_roots,
        block_unregistered_browsers: mac.block_unregistered_browsers,
        freeze_policy_files: mac.freeze_policy_files,
        lock_date_time: mac.lock_date_time,
        block_doh_dot: mac.block_doh_dot,
        ..Default::default()
    }
}

fn hostname() -> String {
    std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Mac".to_owned())
}
