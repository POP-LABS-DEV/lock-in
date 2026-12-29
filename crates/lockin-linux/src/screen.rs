//! Linux screen-watch engine: Lock-In v1's per-window Hyprland toplevel-export capture
//! (`lockin-grab`), browser `ViewportCaptureRequest` (JPEG-decoded), false-positive safe-app &
//! black-frame shields, automatic SHA-256 verified model weight download, and `lockin_ffi::screen`
//! ONNX inference + enforcement.
//!
//! All Wayland captures (`lockin-grab` / `grim`) acquire the shared `capture_guard` mutex so
//! Hyprland window closes NEVER race an active screenshare session.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex as GrabMutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lockin_proto::commitment::v1::Grant;
use lockin_proto::common::v1::Platform;
use lockin_proto::detect::v1::{DetectionSource, FrameObservation, ScreenWatchStatus};
use lockin_proto::extension::v1::AdultScreenInstall;
use lockin_proto::ipc::v1::{
    OverlayAction, OverlayCommand, WatchEventsResponse, watch_events_response,
};
use lockin_proto::policy::v1::{EvalContext, Verdict};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, watch};

use crate::browser::native_host::BrowserHub;
use crate::browser::unmanaged::is_browser_setup_title;
use crate::grab::{CAPTURE_MAX_EDGE, GrabSession};
use crate::ipc::DaemonState;
use crate::paths::LinuxPaths;
use crate::screen_pace::{PaceState, Step, Tier, is_big_change, tier_for};
use crate::window::cgroup::is_never_freeze;
use crate::window::hyprland::{
    ScreenWake, VisibleWindow, build_session_cmd, close_window_safe, query_active_window,
    query_visible_windows, watch_screen_events, window_addresses_match,
};
use crate::window::session_env::GraphicalSession;
use crate::window::session_lock::session_is_locked;

mod confirmation;
pub mod holds;

/// Extension ID for Adult Screen Check in `PolicyBundle.extensions`.
pub const ADULT_SCREEN_EXTENSION_ID: &str = "lock-in.extension.vision.adult";

/// Additional shell/bar/launcher/lockscreen apps that screen watch must never capture or close.
const EXTRA_SAFE_SCREEN_APPS: &[&str] = &[
    "waybar",
    "wofi",
    "rofi",
    "fuzzel",
    "bemenu",
    "tofi",
    "walker",
    "swaync",
    "dunst",
    "mako",
    "swaylock",
    "hyprlock",
    "eww",
    "ags",
    "quickshell",
    "qs",
    "hyprpolkitagent",
];

const DEFAULT_SETTLE_MS: i64 = 700;
const DEFAULT_FOCUSED_SAMPLE_MS: i64 = 3_000;
const MIN_SAMPLE_MS: i64 = 2_000;
const MAX_SAMPLE_MS: i64 = 15_000;
const HEAL_RETRY_MS: i64 = 30_000;
const NOTIFY_DEDUPE_MS: i64 = 3_000;
/// Unload secondary/escalation ONNX models (`freepik`, `clip_vision`, `ppocr`, `minilm`)
/// after 2 minutes without use, checked every 30 seconds.
const IDLE_MODEL_TTL_MS: u64 = 120_000;
const IDLE_EVICT_CHECK: Duration = Duration::from_secs(30);
/// Unanimous instant-block threshold: both specialists (and verifier if loaded) are sky-high.
const INSTANT_BLOCK_SPECIALIST_FLOOR: f32 = 0.90;
const INSTANT_BLOCK_VERIFIER_FLOOR: f32 = 0.85;

static WEIGHT_DOWNLOAD_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static FIRST_FRAME_LOGGED: AtomicBool = AtomicBool::new(false);
static LAST_READY_VARIANT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

type VisionJob = Box<dyn FnOnce() + Send + 'static>;

/// Runs all ONNX session operations on one dedicated OS thread (`lockin-vision`) so glibc
/// does not create separate 64 MiB per-thread malloc arenas across Tokio's blocking pool and
/// `malloc_trim(0)` cleanly returns freed ONNX memory to the OS.
fn vision_worker() -> &'static std::sync::mpsc::Sender<VisionJob> {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<VisionJob>> = std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<VisionJob>();
        let _ = std::thread::Builder::new()
            .name("lockin-vision".to_owned())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job();
                }
            });
        tx
    })
}

async fn run_on_vision_thread<T: Send + 'static>(
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, tokio::sync::oneshot::error::RecvError> {
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
    let _ = vision_worker().send(Box::new(move || {
        let _ = reply_tx.send(job());
    }));
    reply_rx.await
}

/// One downloadable model weight entry parsed from `catalog/models.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeightDownloadSpec {
    pub id: String,
    pub relative: String,
    pub url: String,
    pub sha256: String,
    pub optional: bool,
}

/// Returns true if `app_id` is an essential desktop app, terminal, file manager, portal, bar, or
/// Lock-In itself that screen watch must never inspect or close (Lock-In v1 safe-app shield).
#[must_use]
pub fn is_screen_watch_safe_app(app_id: &str) -> bool {
    let norm = app_id.trim().to_ascii_lowercase();
    if norm.is_empty() || is_never_freeze(&norm) {
        return true;
    }
    if norm.starts_with("xdg-desktop-portal") || norm.starts_with("polkit-") {
        return true;
    }
    EXTRA_SAFE_SCREEN_APPS.contains(&norm.as_str())
}

/// Extracts the installed Adult Screen Check variant (`"int8"`, `"fp16"`, `"fp32"`) if enabled.
#[must_use]
pub fn adult_screen_variant(bundle: &PolicyBundle) -> Option<String> {
    let row = bundle.extensions.iter().find(|row| {
        row.enabled
            && row
                .manifest
                .as_ref()
                .is_some_and(|m| m.id == ADULT_SCREEN_EXTENSION_ID)
    })?;
    let install = AdultScreenInstall::decode(row.config.as_slice()).ok()?;
    match install.variant.as_str() {
        "int8" | "fp16" | "fp32" => Some(install.variant),
        _ => None,
    }
}

/// Matches `lockin_ffi::screen`'s exact activation condition: either `bundle.screen_watch.enabled`
/// is set OR the Adult Screen Check extension is installed alongside any enabled `screen_watch` flow.
#[must_use]
pub fn screen_watch_enabled(bundle: &PolicyBundle) -> bool {
    let policy_on = bundle
        .screen_watch
        .as_ref()
        .is_some_and(|watch| watch.enabled);
    let rule_on = adult_screen_variant(bundle).is_some()
        && bundle
            .flows
            .iter()
            .any(|flow| flow.enabled && flow.screen_watch);
    policy_on || rule_on
}

/// Returns true while a background model weight download is currently active.
#[must_use]
pub fn is_weight_download_in_flight() -> bool {
    WEIGHT_DOWNLOAD_IN_FLIGHT.load(Ordering::SeqCst)
}

/// Returns encoded `ScreenWatchStatus` for `EnforcerApi.screenStatus`.
#[must_use]
pub fn screen_status_bytes_for_bundle(bundle: &PolicyBundle) -> Vec<u8> {
    if !screen_watch_enabled(bundle) {
        return ScreenWatchStatus {
            watch_down: false,
            since_unix_ms: 0,
            weight_file: String::new(),
            reason: "disabled".to_owned(),
        }
        .encode_to_vec();
    }
    let live = lockin_ffi::screen::screen_status();
    if live.watch_down && is_weight_download_in_flight() {
        return ScreenWatchStatus {
            watch_down: true,
            since_unix_ms: live.since_unix_ms,
            weight_file: live.weight_file,
            reason: "downloading_weights".to_owned(),
        }
        .encode_to_vec();
    }
    lockin_ffi::screen::screen_status_bytes()
}

/// Initializes or updates the shared `lockin_ffi::screen` session for Linux.
pub fn open_screen_session(
    catalog_path: &Path,
    weights_dir: &Path,
    bundle_bytes: &[u8],
    now_unix_ms: i64,
) -> lockin_ffi::screen::ScreenStatus {
    lockin_ffi::screen::screen_open(
        catalog_path.to_string_lossy().into_owned(),
        weights_dir.to_string_lossy().into_owned(),
        bundle_bytes.to_vec(),
        String::new(),
        now_unix_ms,
    )
}

