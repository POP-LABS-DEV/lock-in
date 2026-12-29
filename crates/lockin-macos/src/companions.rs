//! Calendar, downloads, and Bluetooth companions using macOS APIs where they exist.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use prost::Message;

use crate::ipc::BtDev;

/// Parse `networksetup -listallhardwareports` for Wi-Fi device names.
#[must_use]
pub fn wifi_devices_from_ports(text: &str) -> Vec<String> {
    let mut devices = Vec::new();
    let mut wifi = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(port) = line.strip_prefix("Hardware Port:") {
            let port = port.trim().to_ascii_lowercase();
            wifi = port.contains("wi-fi") || port.contains("airport");
        } else if wifi && let Some(device) = line.strip_prefix("Device:") {
            let device = device.trim();
            if !device.is_empty() {
                devices.push(device.to_owned());
            }
            wifi = false;
        }
    }
    devices
}

/// Parse `networksetup -getairportnetwork` output.
#[must_use]
pub fn parse_airport_network(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    let lower = line.to_ascii_lowercase();
    if lower.contains("not associated")
        || lower.contains("disabled")
        || lower.contains("error")
        || !lower.contains("current wi-fi network")
    {
        return None;
    }
    let ssid = line.split_once(':')?.1.trim();
    if ssid.is_empty() {
        None
    } else {
        Some(ssid.to_owned())
    }
}

/// Current Wi-Fi SSID from `networksetup`, if a Wi-Fi service is associated.
#[must_use]
pub fn observed_wifi_ssids() -> Vec<String> {
    let ports = Command::new("networksetup")
        .arg("-listallhardwareports")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    let mut devices = wifi_devices_from_ports(&ports);
    if devices.is_empty() {
        devices.push("en0".to_owned());
    }
    let mut ssids = Vec::new();
    for device in devices {
        let text = Command::new("networksetup")
            .args(["-getairportnetwork", &device])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_default();
        if let Some(ssid) = parse_airport_network(&text)
            && !ssids.iter().any(|seen| seen == &ssid)
        {
            ssids.push(ssid);
        }
    }
    ssids
}

/// Download queue that scans `~/Downloads`.
#[derive(Clone)]
pub struct DownloadGuard {
    downloads: PathBuf,
    state: PathBuf,
    items: Arc<Mutex<Vec<DownloadItem>>>,
}

#[derive(Clone, Debug, Default)]
struct DownloadItem {
    id: String,
    name: String,
    quarantined: bool,
}

impl DownloadGuard {
    #[must_use]
    pub fn new(downloads: PathBuf, state: &Path) -> Self {
        let guard = Self {
            downloads,
            state: state.to_path_buf(),
            items: Arc::new(Mutex::new(Vec::new())),
        };
        guard.refresh(None);
        guard
    }

    #[must_use]
    pub fn snapshot_bytes(&self) -> Vec<u8> {
        let items = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out = Vec::new();
        for item in items.iter() {
            out.extend_from_slice(item.id.as_bytes());
            out.push(0);
            out.extend_from_slice(item.name.as_bytes());
            out.push(if item.quarantined { 1 } else { 0 });
        }
        out
    }

    pub fn refresh(&self, _cfg: Option<&lockin_proto::builtin::v1::DownloadProtectionConfig>) {
        let mut items = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.downloads) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                items.push(DownloadItem {
                    id: name.clone(),
                    name,
                    quarantined: false,
                });
            }
        }
        *self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = items;
    }

    pub fn clear_item(&self, id: &str) {
        let Some(path) = confined_regular_file(&self.downloads, id) else {
            return;
        };
        let _ = fs::remove_file(&path);
        self.refresh(None);
    }

    pub fn quarantine_item(&self, id: &str) -> std::io::Result<()> {
        let Some(src) = confined_regular_file(&self.downloads, id) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "download id is not a single-component filename",
            ));
        };
        let dest_dir = self.state.join("quarantine");
        fs::create_dir_all(&dest_dir)?;
        let dest = dest_dir.join(id);
        if dest.exists() {
            let meta = fs::symlink_metadata(&dest)?;
            if meta.file_type().is_symlink() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "quarantine destination is a symlink",
                ));
            }
        }
        fs::rename(src, dest)?;
        self.refresh(None);
        Ok(())
    }
}

