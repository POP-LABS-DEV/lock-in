//! Power snapshot from `pmset -g batt`.

use std::path::Path;
use std::process::Command;

use lockin_proto::activity::v1::{PowerOverall, PowerSnapshot, PowerWindow};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;

/// Snapshot bytes for DeviceApi.
#[must_use]
pub fn read_power_snapshot(
    _state_dir: &Path,
    _bundle: &PolicyBundle,
    window_hours: i32,
    now: i64,
) -> Vec<u8> {
    let text = Command::new("pmset")
        .args(["-g", "batt"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    let percent = parse_percent(&text).unwrap_or(0);
    let charging = {
        let lower = text.to_ascii_lowercase();
        lower.contains("charging") || lower.contains("ac power")
    };
    PowerSnapshot {
        window: i32::from(if window_hours <= 1 {
            PowerWindow::Hour1
        } else if window_hours >= 168 {
            PowerWindow::Days7
        } else {
            PowerWindow::Hours24
        }),
        captured_at_unix_ms: now,
        overall: Some(PowerOverall {
            device_battery_pct: percent,
            charging,
            ..PowerOverall::default()
        }),
        ..PowerSnapshot::default()
    }
    .encode_to_vec()
}

fn parse_percent(text: &str) -> Option<i32> {
    for part in text.split_whitespace() {
        if let Some(num) = part.strip_suffix("%;")
            && let Ok(v) = num.parse()
        {
            return Some(v);
        }
        if let Some(num) = part.strip_suffix('%')
            && let Ok(v) = num.parse()
        {
            return Some(v);
        }
    }
    None
}

/// Persist prefs and return a live snapshot.
///
/// # Errors
/// IO error writing prefs.
pub fn apply_local_power_prefs(
    state_dir: &Path,
    bundle: &PolicyBundle,
    prefs: &[u8],
    now: i64,
) -> Result<Vec<u8>, String> {
    std::fs::create_dir_all(state_dir).map_err(|e| e.to_string())?;
    std::fs::write(state_dir.join("power-prefs.pb"), prefs).map_err(|e| e.to_string())?;
    Ok(read_power_snapshot(state_dir, bundle, 24, now))
}

/// Clears the ledger.
pub fn reset_power_ledger(state_dir: &Path) {
    let _ = std::fs::remove_file(state_dir.join("power-ledger.pb"));
}