/// Parses the core Adult Screen Check model weights (`marqo`, `freepik`, and optional YOLOv8n
/// `figure` person detector) from `catalog/models.toml` for `preferred_variant`.
///
/// # Errors
/// Returns an error string if the TOML is malformed or lacks required specialist entries.
pub fn parse_adult_weight_specs(
    catalog_toml: &str,
    preferred_variant: Option<&str>,
) -> Result<Vec<WeightDownloadSpec>, String> {
    let root: toml::Value = toml::from_str(catalog_toml).map_err(|e| e.to_string())?;
    let table = root
        .as_table()
        .ok_or_else(|| "models.toml root is not a table".to_owned())?;
    let mut specs = Vec::new();
    let entries: &[(&str, bool, bool)] = &[
        ("marqo", false, true),
        ("freepik", false, true),
        ("figure", true, false),
        ("clip_vision", true, false),
        ("clip_text", true, false),
    ];
    for &(id, optional, use_preferred) in entries {
        let Some(model) = table.get(id).and_then(toml::Value::as_table) else {
            if optional {
                continue;
            }
            return Err(format!("models.toml missing [{id}]"));
        };
        let default_var = model
            .get("variant")
            .and_then(toml::Value::as_str)
            .unwrap_or("fp16");
        let variants = model
            .get("variants")
            .and_then(toml::Value::as_table)
            .ok_or_else(|| format!("models.toml [{id}] missing variants"))?;
        let chosen = if id == "clip_vision" || id == "clip_text" {
            clip_variant_for_catalog(default_var, variants)
        } else if use_preferred {
            preferred_variant.unwrap_or(default_var)
        } else {
            default_var
        };
        let variant_tbl = variants
            .get(chosen)
            .or_else(|| variants.get(default_var))
            .and_then(toml::Value::as_table)
            .ok_or_else(|| format!("models.toml [{id}] missing variant '{chosen}'"))?;
        let relative = variant_tbl
            .get("file")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("models.toml [{id}.{chosen}] missing file"))?
            .to_owned();
        let url = variant_tbl
            .get("url")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("models.toml [{id}.{chosen}] missing url"))?
            .to_owned();
        let sha256 = variant_tbl
            .get("sha256")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("models.toml [{id}.{chosen}] missing sha256"))?
            .to_owned();
        if !url.is_empty() && url != "fixture" {
            specs.push(WeightDownloadSpec {
                id: id.to_owned(),
                relative,
                url,
                sha256,
                optional,
            });
        }
    }
    if let Some(text) = table.get("clip_text").and_then(toml::Value::as_table) {
        let file = text.get("tokenizer_file").and_then(toml::Value::as_str);
        let url = text.get("tokenizer_url").and_then(toml::Value::as_str);
        let sha256 = text.get("tokenizer_sha256").and_then(toml::Value::as_str);
        if let (Some(file), Some(url), Some(sha256)) = (file, url, sha256)
            && !url.is_empty()
            && url != "fixture"
        {
            specs.push(WeightDownloadSpec {
                id: "clip_text".to_owned(),
                relative: file.to_owned(),
                url: url.to_owned(),
                sha256: sha256.to_owned(),
                optional: true,
            });
        }
    }
    Ok(specs)
}

/// Light under 6 GiB, strong at 14 GiB and up, otherwise standard.
/// A catalog without those three names keeps its own clip variant.
fn clip_variant_for_catalog<'a>(
    default_var: &'a str,
    variants: &'a toml::map::Map<String, toml::Value>,
) -> &'a str {
    if !(variants.contains_key("light")
        && variants.contains_key("standard")
        && variants.contains_key("strong"))
    {
        return default_var;
    }
    clip_variant_for_bytes(mem_total_bytes().unwrap_or(0))
}

fn clip_variant_for_bytes(mem_bytes: u64) -> &'static str {
    const LIGHT_BELOW: u64 = 6 * 1024 * 1024 * 1024;
    const STRONG_AT: u64 = 14 * 1024 * 1024 * 1024;
    if mem_bytes > 0 && mem_bytes < LIGHT_BELOW {
        "light"
    } else if mem_bytes >= STRONG_AT {
        "strong"
    } else {
        "standard"
    }
}

fn mem_total_bytes() -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kib = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    kib.checked_mul(1024)
}

/// Streams a file in 64 KiB chunks to verify its SHA-256 hex digest without loading huge models
/// wholly into memory.
#[must_use]
pub fn verify_file_sha256(path: &Path, expected_hex: &str) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 65_536];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    let digest = hasher.finalize();
    let hex = encode_hex(&digest);
    hex.eq_ignore_ascii_case(expected_hex.trim())
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    out
}

fn download_weight_atomic(spec: &WeightDownloadSpec, weights_dir: &Path) -> Result<(), String> {
    let dest = weights_dir.join(&spec.relative);
    if dest.is_file() && verify_file_sha256(&dest, &spec.sha256) {
        return Ok(());
    }
    let part = dest.with_extension("onnx.part");
    tracing::info!(
        model = %spec.id,
        file = %spec.relative,
        "downloading screen-watch model weight"
    );
    crate::download::curl_to_file(
        &spec.url,
        &part,
        crate::download::DownloadOptions {
            retries: 3,
            retry_delay: Duration::from_secs(2),
            connect_timeout_secs: 20,
            max_time_secs: 600,
        },
    )
    .map_err(|err| format!("{err} for {}", spec.url))?;
    if !verify_file_sha256(&part, &spec.sha256) {
        let _ = fs::remove_file(&part);
        return Err(format!("sha256 mismatch for {}", spec.relative));
    }
    fs::rename(&part, &dest).map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("rename {}: {e}", dest.display())
    })?;
    tracing::info!(
        model = %spec.id,
        file = %spec.relative,
        "verified and installed screen-watch model weight"
    );
    Ok(())
}

/// Reconciles `lockin_ffi::screen` with the current bundle on a background blocking task,
/// triggering a single-flight SHA-256 verified weight download when enabled weights are missing.
pub fn spawn_reconcile_screen_watch(state: DaemonState, bundle_bytes: Vec<u8>) {
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };
    handle.spawn(async move {
        let _guard = state.screen_reconcile_lock.lock().await;
        let bundle = PolicyBundle::decode(bundle_bytes.as_slice()).unwrap_or_default();
        let enabled = screen_watch_enabled(&bundle);
        let variant = adult_screen_variant(&bundle);
        let paths = state.paths.clone();
        let now = DaemonState::now_unix_ms();

        let Some(catalog_path) = paths.resolve_models_catalog() else {
            if enabled || variant.is_some() {
                tracing::warn!(
                    expected = %paths.models_catalog.display(),
                    "screen watch enabled but models.toml catalog not found"
                );
            }
            return;
        };

        // Fast path: if the ONNX session is already healthy for this exact variant, skip
        // re-hashing ~340 MB of weights on disk and only refresh compiled flows in place.
        let already_ready = enabled
            && !lockin_ffi::screen::screen_status().watch_down
            && LAST_READY_VARIANT
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_deref()
                == variant.as_deref();
        if already_ready {
            let catalog_for_open = catalog_path.clone();
            let weights_for_open = paths.vision_weights_dir.clone();
            let bytes_for_open = bundle_bytes.clone();
            let _ = run_on_vision_thread(move || {
                open_screen_session(&catalog_for_open, &weights_for_open, &bytes_for_open, now)
            })
            .await;
            return;
        }

        // Pre-download & verify weights whenever the Adult screen check extension is installed
        // (matching Android UX) so toggling a Screen Check rule on activates immediately.
        let missing_specs = if enabled || variant.is_some() {
            let catalog_for_check = catalog_path.clone();
            let weights_for_check = paths.vision_weights_dir.clone();
            let variant_for_check = variant.clone();
            tokio::task::spawn_blocking(move || {
                let text = fs::read_to_string(&catalog_for_check).ok()?;
                let specs = parse_adult_weight_specs(&text, variant_for_check.as_deref()).ok()?;
                let missing: Vec<WeightDownloadSpec> = specs
                    .into_iter()
                    .filter(|s| {
                        let p = weights_for_check.join(&s.relative);
                        !(p.is_file() && verify_file_sha256(&p, &s.sha256))
                    })
                    .collect();
                Some(missing)
            })
            .await
            .ok()
            .flatten()
            .unwrap_or_default()
        } else {
            Vec::new()
        };

        let missing_required = missing_specs.iter().any(|s| !s.optional);

        let catalog_for_open = catalog_path.clone();
        let weights_for_open = paths.vision_weights_dir.clone();
        let bytes_for_open = bundle_bytes.clone();
        if let Ok(status) = run_on_vision_thread(move || {
            let status =
                open_screen_session(&catalog_for_open, &weights_for_open, &bytes_for_open, now);
            if !enabled {
                crate::sys_native::trim_heap();
            }
            status
        })
        .await
        {
            if !enabled {
                *LAST_READY_VARIANT
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                if !missing_specs.is_empty() {
                    tracing::info!(
                        variant = variant.as_deref().unwrap_or("default"),
                        missing_count = missing_specs.len(),
                        "pre-downloading screen-watch weights for installed Adult extension"
                    );
                }
            } else if status.watch_down {
                *LAST_READY_VARIANT
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                tracing::info!(
                    reason = %status.reason,
                    missing_count = missing_specs.len(),
                    "screen watch pending model weights"
                );
            } else {
                *LAST_READY_VARIANT
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = variant.clone();
                tracing::info!(
                    weights = %status.weight_file,
                    "screen watch ONNX session ready"
                );
            }
        }

        // Download any missing required or optional (`figure`) weights in a single-flight worker.
        if !missing_specs.is_empty() && !WEIGHT_DOWNLOAD_IN_FLIGHT.swap(true, Ordering::SeqCst) {
            let dl_state = state.clone();
            let dl_catalog = catalog_path;
            let dl_weights = paths.vision_weights_dir;
            tokio::spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    let mut required_ok = true;
                    for spec in &missing_specs {
                        if let Err(err) = download_weight_atomic(spec, &dl_weights) {
                            if spec.optional {
                                tracing::warn!(
                                    model = %spec.id,
                                    %err,
                                    "optional screen-watch model download failed (failing open)"
                                );
                            } else {
                                tracing::warn!(
                                    model = %spec.id,
                                    %err,
                                    "required screen-watch model download failed"
                                );
                                required_ok = false;
                            }
                        }
                    }
                    (required_ok, dl_weights)
                })
                .await;

                WEIGHT_DOWNLOAD_IN_FLIGHT.store(false, Ordering::SeqCst);

                if let Ok((required_ok, dl_weights)) = res
                    && (required_ok || !missing_required)
                {
                    let _reconcile = dl_state.screen_reconcile_lock.lock().await;
                    let latest = dl_state.read_bundle_bytes();
                    let latest_bundle =
                        PolicyBundle::decode(latest.as_slice()).unwrap_or_default();
                    let now2 = DaemonState::now_unix_ms();
                    if let Ok(status) = run_on_vision_thread(move || {
                        open_screen_session(&dl_catalog, &dl_weights, &latest, now2)
                    })
                    .await
                    {
                        if !screen_watch_enabled(&latest_bundle) {
                            tracing::info!(
                                "screen-watch weights ready on disk (waiting for an enabled screen-watch rule)"
                            );
                        } else if status.watch_down {
                            tracing::warn!(
                                reason = %status.reason,
                                "screen watch failed to open after weight download"
                            );
                        } else {
                            tracing::info!(
                                weights = %status.weight_file,
                                "screen watch ONNX session ready after weight download"
                            );
                        }
                    }
                }
            });
        }
    });
}