/// Single-component filename: no `/`, `\`, `..`, leading `.`, or NUL.
#[must_use]
pub fn is_single_component_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.contains('\0')
}

fn confined_regular_file(root: &Path, name: &str) -> Option<PathBuf> {
    if !is_single_component_filename(name) {
        return None;
    }
    let path = root.join(name);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let canon_root = fs::canonicalize(root).ok()?;
    let canon = fs::canonicalize(&path).ok()?;
    canon.starts_with(&canon_root).then_some(path)
}

/// Local calendar rows persisted beside policy.
#[derive(Clone)]
pub struct LocalCalendarStore {
    path: PathBuf,
}

/// One calendar row.
#[derive(Clone, Debug, Default)]
pub struct LocalCalendarEntry {
    pub event_id: String,
    pub title: String,
    pub note: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub auto_logged: bool,
}

impl LocalCalendarStore {
    #[must_use]
    pub fn open(state: &Path) -> Self {
        Self {
            path: state.join("calendar.json"),
        }
    }

    fn load(&self) -> Vec<LocalCalendarEntry> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        serde_json::from_str::<Vec<serde_json::Value>>(&text)
            .unwrap_or_default()
            .into_iter()
            .map(|v| LocalCalendarEntry {
                event_id: v
                    .get("id")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_owned(),
                title: v
                    .get("title")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_owned(),
                note: v
                    .get("note")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_owned(),
                start_ms: v
                    .get("start")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0),
                end_ms: v
                    .get("end")
                    .and_then(serde_json::Value::as_i64)
                    .unwrap_or(0),
                auto_logged: v
                    .get("auto")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
            })
            .collect()
    }

    fn save(&self, rows: &[LocalCalendarEntry]) -> std::io::Result<()> {
        let vals: Vec<serde_json::Value> = rows
            .iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.event_id,
                    "title": r.title,
                    "note": r.note,
                    "start": r.start_ms,
                    "end": r.end_ms,
                    "auto": r.auto_logged,
                })
            })
            .collect();
        fs::write(&self.path, serde_json::to_vec(&vals).unwrap_or_default())
    }

    #[must_use]
    pub fn entries_for_day(&self, now: i64) -> Vec<LocalCalendarEntry> {
        let day = now.div_euclid(86_400_000);
        self.load()
            .into_iter()
            .filter(|e| e.start_ms.div_euclid(86_400_000) == day)
            .collect()
    }

    /// Unlogged spans from local midnight through `now` on the same day.
    #[must_use]
    pub fn gaps_for_day(&self, now: i64) -> Vec<(i64, i64)> {
        calendar_gaps(&self.entries_for_day(now), now)
    }

    pub fn upsert_entry(
        &self,
        start: i64,
        end: i64,
        title: String,
        note: String,
        id: String,
    ) -> std::io::Result<()> {
        let mut rows = self.load();
        rows.retain(|r| r.event_id != id);
        rows.push(LocalCalendarEntry {
            event_id: if id.is_empty() {
                format!("mac-{start}")
            } else {
                id
            },
            title,
            note,
            start_ms: start,
            end_ms: end,
            auto_logged: false,
        });
        self.save(&rows)
    }
}

/// Unlogged spans covering `[day_start, now)` around the given calendar rows.
#[must_use]
pub fn calendar_gaps(entries: &[LocalCalendarEntry], now: i64) -> Vec<(i64, i64)> {
    let day = now.div_euclid(86_400_000);
    let day_start = day.saturating_mul(86_400_000);
    let until = now.max(day_start);
    let mut rows = entries.to_vec();
    rows.sort_by_key(|entry| entry.start_ms);
    let mut gaps = Vec::new();
    let mut cursor = day_start;
    for entry in rows {
        let start = entry.start_ms.max(day_start);
        let end = entry.end_ms.max(start);
        if start > cursor {
            gaps.push((cursor, start.min(until)));
        }
        cursor = cursor.max(end);
        if cursor >= until {
            break;
        }
    }
    if cursor < until {
        gaps.push((cursor, until));
    }
    gaps.retain(|(start, end)| end > start);
    gaps
}

