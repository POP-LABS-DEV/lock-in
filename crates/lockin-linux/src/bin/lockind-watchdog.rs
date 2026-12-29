//! `lockind-watchdog` — verifies `lockind.service` health while protection is active.
//!
//! Triggered periodically by `lockind-watchdog.timer` (systemd) and `/etc/cron.d/lockin-watchdog`.
//! If `protection-active` is set and `lockind.service` is inactive, restarts `lockind.service`
//! and appends a `TAMPER_KIND_WATCHDOG_RESTART` record.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use lockin_linux::paths::LinuxPaths;
use lockin_proto::activity::v1::{TamperKind, TamperRecord};
use prost::Message;

fn main() {
    let paths = LinuxPaths::production();
    if !paths.protection_active_flag.exists() {
        return;
    }
    let active = Command::new("systemctl")
        .args(["is-active", "--quiet", "lockind.service"])
        .status()
        .is_ok_and(|s| s.success());
    if active {
        return;
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    let record = TamperRecord {
        id: format!("watchdog-{now}"),
        at_unix_ms: now,
        kind: i32::from(TamperKind::DaemonStopAttempt),
        detail: "lockind.service was inactive while protection-active flag was set".to_owned(),
        ..TamperRecord::default()
    };
    let _ = lockin_ffi::append_tamper(
        paths.state_dir.to_string_lossy().into_owned(),
        record.encode_to_vec(),
    );
    let _ = Command::new("systemctl")
        .args(["start", "lockind.service"])
        .status();
}