/// Removes downloaded vision weights from disk when the Adult Screen Check extension is removed.
pub fn purge_vision_weights(paths: &LinuxPaths) {
    if paths.vision_weights_dir.exists() {
        if let Err(err) = fs::remove_dir_all(&paths.vision_weights_dir) {
            tracing::warn!(
                path = %paths.vision_weights_dir.display(),
                %err,
                "failed to remove vision weights directory"
            );
        } else {
            tracing::info!(
                path = %paths.vision_weights_dir.display(),
                "removed vision weights directory"
            );
        }
    }
}

enum CapturedFrame {
    BrowserViewport {
        req_id: String,
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    },
    Toplevel {
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    },
}

impl CapturedFrame {
    fn pixels(&self) -> (&[u8], u32, u32) {
        match self {
            Self::BrowserViewport {
                rgba,
                width,
                height,
                ..
            }
            | Self::Toplevel {
                rgba,
                width,
                height,
            } => (rgba, *width, *height),
        }
    }

    fn into_parts(self) -> (Option<String>, Vec<u8>, u32, u32) {
        match self {
            Self::BrowserViewport {
                req_id,
                rgba,
                width,
                height,
            } => (Some(req_id), rgba, width, height),
            Self::Toplevel {
                rgba,
                width,
                height,
            } => (None, rgba, width, height),
        }
    }
}

struct FlowPace {
    settle_ms: i64,
    focused_interval_ms: i64,
    unfocused_interval_ms: i64,
    skip_hash_distance: u32,
}

fn pace_for_bundle(bundle: &PolicyBundle) -> FlowPace {
    let flow = bundle.flows.iter().find(|f| f.enabled && f.screen_watch);
    let sw = bundle.screen_watch.as_ref();

    let raw_settle = flow
        .map(|f| i64::from(f.settle_ms))
        .filter(|&v| v > 0)
        .or_else(|| sw.map(|w| i64::from(w.settle_ms)).filter(|&v| v > 0))
        .unwrap_or(DEFAULT_SETTLE_MS);
    let settle_ms = raw_settle.clamp(300, 3_000);

    let raw_sample = flow
        .map(|f| i64::from(f.sample_interval_ms))
        .filter(|&v| v > 0)
        .or_else(|| {
            flow.map(|f| i64::from(f.scroll_sample_ms))
                .filter(|&v| v > 0)
        })
        .or_else(|| sw.map(|w| i64::from(w.scroll_sample_ms)).filter(|&v| v > 0))
        .unwrap_or(DEFAULT_FOCUSED_SAMPLE_MS);
    let focused_interval_ms = raw_sample.clamp(MIN_SAMPLE_MS, MAX_SAMPLE_MS);
    let unfocused_interval_ms = (focused_interval_ms * 3).max(10_000);

    let configured_skip = flow
        .map(|f| f.skip_hash_distance)
        .filter(|&v| v > 0)
        .or_else(|| sw.map(|w| w.skip_hash_distance).filter(|&v| v > 0))
        .unwrap_or(2);
    let skip_hash_distance = u32::try_from(configured_skip.clamp(0, 12)).unwrap_or(2);

    FlowPace {
        settle_ms,
        focused_interval_ms,
        unfocused_interval_ms,
        skip_hash_distance,
    }
}

/// Runs the continuous Linux screen-watch background loop (v1 per-window Hyprland strategy).
#[allow(clippy::too_many_lines)]
fn next_capture_wait(pace_state: &HashMap<String, PaceState>, now: i64) -> Duration {
    let delay = pace_state
        .values()
        .map(|window| window.next_due_ms)
        .min()
        .map_or(1_000, |due| (due - now).max(0));
    let millis = u64::try_from(delay).unwrap_or(0).clamp(200, 60_000);
    Duration::from_millis(millis)
}

/// Completes when a Hyprland window event arrives. A closed channel clears the slot so the
/// caller reconnects, and reports no event.
async fn await_screen_event(
    slot: &mut Option<tokio::sync::mpsc::Receiver<ScreenWake>>,
) -> Option<ScreenWake> {
    let event = if let Some(rx) = slot.as_mut() {
        rx.recv().await
    } else {
        std::future::pending().await
    };
    if event.is_none() {
        *slot = None;
    }
    event
}

fn note_screen_wake(
    event: ScreenWake,
    layout_changed: &mut bool,
    titles: &mut Vec<(String, String)>,
) {
    match event {
        ScreenWake::Layout => *layout_changed = true,
        ScreenWake::Title { address, title } => titles.push((address, title)),
    }
}

/// Applies titles that have already settled. Each one pulls only that window's capture
/// forward. The address from the socket has no `0x` prefix.
fn apply_stable_titles(
    pace_state: &mut HashMap<String, PaceState>,
    titles: &[(String, String)],
    focused_addr: Option<&str>,
    now: i64,
    settle_ms: i64,
) {
    for (event_addr, title) in titles {
        let key = pace_state
            .keys()
            .find(|stored| window_addresses_match(stored, event_addr))
            .cloned();
        let Some(key) = key else {
            continue;
        };
        let focused = focused_addr.is_some_and(|addr| window_addresses_match(addr, event_addr));
        pull_forward(pace_state, &key, title, focused, now, settle_ms);
    }
}

/// An event brings an idle window back to the settle delay, but never postpones a capture that
/// is already due sooner.
fn pull_forward(
    pace_state: &mut HashMap<String, PaceState>,
    address: &str,
    title: &str,
    focused: bool,
    now: i64,
    settle_ms: i64,
) {
    let Some(window) = pace_state.get_mut(address) else {
        return;
    };
    if !focused && window.title == title {
        return;
    }
    window.note(Step::BigChange);
    window.title = title.to_owned();
    let due = now.saturating_add(settle_ms);
    if window.next_due_ms > due {
        window.next_due_ms = due;
    }
}

struct Cadence<'a> {
    now: i64,
    pace: &'a FlowPace,
    on_ac: bool,
}

fn note_idle(
    pace_state: &mut HashMap<String, PaceState>,
    win: &VisibleWindow,
    cadence: &Cadence<'_>,
) {
    let window = paced(pace_state, win);
    window.note(Step::Unchanged);
    schedule(window, win.focused, cadence);
}

fn note_change(
    pace_state: &mut HashMap<String, PaceState>,
    win: &VisibleWindow,
    rgba: &[u8],
    width: u32,
    height: u32,
    cadence: &Cadence<'_>,
) {
    let fresh = frame_thumb(rgba, width, height);
    let big = {
        let prev = pace_state
            .get(&win.address)
            .and_then(|window| window.thumb.as_deref());
        let relaxed = pace_state
            .get(&win.address)
            .is_some_and(|window| window.tier == Tier::Relaxed);
        !relaxed || change_size(prev, fresh.as_deref()).is_none_or(is_big_change)
    };
    let window = paced(pace_state, win);
    window.note(if big {
        Step::BigChange
    } else {
        Step::SmallChange
    });
    if fresh.is_some() {
        window.thumb = fresh;
    }
    window.title.clone_from(&win.title);
    schedule(window, win.focused, cadence);
}

fn paced<'a>(
    pace_state: &'a mut HashMap<String, PaceState>,
    win: &VisibleWindow,
) -> &'a mut PaceState {
    let tier = tier_for(&win.app_id);
    pace_state
        .entry(win.address.clone())
        .or_insert_with(|| PaceState::new(tier))
}

fn schedule(window: &mut PaceState, focused: bool, cadence: &Cadence<'_>) {
    let wait = window.wait_ms(
        focused,
        cadence.pace.focused_interval_ms,
        cadence.pace.unfocused_interval_ms,
        cadence.pace.settle_ms,
        cadence.on_ac,
    );
    window.next_due_ms = cadence.now.saturating_add(wait);
}

fn frame_thumb(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    #[cfg(feature = "vision")]
    {
        let (Ok(w), Ok(h)) = (usize::try_from(width), usize::try_from(height)) else {
            return None;
        };
        lockin_vision::thumbnail(rgba, w, h, 0, 0)
    }
    #[cfg(not(feature = "vision"))]
    {
        let _ = (rgba, width, height);
        None
    }
}

fn change_size(prev: Option<&[u8]>, fresh: Option<&[u8]>) -> Option<usize> {
    #[cfg(feature = "vision")]
    {
        Some(lockin_vision::changed_tiles(prev?, fresh?))
    }
    #[cfg(not(feature = "vision"))]
    {
        let _ = (prev, fresh);
        None
    }
}

type CutoffKey = Option<(Option<u32>, Option<u32>)>;

struct FrameBaseline {
    hash: u64,
    cutoffs: CutoffKey,
}