/// Bonded Bluetooth devices from `system_profiler`.
#[must_use]
pub fn bonded_bluetooth() -> Vec<BtDev> {
    let output = Command::new("system_profiler")
        .args(["SPBluetoothDataType", "-json"])
        .output()
        .ok();
    let Some(output) = output else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    collect_bt(&val, &mut out);
    out
}

fn collect_bt(val: &serde_json::Value, out: &mut Vec<BtDev>) {
    match val {
        serde_json::Value::Object(map) => {
            if let (Some(name), Some(addr)) = (
                map.get("device_name").and_then(|v| v.as_str()),
                map.get("device_address").and_then(|v| v.as_str()),
            ) {
                out.push(BtDev {
                    id: addr.to_owned(),
                    name: name.to_owned(),
                    address: addr.to_owned(),
                });
            }
            for child in map.values() {
                collect_bt(child, out);
            }
        }
        serde_json::Value::Array(items) => {
            for child in items {
                collect_bt(child, out);
            }
        }
        _ => {}
    }
}

fn auth_helper() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("lockin-macos-auth");
        if sibling.exists() {
            return Some(sibling);
        }
        #[cfg(debug_assertions)]
        {
            let native = dir.join("../../macos-native/lockin-macos-auth");
            if native.exists() {
                return Some(native);
            }
        }
    }
    #[cfg(debug_assertions)]
    {
        let fallback = PathBuf::from("target/macos-native/lockin-macos-auth");
        fallback.exists().then_some(fallback)
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

fn run_auth(arg: &str) -> Option<String> {
    let helper = auth_helper()?;
    let output = Command::new(helper).arg(arg).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Camera label: `missing`, `denied`, or `ready`.
#[must_use]
pub fn camera_state() -> String {
    if let Some(label) = run_auth("camera")
        && matches!(label.as_str(), "missing" | "denied" | "ready")
    {
        return label;
    }
    if camera_hardware_present() {
        "denied".to_owned()
    } else {
        "missing".to_owned()
    }
}

/// Ask for camera access once. Returns the same labels as [`camera_state`].
#[must_use]
pub fn request_camera() -> String {
    if let Some(label) = run_auth("request-camera")
        && matches!(label.as_str(), "missing" | "denied" | "ready")
    {
        return label;
    }
    camera_state()
}

fn camera_hardware_present() -> bool {
    Command::new("system_profiler")
        .args(["SPCameraDataType"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|text| {
            let lower = text.to_ascii_lowercase();
            lower.contains("camera") && !lower.contains("no video devices")
        })
}

/// LocalAuthentication prompt. Fails closed when the helper is missing or the user cancels.
#[must_use]
pub fn biometric_auth() -> bool {
    run_auth("biometric").is_some_and(|s| s == "yes")
}

#[allow(dead_code)]
fn _keep_message() {
    let _ = lockin_proto::sync::v1::PolicyBundle::default().encode_to_vec();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wifi_hardware_ports_and_associated_ssid() {
        let ports = "\
Hardware Port: Ethernet\n\
Device: en0\n\
\n\
Hardware Port: Wi-Fi\n\
Device: en1\n";
        assert_eq!(wifi_devices_from_ports(ports), vec!["en1".to_owned()]);
        assert_eq!(
            parse_airport_network("Current Wi-Fi Network: HomeNet\n"),
            Some("HomeNet".to_owned())
        );
        assert_eq!(
            parse_airport_network("You are not associated with an AirPort network.\n"),
            None
        );
        assert_eq!(
            parse_airport_network("All Wi-Fi network services are disabled.\n"),
            None
        );
    }

    #[test]
    fn download_ids_must_be_single_component_filenames() {
        assert!(is_single_component_filename("report.pdf"));
        assert!(!is_single_component_filename("../etc/passwd"));
        assert!(!is_single_component_filename("/tmp/x"));
        assert!(!is_single_component_filename(".hidden"));
        assert!(!is_single_component_filename("a/b"));
        assert!(!is_single_component_filename("a\\b"));
    }
}
