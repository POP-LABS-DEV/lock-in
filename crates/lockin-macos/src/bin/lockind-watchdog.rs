//! `lockind-watchdog-macos` — restart the Mac daemon while protection is active.
//!
//! Only `dev.lockin.lockind` is started. Unrelated launchd jobs are left alone.

use std::process::Command;

use lockin_macos::paths::MacPaths;
use lockin_proto::activity::v1::{TamperKind, TamperRecord};
use prost::Message;

fn main() {
    let paths = if MacPaths::production().protection_active_flag.exists() {
        MacPaths::production()
    } else {
        MacPaths::user()
    };
    if !paths.protection_active_flag.exists() {
        return;
    }
    let domain = launchd_domain(paths.is_production());
    let active = Command::new("launchctl")
        .args(["print", &domain])
        .output()
        .is_ok_and(|o| o.status.success());
    if active {
        return;
    }
    let now = lockin_macos::ipc::DaemonState::now_unix_ms();
    let record = TamperRecord {
        id: format!("watchdog-{now}"),
        at_unix_ms: now,
        kind: i32::from(TamperKind::DaemonStopAttempt),
        detail: "dev.lockin.lockind was inactive while protection-active was set".to_owned(),
        ..TamperRecord::default()
    };
    let _ = lockin_ffi::append_tamper(
        paths.state_dir.to_string_lossy().into_owned(),
        record.encode_to_vec(),
    );
    let _ = Command::new("launchctl")
        .args(["kickstart", "-k", &domain])
        .status();
}

fn launchd_domain(production: bool) -> String {
    if production {
        "system/dev.lockin.lockind".to_owned()
    } else {
        format!("gui/{}/dev.lockin.lockind", console_uid())
    }
}

fn console_uid() -> u32 {
    std::process::Command::new("stat")
        .args(["-f", "%u", "/dev/console"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().parse().ok())
        .or_else(|| {
            std::process::Command::new("id")
                .arg("-u")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| s.trim().parse().ok())
        })
        .unwrap_or(0)
}