impl FrameBaseline {
    fn unchanged_at(&self, hash: u64, cutoffs: CutoffKey, distance: u32) -> bool {
        self.cutoffs == cutoffs && (self.hash ^ hash).count_ones() <= distance
    }
}

pub async fn run_screen_watch_loop(state: DaemonState, mut shutdown_rx: watch::Receiver<bool>) {
    let mut pace_state: HashMap<String, PaceState> = HashMap::new();
    let mut last_hash_by_addr: HashMap<String, FrameBaseline> = HashMap::new();
    let mut last_notify_ms: HashMap<String, i64> = HashMap::new();
    let mut last_focused_addr: Option<String> = None;
    let mut focus_changed_ms: i64 = 0;
    let mut last_observed_addr: Option<String> = None;
    let mut last_heal_attempt_ms: i64 = 0;
    let mut last_evict_check = std::time::Instant::now();
    let grab = Arc::new(GrabMutex::new(GrabSession::new(
        state.paths.resolve_grab_helper(),
    )));
    let mut event_rx: Option<tokio::sync::mpsc::Receiver<ScreenWake>> = None;
    let mut watcher_sig: Option<String> = None;

    loop {
        if last_evict_check.elapsed() >= IDLE_EVICT_CHECK {
            last_evict_check = std::time::Instant::now();
            if let Ok(evicted) = run_on_vision_thread(|| {
                let n = lockin_ffi::screen::screen_evict_idle_models(IDLE_MODEL_TTL_MS);
                if n > 0 {
                    crate::sys_native::trim_heap();
                }
                n
            })
            .await
                && evicted > 0
            {
                tracing::info!(
                    evicted,
                    ttl_ms = IDLE_MODEL_TTL_MS,
                    "unloaded idle screen-watch ONNX models and trimmed heap"
                );
            }
        }
        let now = DaemonState::now_unix_ms();
        let wait = next_capture_wait(&pace_state, now);
        let mut layout_changed = false;
        let mut title_updates: Vec<(String, String)> = Vec::new();
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            () = tokio::time::sleep(wait) => {}
            event = await_screen_event(&mut event_rx) => {
                if let Some(event) = event {
                    note_screen_wake(event, &mut layout_changed, &mut title_updates);
                }
            }
        }
        if let Some(rx) = event_rx.as_mut() {
            while let Ok(event) = rx.try_recv() {
                note_screen_wake(event, &mut layout_changed, &mut title_updates);
            }
        }
        if *shutdown_rx.borrow() {
            break;
        }

        let now = DaemonState::now_unix_ms();
        let bundle_bytes = state.read_bundle_bytes();
        let bundle = PolicyBundle::decode(bundle_bytes.as_slice()).unwrap_or_default();
        if !screen_watch_enabled(&bundle) {
            pace_state.clear();
            last_hash_by_addr.clear();
            last_focused_addr = None;
            continue;
        }

        let status = lockin_ffi::screen::screen_status();
        if status.watch_down {
            if !is_weight_download_in_flight()
                && now.saturating_sub(last_heal_attempt_ms) >= HEAL_RETRY_MS
            {
                last_heal_attempt_ms = now;
                spawn_reconcile_screen_watch(state.clone(), bundle_bytes);
            }
            continue;
        }

        let Some(sess) = GraphicalSession::discover(None)
            .filter(|s| s.hyprland_event_socket().is_some() || s.wayland_display.is_some())
        else {
            continue;
        };

        // hyprlock does not steal activewindow; skip capture/close while locked so a paused
        // browser viewport or false-positive frame never closes apps under the lockscreen.
        if session_is_locked(sess.uid) {
            continue;
        }

        let is_hyprland = sess.hyprland_signature.is_some();
        if is_hyprland && watcher_sig.as_deref() != sess.hyprland_signature.as_deref() {
            let (tx, rx) = tokio::sync::mpsc::channel(16);
            tokio::spawn(watch_screen_events(sess.clone(), tx));
            event_rx = Some(rx);
            watcher_sig.clone_from(&sess.hyprland_signature);
        }
        let pace = pace_for_bundle(&bundle);
        apply_stable_titles(
            &mut pace_state,
            &title_updates,
            last_focused_addr.as_deref(),
            now,
            pace.settle_ms,
        );
        // A settled title only moves that window's capture schedule. Listing windows
        // shells out to hyprctl three times, so skip it until a capture is due or the
        // window set may have changed.
        let capture_due =
            pace_state.is_empty() || pace_state.values().any(|window| now >= window.next_due_ms);
        if !layout_changed && !capture_due {
            continue;
        }
        let sess_query = sess.clone();
        let visible = tokio::task::spawn_blocking(move || {
            if is_hyprland {
                query_visible_windows(&sess_query)
            } else {
                query_active_window(&sess_query)
                    .map(|w| VisibleWindow {
                        address: w.address,
                        app_id: w.app_id,
                        raw_class: w.raw_class,
                        title: w.title,
                        pid: w.pid,
                        focused: true,
                    })
                    .into_iter()
                    .collect()
            }
        })
        .await
        .unwrap_or_default();

        if visible.is_empty() {
            continue;
        }

        let live_addrs: HashSet<&str> = visible.iter().map(|w| w.address.as_str()).collect();
        pace_state.retain(|addr, _| live_addrs.contains(addr.as_str()));
        last_hash_by_addr.retain(|addr, _| live_addrs.contains(addr.as_str()));

        let focused_addr = visible
            .iter()
            .find(|w| w.focused)
            .map(|w| w.address.clone());
        if focused_addr != last_focused_addr {
            last_focused_addr = focused_addr;
            focus_changed_ms = now;
        }

        let on_ac = crate::companions::power::on_ac_power();

        for win in &visible {
            if *shutdown_rx.borrow() {
                return;
            }
            if is_screen_watch_safe_app(&win.app_id) || is_browser_setup_title(&win.title) {
                continue;
            }
            if win.focused && now.saturating_sub(focus_changed_ms) < pace.settle_ms {
                continue;
            }
            if layout_changed {
                pull_forward(
                    &mut pace_state,
                    &win.address,
                    &win.title,
                    win.focused,
                    now,
                    pace.settle_ms,
                );
            }
            // Policy reconcile runs independently. Use the cutoffs the scorer
            // has actually loaded so a static frame cannot inherit an old Allow.
            let cutoffs = lockin_ffi::screen::screen_effective_cutoffs(&win.app_id)
                .map(|(primary, confirm)| (primary.map(f32::to_bits), confirm.map(f32::to_bits)));
            let cutoff_changed = last_hash_by_addr
                .get(&win.address)
                .is_some_and(|prior| prior.cutoffs != cutoffs);
            if !cutoff_changed
                && pace_state
                    .get(&win.address)
                    .is_some_and(|window| now < window.next_due_ms)
            {
                continue;
            }

            let Some(captured) = capture_window_frame(
                win,
                &sess,
                is_hyprland,
                &grab,
                &state.browsers,
                &state.capture_guard,
            )
            .await
            else {
                continue;
            };

            let skip_unchanged =
                crate::companions::power::skip_unchanged_frames(&state.paths.state_dir);
            let (rgba_ref, w, h) = captured.pixels();
            let ahash = average_hash_rgba(rgba_ref, w, h);
            let changed = !skip_unchanged
                || last_hash_by_addr.get(&win.address).is_none_or(|prior| {
                    !prior.unchanged_at(ahash, cutoffs, pace.skip_hash_distance)
                });
            let cadence = Cadence {
                now,
                pace: &pace,
                on_ac,
            };
            if changed {
                note_change(&mut pace_state, win, rgba_ref, w, h, &cadence);
            } else {
                note_idle(&mut pace_state, win, &cadence);
                continue;
            }

            // If we switched window addresses since the previous ONNX call (e.g. two browser
            // windows side-by-side sharing `app_id`), clear `lockin_ffi`'s single-app pHash so
            // window B is never falsely dropped as unchanged from window A.
            let addr_changed = last_observed_addr.as_deref() != Some(win.address.as_str());
            last_observed_addr = Some(win.address.clone());

            let ctx_bytes = build_live_eval_context(&state, &bundle, now).encode_to_vec();
            let (viewport_req_id, rgba, width, height) = captured.into_parts();
            let app_id = win.app_id.clone();

            let wall_t0 = std::time::Instant::now();
            let Ok((observed, cpu_ns)) = run_on_vision_thread(move || {
                let cpu_t0 = crate::companions::power::thread_cpu_nanos();
                if addr_changed {
                    lockin_ffi::screen::screen_clear_last_hash(String::new());
                }
                lockin_ffi::screen::screen_set_context(ctx_bytes);
                let res = lockin_ffi::screen::screen_observe_candidate(
                    &app_id, &rgba, width, height, now,
                );
                let cpu_delta = (crate::companions::power::thread_cpu_nanos() - cpu_t0).max(0);
                (res, cpu_delta)
            })
            .await
            else {
                continue;
            };
            let wall_ms = i64::try_from(wall_t0.elapsed().as_millis()).unwrap_or(0);
            let measured_cpu_ns = if cpu_ns > 0 {
                cpu_ns
            } else {
                wall_ms.saturating_mul(1_000_000)
            };
            crate::companions::power::record_work(
                &state.paths.state_dir,
                lockin_proto::activity::v1::ResourceScopeKind::Feature,
                crate::companions::power_report::FEATURE_SCREEN_WATCH,
                measured_cpu_ns,
                wall_ms,
                1,
                now,
            );
            if bundle.extensions.iter().any(|e| {
                e.manifest
                    .as_ref()
                    .is_some_and(|m| m.id == crate::companions::power_report::EXT_VISION_ADULT)
            }) {
                crate::companions::power::record_work(
                    &state.paths.state_dir,
                    lockin_proto::activity::v1::ResourceScopeKind::Extension,
                    crate::companions::power_report::EXT_VISION_ADULT,
                    measured_cpu_ns,
                    wall_ms,
                    1,
                    now,
                );
            }

            if observed.watch_down {
                tracing::warn!(
                    app_id = %win.app_id,
                    "screen watch reported down during observe"
                );
                break;
            }

            if observed.decision == "block" {
                last_hash_by_addr.remove(&win.address);
                lockin_ffi::screen::screen_clear_last_hash(String::new());
                let (falcons, five, five_parts, crop) = observation_summary(&observed.observation);
                let instant = is_unanimous_instant_block(&observed.observation);
                let (final_observed, final_viewport_req_id, final_w, final_h) = if instant {
                    (observed, viewport_req_id, width, height)
                } else {
                    tracing::info!(
                        app_id = %win.app_id,
                        title = %win.title,
                        address = %win.address,
                        flow_id = %observed.flow_id,
                        falcons = %falcons,
                        five = %five,
                        five_parts = %five_parts,
                        crop = %crop,
                        "screen watch candidate hit; checking up to two more frames"
                    );
                    let recheck = confirmation::confirm(|| {
                        recheck_screen_hit(&state, &bundle, win, &sess, &grab, &observed.flow_id)
                    });
                    let result = tokio::select! {
                        _ = shutdown_rx.changed() => return,
                        result = recheck => result,
                    };
                    let Some(result) = result else {
                        tracing::info!(
                            app_id = %win.app_id, flow_id = %observed.flow_id,
                            "screen watch candidate not confirmed"
                        );
                        continue;
                    };
                    result
                };

                if !same_screen_target(&sess, win).await {
                    continue;
                }
                let (falcons, five, five_parts, crop) =
                    observation_summary(&final_observed.observation);
                tracing::warn!(
                    app_id = %win.app_id,
                    title = %win.title,
                    address = %win.address,
                    focused = win.focused,
                    size = %format!("{final_w}x{final_h}"),
                    flow_id = %final_observed.flow_id,
                    falcons = %falcons,
                    five = %five,
                    five_parts = %five_parts,
                    crop = %crop,
                    instant,
                    elapsed_ms = final_observed.elapsed_ms,
                    ocr_ran = final_observed.ocr_ran,
                    via_browser = final_viewport_req_id.is_some(),
                    "screen watch blocked window"
                );
                enforce_screen_block(
                    &state,
                    &sess,
                    &bundle,
                    win,
                    final_viewport_req_id.as_deref(),
                    &final_observed,
                    DaemonState::now_unix_ms(),
                    &mut last_notify_ms,
                )
                .await;
            } else {
                last_hash_by_addr.insert(
                    win.address.clone(),
                    FrameBaseline {
                        hash: ahash,
                        cutoffs,
                    },
                );
                if !observed.dropped && !FIRST_FRAME_LOGGED.swap(true, Ordering::SeqCst) {
                    let (falcons, five, five_parts, crop) =
                        observation_summary(&observed.observation);
                    tracing::info!(
                        app_id = %win.app_id,
                        focused = win.focused,
                        size = %format!("{width}x{height}"),
                        falcons = %falcons,
                        five = %five,
                        five_parts = %five_parts,
                        crop = %crop,
                        via_browser = viewport_req_id.is_some(),
                        decision = %observed.decision,
                        elapsed_ms = observed.elapsed_ms,
                        "screen watch active: first frame evaluated"
                    );
                } else {
                    let (falcons, five, five_parts, crop) =
                        observation_summary(&observed.observation);
                    tracing::debug!(
                        app_id = %win.app_id,
                        address = %win.address,
                        focused = win.focused,
                        size = %format!("{width}x{height}"),
                        falcons = %falcons,
                        five = %five,
                        five_parts = %five_parts,
                        crop = %crop,
                        fate = %observed.fate,
                        decision = %observed.decision,
                        elapsed_ms = observed.elapsed_ms,
                        "screen watch frame allowed"
                    );
                }
            }
        }
    }
}

async fn recheck_screen_hit(
    state: &DaemonState,
    bundle: &PolicyBundle,
    win: &VisibleWindow,
    session: &GraphicalSession,
    grab: &Arc<GrabMutex<GrabSession>>,
    flow_id: &str,
) -> confirmation::Recheck<(lockin_ffi::screen::ScreenResult, Option<String>, u32, u32)> {
    use confirmation::Recheck::{Match, Miss, TargetChanged};

    if !same_screen_target(session, win).await {
        return TargetChanged;
    }
    let Some(frame) = capture_window_frame(
        win,
        session,
        session.hyprland_signature.is_some(),
        grab,
        &state.browsers,
        &state.capture_guard,
    )
    .await
    else {
        return Miss;
    };
    let now = DaemonState::now_unix_ms();
    let ctx = build_live_eval_context(state, bundle, now).encode_to_vec();
    let (req_id, rgba, w, h) = frame.into_parts();
    let app_id = win.app_id.clone();
    let Ok(result) = run_on_vision_thread(move || {
        lockin_ffi::screen::screen_clear_last_hash(String::new());
        lockin_ffi::screen::screen_set_context(ctx);
        lockin_ffi::screen::screen_observe_candidate(&app_id, &rgba, w, h, now)
    })
    .await
    else {
        return Miss;
    };
    if !result.watch_down && result.decision == "block" && result.flow_id == flow_id {
        Match((result, req_id, w, h))
    } else {
        Miss
    }
}

async fn same_screen_target(session: &GraphicalSession, win: &VisibleWindow) -> bool {
    if session_is_locked(session.uid) {
        return false;
    }
    let session = session.clone();
    let win = win.clone();
    tokio::task::spawn_blocking(move || {
        if session.hyprland_signature.is_some() {
            query_visible_windows(&session).iter().any(|live| {
                live.address == win.address
                    && live.app_id == win.app_id
                    && live.pid == win.pid
                    && live.title == win.title
                    && live.focused == win.focused
            })
        } else {
            query_active_window(&session).is_some_and(|live| {
                live.address == win.address
                    && live.app_id == win.app_id
                    && live.pid == win.pid
                    && live.title == win.title
            })
        }
    })
    .await
    .unwrap_or(false)
}

async fn capture_window_frame(
    win: &VisibleWindow,
    session: &GraphicalSession,
    is_hyprland: bool,
    grab: &Arc<GrabMutex<GrabSession>>,
    browsers: &BrowserHub,
    capture_guard: &Arc<Mutex<()>>,
) -> Option<CapturedFrame> {
    // 1. For the focused window of a connected browser, prefer ViewportCaptureRequest
    //    (zero compositor overhead + clean in-place tab redirect to blocked.html).
    if win.focused
        && browsers.is_connected(&win.app_id)
        && let Some((req_id, res)) = browsers
            .request_viewport_capture(
                &win.app_id,
                i32::try_from(CAPTURE_MAX_EDGE).unwrap_or(640),
                75,
            )
            .await
        && res.ok
        && !res.jpeg_bytes.is_empty()
        && let Some((rgba, width, height)) = decode_frame_to_rgba(&res.jpeg_bytes)
        && !frame_is_black_rgba(&rgba, width, height)
    {
        return Some(CapturedFrame::BrowserViewport {
            req_id,
            rgba,
            width,
            height,
        });
    }

    // 2. Per-window Hyprland toplevel export via `lockin-grab` (catches unfocused split panes,
    //    floating windows, PiP video windows, native apps, and browser pages viewport couldn't grab).
    if is_hyprland {
        let grab = Arc::clone(grab);
        let sess = session.clone();
        let addr = win.address.clone();
        let _guard = capture_guard.lock().await;
        let frame = tokio::task::spawn_blocking(move || {
            grab.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .capture(&sess, &addr, CAPTURE_MAX_EDGE)
        })
        .await
        .ok()??;
        let (rgba, width, height) = frame;
        if frame_is_black_rgba(&rgba, width, height) {
            return None;
        }
        return Some(CapturedFrame::Toplevel {
            rgba,
            width,
            height,
        });
    }

    // 3. Non-Hyprland Wayland fallback (`grim -t ppm -s 0.5 -`), focused window only.
    if !win.focused {
        return None;
    }
    let sess = session.clone();
    let _guard = capture_guard.lock().await;
    let output = tokio::task::spawn_blocking(move || {
        build_session_cmd(&sess, "grim", &["-t", "ppm", "-s", "0.5", "-"])
            .output()
            .ok()
    })
    .await
    .ok()??;
    if !output.status.success() {
        return None;
    }
    let (rgba, width, height) = parse_ppm_p6(&output.stdout)?;
    if frame_is_black_rgba(&rgba, width, height) {
        return None;
    }
    Some(CapturedFrame::Toplevel {
        rgba,
        width,
        height,
    })
}

#[allow(clippy::too_many_arguments)]
async fn enforce_screen_block(
    state: &DaemonState,
    session: &GraphicalSession,
    bundle: &PolicyBundle,
    win: &VisibleWindow,
    viewport_req_id: Option<&str>,
    observed: &lockin_ffi::screen::ScreenResult,
    now_unix_ms: i64,
    last_notify_ms: &mut HashMap<String, i64>,
) {
    let verdict = Verdict::decode(observed.verdict.as_slice()).ok();
    if let Some(verdict) = verdict.as_ref() {
        if let Err(err) = holds::note(
            &state.paths.state_dir,
            &win.app_id,
            bundle,
            verdict,
            now_unix_ms,
        ) {
            tracing::warn!(%err, "could not save Screen Watch hold");
        }
        if let Err(err) = lockin_ffi::runtime::record_package_strike(
            state.files_dir(),
            win.app_id.clone(),
            verdict.flow_id.clone(),
            "screen".to_owned(),
            now_unix_ms,
            DaemonState::local_utc_offset_minutes(),
        ) {
            tracing::warn!(%err, "could not record confirmed Screen Watch strike");
        }
    }
    if let Some(req_id) = viewport_req_id {
        let redirected = state
            .browsers
            .send_screen_block(
                &win.app_id,
                req_id,
                &observed.flow_id,
                "Blocked by Screen Watch.",
                &observed.explanation,
            )
            .await;
        if redirected {
            notify_screen_blocked_deduped(session, &win.app_id, now_unix_ms, last_notify_ms);
            return;
        }
    }

    if let Some(verdict) = verdict.as_ref() {
        let moment = lockin_policy::block_moment(bundle, verdict, now_unix_ms, &win.app_id);
        let _ = state.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::OverlayCommand(
                OverlayCommand {
                    action: i32::from(OverlayAction::Show),
                    moment: Some(moment),
                    app_id: win.app_id.clone(),
                    window_address: win.address.clone(),
                    countdown_seconds: 0,
                    allow_ask_buddy: true,
                },
            )),
        });
    }

    let _ = close_window_safe(session, &win.address, &state.capture_guard).await;
    notify_screen_blocked_deduped(session, &win.app_id, now_unix_ms, last_notify_ms);
}

fn notify_screen_blocked_deduped(
    session: &GraphicalSession,
    app_id: &str,
    now_unix_ms: i64,
    last_notify_ms: &mut HashMap<String, i64>,
) {
    if last_notify_ms
        .get(app_id)
        .is_some_and(|&prev| now_unix_ms.saturating_sub(prev) < NOTIFY_DEDUPE_MS)
    {
        return;
    }
    last_notify_ms.insert(app_id.to_owned(), now_unix_ms);
    let _ = build_session_cmd(
        session,
        "notify-send",
        &[
            "-u",
            "normal",
            "-a",
            "Lock-In",
            "Screen Watch",
            "Blocked screen content.",
        ],
    )
    .spawn();
}

/// Local block-release grants joined onto the grants already loaded for evaluation.
///
/// A grant this device turned back on is dropped even when the sync store still has it.
pub fn with_block_releases(
    mut grants: Vec<Grant>,
    files_dir: &str,
    now_unix_ms: i64,
) -> Vec<Grant> {
    if let Ok(revoked) =
        lockin_ffi::block_release::block_release_revoked_ids(files_dir.to_owned(), now_unix_ms)
    {
        grants.retain(|grant| !revoked.iter().any(|id| id == &grant.id));
    }
    let Ok(encoded) =
        lockin_ffi::block_release::block_release_grants(files_dir.to_owned(), now_unix_ms)
    else {
        return grants;
    };
    for bytes in encoded {
        let Ok(grant) = Grant::decode(bytes.as_slice()) else {
            continue;
        };
        if let Some(existing) = grants.iter_mut().find(|existing| existing.id == grant.id) {
            if grant.ends_at_unix_ms > existing.ends_at_unix_ms {
                *existing = grant;
            }
        } else {
            grants.push(grant);
        }
    }
    grants
}

/// Folds local block-release grants into the sync store so the next sync publishes them.
pub fn publish_block_releases(state_dir: &Path, now_unix_ms: i64) {
    let files = state_dir.to_string_lossy().into_owned();
    let store = lockin_sync::store::SyncStore::new(state_dir);
    let mut runtime = store.load_runtime_state();
    let before = runtime.active_grants.len();
    let ends: Vec<i64> = runtime
        .active_grants
        .iter()
        .map(|grant| grant.ends_at_unix_ms)
        .collect();
    let before_revoked = runtime.revoked_grant_ids.clone();
    if let Ok(revoked) =
        lockin_ffi::block_release::block_release_revoked_ids(files.clone(), now_unix_ms)
    {
        for id in revoked {
            if !runtime.revoked_grant_ids.iter().any(|have| have == &id) {
                runtime.revoked_grant_ids.push(id);
            }
        }
    }
    runtime.active_grants = with_block_releases(runtime.active_grants, &files, now_unix_ms);
    let same = runtime.active_grants.len() == before
        && runtime
            .active_grants
            .iter()
            .map(|grant| grant.ends_at_unix_ms)
            .eq(ends)
        && runtime.revoked_grant_ids == before_revoked;
    if !same {
        let _ = store.save_runtime_state(&runtime);
    }
}

pub(crate) fn build_live_eval_context(
    state: &DaemonState,
    bundle: &PolicyBundle,
    now_unix_ms: i64,
) -> EvalContext {
    let sync_store = lockin_sync::store::SyncStore::new(&state.paths.state_dir);
    let runtime = sync_store.load_runtime_state();
    let signals = lockin_sync::state_merge::effective_signals(
        &runtime,
        now_unix_ms,
        DaemonState::local_utc_offset_minutes(),
    );
    let usage = lockin_sync::state_merge::combined_usage_counters(&sync_store.load_day_usage());
    let day_starts_minute = bundle.settings.as_ref().map_or(0, |s| s.day_starts_minute);

    let mut lockouts = runtime.lockouts;
    let mut strikes = runtime.strikes;
    if let Ok(local_bytes) = lockin_ffi::read_runtime(state.files_dir())
        && let Ok(local_rt) = lockin_proto::sync::v1::RuntimeState::decode(local_bytes.as_slice())
    {
        lockouts.extend(local_rt.lockouts);
        strikes.extend(local_rt.strikes);
    }

    EvalContext {
        now_unix_ms,
        trusted_unix_ms: state.trusted_unix_ms(now_unix_ms),
        utc_offset_minutes: DaemonState::local_utc_offset_minutes(),
        day_starts_minute,
        signals,
        usage,
        grants: with_block_releases(runtime.active_grants, &state.files_dir(), now_unix_ms),
        lockouts,
        strikes,
        device_id: state.device_id.clone(),
        platform: i32::from(Platform::Linux),
        ..EvalContext::default()
    }
}

fn observation_summary(observation: &[u8]) -> (String, String, String, String) {
    let Ok(parsed) = FrameObservation::decode(observation) else {
        return (String::new(), String::new(), String::new(), String::new());
    };
    let screen_img = i32::from(DetectionSource::ScreenImage);
    let mut falcons: Option<f32> = None;
    let mut five: Option<f32> = None;
    let mut five_parts = String::new();
    let mut crop = String::new();
    for det in &parsed.detections {
        if det.source != screen_img {
            continue;
        }
        match det.category_id.as_str() {
            "adult" => {
                falcons = Some(falcons.map_or(det.confidence, |cur| cur.max(det.confidence)));
                if det.model_id.contains('x') {
                    crop.clone_from(&det.model_id);
                }
            }
            "five" => {
                five = Some(five.map_or(det.confidence, |cur| cur.max(det.confidence)));
                if det.model_id.starts_with("n=")
                    || det.model_id == "skipped"
                    || det.model_id.starts_with("h=")
                    || det.model_id.starts_with("m=")
                {
                    five_parts.clone_from(&det.model_id);
                }
            }
            _ => {}
        }
    }
    (
        falcons.map_or_else(String::new, |v| format!("{v:.4}")),
        five.map_or_else(String::new, |v| format!("{v:.4}")),
        five_parts,
        crop,
    )
}

/// True only when all active specialists unanimously report near-certain NSFW:
/// - Modern mode (`n=...,l=...,m=...,h=...`): `marqo >= 0.90` AND `freepik.high >= 0.85`.
/// - Legacy mode: `falcons >= 0.90 && five >= 0.90` (and `marqo >= 0.85` when verifier ran).
///
/// Any less certain hit needs a matching confirmation frame before closing the window.
fn is_unanimous_instant_block(observation: &[u8]) -> bool {
    let Ok(parsed) = FrameObservation::decode(observation) else {
        return false;
    };
    let screen_img = i32::from(DetectionSource::ScreenImage);
    let mut primary: Option<f32> = None;
    let mut secondary: Option<f32> = None;
    let mut freepik_high: Option<f32> = None;
    let mut legacy_marqo: Option<f32> = None;
    let mut is_modern = false;
    for det in &parsed.detections {
        if det.source != screen_img {
            continue;
        }
        match det.category_id.as_str() {
            "adult" => {
                primary = Some(primary.map_or(det.confidence, |cur| cur.max(det.confidence)));
            }
            "five" => {
                secondary = Some(secondary.map_or(det.confidence, |cur| cur.max(det.confidence)));
                if det.model_id.starts_with("n=") {
                    is_modern = true;
                    for part in det.model_id.split(',') {
                        if let Some(raw) = part.strip_prefix("h=")
                            && let Ok(val) = raw.parse::<f32>()
                        {
                            freepik_high = Some(val);
                        }
                    }
                } else {
                    for part in det.model_id.split(',') {
                        if let Some(raw) = part.strip_prefix("m=")
                            && let Ok(val) = raw.parse::<f32>()
                        {
                            legacy_marqo = Some(val);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if is_modern {
        return primary.is_some_and(|v| v >= INSTANT_BLOCK_SPECIALIST_FLOOR)
            && freepik_high.is_some_and(|h| h >= INSTANT_BLOCK_VERIFIER_FLOOR);
    }
    primary.is_some_and(|v| v >= INSTANT_BLOCK_SPECIALIST_FLOOR)
        && secondary.is_some_and(|v| v >= INSTANT_BLOCK_SPECIALIST_FLOOR)
        && legacy_marqo.is_none_or(|m| m >= INSTANT_BLOCK_VERIFIER_FLOOR)
}

/// Decodes either binary P6 PPM (from `lockin-grab` / `grim`) or JPEG (from browser
/// `ViewportCaptureRequest`) into tightly packed RGBA8888 pixels.
#[must_use]
pub fn decode_frame_to_rgba(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if bytes.starts_with(b"P6") {
        return parse_ppm_p6(bytes);
    }
    decode_jpeg_to_rgba(bytes)
}

/// Decodes a JPEG byte slice into tightly packed RGBA8888 pixels.
#[must_use]
pub fn decode_jpeg_to_rgba(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    let width = u32::from(info.width);
    let height = u32::from(info.height);
    if width == 0 || height == 0 {
        return None;
    }
    let pixel_count = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?;
    let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
    match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            if pixels.len() < pixel_count.checked_mul(3)? {
                return None;
            }
            for chunk in pixels[..pixel_count * 3].as_chunks::<3>().0 {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
        }
        jpeg_decoder::PixelFormat::L8 => {
            if pixels.len() < pixel_count {
                return None;
            }
            for &y in &pixels[..pixel_count] {
                rgba.extend_from_slice(&[y, y, y, 255]);
            }
        }
        jpeg_decoder::PixelFormat::CMYK32 => {
            if pixels.len() < pixel_count.checked_mul(4)? {
                return None;
            }
            for chunk in pixels[..pixel_count * 4].as_chunks::<4>().0 {
                // Adobe inverted CMYK (0 = full ink, 255 = no ink).
                let k = u16::from(chunk[3]);
                let r = u8::try_from((u16::from(chunk[0]) * k) / 255).unwrap_or(0);
                let g = u8::try_from((u16::from(chunk[1]) * k) / 255).unwrap_or(0);
                let b = u8::try_from((u16::from(chunk[2]) * k) / 255).unwrap_or(0);
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        jpeg_decoder::PixelFormat::L16 => return None,
    }
    Some((rgba, width, height))
}

/// Returns true when the sampled mean luminance of an RGBA8888 frame is below 8.0
/// (Lock-In v1's black/blank-frame false-positive shield).
#[must_use]
pub fn frame_is_black_rgba(rgba: &[u8], width: u32, height: u32) -> bool {
    let Some(pixels) = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
    else {
        return true;
    };
    if pixels == 0 || rgba.len() < pixels.saturating_mul(4) {
        return true;
    }
    let step = (pixels / 4000).max(1);
    let mut sum = 0.0_f64;
    let mut n = 0u64;
    let mut i = 0usize;
    while i < pixels {
        let o = i * 4;
        sum += (f64::from(rgba[o]) + f64::from(rgba[o + 1]) + f64::from(rgba[o + 2])) / 3.0;
        n += 1;
        i += step;
    }
    #[allow(clippy::cast_precision_loss)]
    let mean = if n == 0 { 0.0 } else { sum / (n as f64) };
    mean < 8.0
}

/// Computes an 8x8 luminance average hash matching Lock-In v1's `average_hash` for fast
/// per-window unchanged-frame skipping across multi-window workspaces.
#[must_use]
pub fn average_hash_rgba(rgba: &[u8], width: u32, height: u32) -> u64 {
    if width == 0 || height == 0 {
        return 0;
    }
    let w = usize::try_from(width).unwrap_or(0);
    let h = usize::try_from(height).unwrap_or(0);
    if w == 0 || h == 0 || rgba.len() < w.saturating_mul(h).saturating_mul(4) {
        return 0;
    }
    let mut sample = [0u16; 64];
    let mut total = 0u32;
    for y in 0..8usize {
        let sy = ((y * h) / 8).min(h - 1);
        for x in 0..8usize {
            let sx = ((x * w) / 8).min(w - 1);
            let o = (sy * w + sx) * 4;
            let lum = (u16::from(rgba[o]) + u16::from(rgba[o + 1]) + u16::from(rgba[o + 2])) / 3;
            sample[y * 8 + x] = lum;
            total += u32::from(lum);
        }
    }
    let avg = total / 64;
    let mut bits = 0u64;
    for (i, &lum) in sample.iter().enumerate() {
        if u32::from(lum) >= avg {
            bits |= 1u64 << i;
        }
    }
    bits
}

/// Decodes binary P6 PPM (produced natively by `lockin-grab` and `grim -t ppm -`) into tightly
/// packed RGBA8888.
#[must_use]
pub fn parse_ppm_p6(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut idx = 0usize;
    let magic = next_ppm_token(bytes, &mut idx)?;
    if magic != b"P6" {
        return None;
    }
    let w: u32 = std::str::from_utf8(next_ppm_token(bytes, &mut idx)?)
        .ok()?
        .parse()
        .ok()?;
    let h: u32 = std::str::from_utf8(next_ppm_token(bytes, &mut idx)?)
        .ok()?
        .parse()
        .ok()?;
    let maxval: u32 = std::str::from_utf8(next_ppm_token(bytes, &mut idx)?)
        .ok()?
        .parse()
        .ok()?;
    if maxval != 255 || w == 0 || h == 0 || idx >= bytes.len() {
        return None;
    }
    // Skip single whitespace byte separating header from pixel stream.
    let data = &bytes[idx + 1..];
    let pixel_count = usize::try_from(w)
        .ok()?
        .checked_mul(usize::try_from(h).ok()?)?;
    let rgb_len = pixel_count.checked_mul(3)?;
    if data.len() < rgb_len {
        return None;
    }
    let mut rgba = Vec::with_capacity(pixel_count * 4);
    let (chunks, _) = data[..rgb_len].as_chunks::<3>();
    for chunk in chunks {
        rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
    }
    Some((rgba, w, h))
}

fn next_ppm_token<'a>(bytes: &'a [u8], idx: &mut usize) -> Option<&'a [u8]> {
    while *idx < bytes.len() {
        let b = bytes[*idx];
        if b == b'#' {
            while *idx < bytes.len() && bytes[*idx] != b'\n' {
                *idx += 1;
            }
        } else if b.is_ascii_whitespace() {
            *idx += 1;
        } else {
            break;
        }
    }
    let start = *idx;
    while *idx < bytes.len() && !bytes[*idx].is_ascii_whitespace() {
        *idx += 1;
    }
    (*idx > start).then_some(&bytes[start..*idx])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stable_title_pulls_that_window_forward_without_touching_others() {
        let mut pace = HashMap::new();
        let mut window = PaceState::new(Tier::Fast);
        window.next_due_ms = 50_000;
        window.title = "old".to_owned();
        pace.insert("0xabc".to_owned(), window);
        let mut other = PaceState::new(Tier::Fast);
        other.next_due_ms = 40_000;
        other.title = "quiet".to_owned();
        pace.insert("0xdef".to_owned(), other);

        apply_stable_titles(
            &mut pace,
            &[("ABC".to_owned(), "new title".to_owned())],
            Some("0xabc"),
            1_000,
            700,
        );

        let updated = pace.get("0xabc").expect("updated");
        assert_eq!(updated.title, "new title");
        assert_eq!(updated.next_due_ms, 1_700);
        let untouched = pace.get("0xdef").expect("other");
        assert_eq!(untouched.title, "quiet");
        assert_eq!(untouched.next_due_ms, 40_000);
    }

    #[test]
    fn a_settled_title_does_not_postpone_a_capture_that_is_already_due() {
        let mut pace = HashMap::new();
        let mut window = PaceState::new(Tier::Fast);
        window.next_due_ms = 500;
        window.title = "old".to_owned();
        pace.insert("0xabc".to_owned(), window);

        apply_stable_titles(
            &mut pace,
            &[("abc".to_owned(), "loaded".to_owned())],
            None,
            1_000,
            700,
        );

        let window = pace.get("0xabc").expect("window");
        assert_eq!(window.title, "loaded");
        assert_eq!(window.next_due_ms, 500);
    }

    #[test]
    fn parses_p6_ppm_to_rgba() {
        let mut ppm = b"P6\n2 1\n255\n".to_vec();
        ppm.extend_from_slice(&[10, 20, 30, 40, 50, 60]);
        let (rgba, w, h) = parse_ppm_p6(&ppm).expect("ppm");
        assert_eq!((w, h), (2, 1));
        assert_eq!(rgba, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn decodes_minimal_jpeg_to_rgba() {
        // Minimal valid 1x1 baseline grayscale JPEG.
        const TINY_JPEG: &[u8] = &[
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00,
            0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xDB, 0x00, 0x43, 0x00, 0x08, 0x06, 0x06,
            0x07, 0x06, 0x05, 0x08, 0x07, 0x07, 0x07, 0x09, 0x09, 0x08, 0x0A, 0x0C, 0x14, 0x0D,
            0x0C, 0x0B, 0x0B, 0x0C, 0x19, 0x12, 0x13, 0x0F, 0x14, 0x1D, 0x1A, 0x1F, 0x1E, 0x1D,
            0x1A, 0x1C, 0x1C, 0x20, 0x24, 0x2E, 0x27, 0x20, 0x22, 0x2C, 0x23, 0x1C, 0x1C, 0x28,
            0x37, 0x29, 0x2C, 0x30, 0x31, 0x34, 0x34, 0x34, 0x1F, 0x27, 0x39, 0x3D, 0x38, 0x32,
            0x3C, 0x2E, 0x33, 0x34, 0x32, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x01, 0x00, 0x01,
            0x01, 0x01, 0x11, 0x00, 0xFF, 0xC4, 0x00, 0x1F, 0x00, 0x00, 0x01, 0x05, 0x01, 0x01,
            0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02,
            0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0xFF, 0xC4, 0x00, 0xB5, 0x10,
            0x00, 0x02, 0x01, 0x03, 0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04, 0x00, 0x00,
            0x01, 0x7D, 0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06,
            0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42,
            0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16,
            0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37,
            0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55,
            0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73,
            0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
            0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5,
            0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA,
            0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6,
            0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA,
            0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0xFF, 0xDA, 0x00, 0x08,
            0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, 0xFB, 0xD5, 0xDB, 0x20, 0xA8, 0xF1, 0x7E, 0xFF,
            0xD9,
        ];
        let (rgba, w, h) = decode_frame_to_rgba(TINY_JPEG).expect("jpeg");
        assert_eq!((w, h), (1, 1));
        assert_eq!(rgba.len(), 4);
        assert_eq!(rgba[3], 255);
    }

    #[test]
    fn safe_app_shield_protects_desktop_essentials_and_scans_browsers_and_apps() {
        assert!(is_screen_watch_safe_app("kitty"));
        assert!(is_screen_watch_safe_app("com.mitchellh.ghostty"));
        assert!(is_screen_watch_safe_app("thunar"));
        assert!(is_screen_watch_safe_app("waybar"));
        assert!(is_screen_watch_safe_app("xdg-desktop-portal-hyprland"));
        assert!(is_screen_watch_safe_app("lockin"));
        assert!(!is_screen_watch_safe_app("zen"));
        assert!(!is_screen_watch_safe_app("discord"));
        assert!(!is_screen_watch_safe_app("mpv"));
    }

    #[test]
    fn black_frame_shield_and_average_hash() {
        let black = [0u8, 0, 0, 255].repeat(64);
        assert!(frame_is_black_rgba(&black, 8, 8));

        let bright = [180u8, 180, 180, 255].repeat(64);
        assert!(!frame_is_black_rgba(&bright, 8, 8));

        let mut split = Vec::with_capacity(64 * 4);
        for y in 0..8 {
            for _ in 0..8 {
                let v = if y < 4 { 20 } else { 220 };
                split.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let h1 = average_hash_rgba(&split, 8, 8);
        let h2 = average_hash_rgba(&split, 8, 8);
        assert_eq!(h1, h2);
        assert_ne!(h1, 0);
    }

    #[test]
    fn identical_pixels_are_rescored_when_the_effective_cutoffs_change() {
        let cutoffs = Some((Some(0.5_f32.to_bits()), Some(0.75_f32.to_bits())));
        let prior = FrameBaseline {
            hash: 0b111,
            cutoffs,
        };
        assert!(prior.unchanged_at(0b110, cutoffs, 1));
        assert!(!prior.unchanged_at(0b110, cutoffs, 0));
        assert!(!prior.unchanged_at(
            0b111,
            Some((Some(0.6_f32.to_bits()), Some(0.75_f32.to_bits()))),
            1,
        ));
        assert!(!prior.unchanged_at(0b111, Some((None, None)), 1));
    }

    #[test]
    fn parses_real_models_toml_adult_weights() {
        let toml = include_str!("../../../catalog/models.toml");
        let specs = parse_adult_weight_specs(toml, Some("fp16")).expect("specs");
        assert_eq!(specs.len(), 6);
        assert_eq!(specs[0].id, "marqo");
        assert_eq!(specs[0].relative, "marqo/model.onnx");
        assert!(!specs[0].optional);
        assert_eq!(specs[1].id, "freepik");
        assert_eq!(specs[1].relative, "freepik/model_fp16.onnx");
        assert!(!specs[1].optional);
        assert_eq!(specs[2].id, "figure");
        assert_eq!(specs[2].relative, "figure/person_detect_v1.1_n.onnx");
        assert!(specs[2].optional);
        let clip = clip_variant_for_bytes(mem_total_bytes().unwrap_or(0));
        assert_eq!(specs[3].id, "clip_vision");
        assert!(specs[3].relative.contains(clip));
        assert!(specs[3].optional);
        assert_eq!(specs[4].id, "clip_text");
        assert!(specs[4].relative.contains(clip));
        assert!(specs[4].optional);
        assert_eq!(specs[5].id, "clip_text");
        assert_eq!(specs[5].relative, "clip/tokenizer.json");
        assert!(specs[5].optional);

        assert_eq!(
            parse_adult_weight_specs(toml, Some("int8")),
            Ok(specs.clone())
        );
        let fp32 = parse_adult_weight_specs(toml, Some("fp32")).expect("fp32 specs");
        assert_eq!(fp32[0], specs[0]);
        assert_eq!(fp32[1].relative, "freepik/model.onnx");
        assert_ne!(fp32[1].sha256, specs[1].sha256);
        assert_eq!(fp32[2], specs[2]);
    }

    #[test]
    fn unanimous_instant_block_requires_all_models_sky_high() {
        let img = i32::from(DetectionSource::ScreenImage);
        let obs = |falcons: f32, five: f32, model_id: &str| {
            FrameObservation {
                detections: vec![
                    lockin_proto::detect::v1::Detection {
                        category_id: "adult".to_owned(),
                        confidence: falcons,
                        source: img,
                        ..Default::default()
                    },
                    lockin_proto::detect::v1::Detection {
                        category_id: "five".to_owned(),
                        confidence: five,
                        source: img,
                        model_id: model_id.to_owned(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }
            .encode_to_vec()
        };
        assert!(!is_unanimous_instant_block(&obs(
            0.37,
            0.79,
            "h=0.121,p=0.662,s=0.004"
        )));
        assert!(!is_unanimous_instant_block(&obs(
            0.92,
            0.94,
            "h=0.010,p=0.920,s=0.010,m=0.600"
        )));
        assert!(is_unanimous_instant_block(&obs(
            0.92,
            0.94,
            "h=0.010,p=0.920,s=0.010,m=0.950"
        )));
        // Modern Marqo-384 + Freepik EVA-02 448 format:
        assert!(!is_unanimous_instant_block(&obs(
            0.92,
            0.80,
            "n=0.050,l=0.150,m=0.400,h=0.400"
        )));
        assert!(is_unanimous_instant_block(&obs(
            0.94,
            0.98,
            "n=0.002,l=0.005,m=0.030,h=0.963"
        )));
    }

    #[test]
    #[ignore = "requires installed /usr/lib/lockin/models.toml and /var/lib/lockin/vision/weights"]
    fn live_onnx_fp16_session_opens_and_scores_benign_frame() {
        let catalog = std::env::var_os("LOCKIN_MODELS_CATALOG")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new("/usr/lib/lockin/models.toml").to_path_buf());
        let weights = std::env::var_os("LOCKIN_VISION_WEIGHTS")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new("/var/lib/lockin/vision/weights").to_path_buf());
        assert!(catalog.is_file(), "missing {}", catalog.display());

        let bundle = PolicyBundle {
            revision: 1,
            extensions: vec![lockin_proto::extension::v1::InstalledExtension {
                manifest: Some(lockin_proto::extension::v1::ExtensionManifest {
                    id: ADULT_SCREEN_EXTENSION_ID.to_owned(),
                    ..lockin_proto::extension::v1::ExtensionManifest::default()
                }),
                enabled: true,
                config: AdultScreenInstall {
                    variant: "fp16".to_owned(),
                }
                .encode_to_vec(),
                installed_at_unix_ms: 1,
            }],
            flows: vec![lockin_proto::policy::v1::Flow {
                id: "screen-check-test".to_owned(),
                title: "Screen Check".to_owned(),
                enabled: true,
                screen_watch: true,
                ..lockin_proto::policy::v1::Flow::default()
            }],
            ..PolicyBundle::default()
        };

        let status = open_screen_session(
            &catalog,
            &weights,
            &bundle.encode_to_vec(),
            1_700_000_000_000,
        );
        assert!(
            !status.watch_down,
            "expected watch_down=false, got reason={}",
            status.reason
        );
        assert!(
            status.weight_file.contains("marqo/model.onnx")
                && status.weight_file.contains("freepik/model_fp16.onnx")
        );
        assert!(
            status
                .weight_file
                .contains("figure/person_detect_v1.1_n.onnx")
        );

        // Score a 640x480 benign blue-gray gradient frame through real ONNX Runtime.
        let (w, h) = (640u32, 480u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[
                    u8::try_from((x * 120) / w + 40).unwrap_or(80),
                    u8::try_from((y * 120) / h + 60).unwrap_or(100),
                    190,
                    255,
                ]);
            }
        }
        let ctx = EvalContext {
            now_unix_ms: 1_700_000_001_000,
            platform: i32::from(Platform::Linux),
            ..EvalContext::default()
        };
        lockin_ffi::screen::screen_set_context(ctx.encode_to_vec());
        let res =
            lockin_ffi::screen::screen_observe("zen".to_owned(), rgba, w, h, 1_700_000_001_000);
        assert!(!res.watch_down, "observe reported watch_down");
        assert_eq!(res.decision, "allow", "benign gradient should allow");
        eprintln!(
            "live ONNX fp16 smoke OK: weights={} fate={} decision={} elapsed_ms={}",
            res.weight_file, res.fate, res.decision, res.elapsed_ms
        );
    }
}
