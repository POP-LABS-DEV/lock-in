//! cgroupv2 freeze/thaw enforcement with mandatory `lockin-native-host` evacuation,
//! safe-app allowlist (never freeze terminals/file-managers/compositor/portals),
//! BitTorrent app killer (`LinuxProtections.block_torrent_apps`), and foreground usage tracker.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Desktop essentials that MUST NEVER be cgroup-frozen.
pub const NEVER_FREEZE_APPS: &[&str] = &[
    "lockin",
    "dev.lockin.lockin",
    "dev.lockin.v2",
    "lockin-overlay",
    "lockin-tray",
    "lockind",
    "lockin-native-host",
    "hyprland",
    "hyprland-dialog",
    "hyprpolkitagent",
    "hyprlock",
    "sway",
    "swaylock",
    "niri",
    "river",
    "foot",
    "kitty",
    "alacritty",
    "wezterm",
    "org.wezfurlong.wezterm",
    "ghostty",
    "com.mitchellh.ghostty",
    "konsole",
    "gnome-terminal",
    "thunar",
    "nautilus",
    "org.gnome.nautilus",
    "dolphin",
    "org.kde.dolphin",
    "nemo",
    "pcmanfm",
    "caja",
    "xdg-desktop-portal",
    "xdg-desktop-portal-hyprland",
    "xdg-desktop-portal-gtk",
    "polkit-gnome-authentication-agent-1",
    "polkit-kde-authentication-agent-1",
];

/// BitTorrent desktop clients blocked when `LinuxProtections.block_torrent_apps` is enabled.
pub const TORRENT_PROCESS_NAMES: &[&str] = &[
    "qbittorrent",
    "qbittorrent-nox",
    "transmission-gtk",
    "transmission-qt",
    "transmission-daemon",
    "deluge",
    "deluge-gtk",
    "deluged",
    "rtorrent",
    "aria2c",
    "ktorrent",
    "fragments",
    "tixati",
    "vuze",
    "tribler",
    "webtorrent",
];

/// Returns true if `app_id` is protected from cgroup freezing.
#[must_use]
pub fn is_never_freeze(app_id: &str) -> bool {
    let norm = app_id.trim().to_ascii_lowercase();
    NEVER_FREEZE_APPS.iter().any(|safe| norm == *safe)
}

/// Reads the cgroupv2 relative path for `pid` from `/proc/<pid>/cgroup`.
#[must_use]
pub fn pid_cgroup_path(pid: u32) -> Option<PathBuf> {
    let text = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    parse_cgroup_v2_path(&text)
}

/// Parses a `/proc/<pid>/cgroup` payload for unified cgroupv2 (`0::/...`).
#[must_use]
pub fn parse_cgroup_v2_path(contents: &str) -> Option<PathBuf> {
    for line in contents.lines() {
        if let Some(rel) = line.strip_prefix("0::") {
            let trimmed = rel.trim().trim_start_matches('/');
            if trimmed.is_empty() {
                return None;
            }
            return Some(PathBuf::from("/sys/fs/cgroup").join(trimmed));
        }
    }
    None
}

/// Evacuates any `lockin-native-host` PIDs inside `target_cgroup` into `daemon_cgroup`
/// BEFORE freezing `target_cgroup`, preventing native-messaging IPC deadlocks.
///
/// # Errors
/// Returns an IO error if reading `cgroup.procs` fails.
pub fn evacuate_native_hosts(target_cgroup: &Path, daemon_cgroup: &Path) -> io::Result<Vec<u32>> {
    let procs_path = target_cgroup.join("cgroup.procs");
    let text = fs::read_to_string(&procs_path)?;
    let mut moved = Vec::new();
    for line in text.lines() {
        let Ok(pid) = line.trim().parse::<u32>() else {
            continue;
        };
        if is_native_host_pid(pid) {
            let dest = daemon_cgroup.join("cgroup.procs");
            if fs::write(&dest, format!("{pid}\n")).is_ok() {
                moved.push(pid);
            }
        }
    }
    Ok(moved)
}

/// Returns true if `pid` is a `lockin-native-host` browser helper.
#[must_use]
pub fn is_native_host_pid(pid: u32) -> bool {
    fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .is_some_and(|name| name == "lockin-native-host")
}

/// Freezes or thaws `target_cgroup` via `cgroup.freeze`, refusing to freeze safe apps
/// and always evacuating `lockin-native-host` first when freezing.
///
/// # Errors
/// Returns an IO error if writing `cgroup.freeze` fails.
pub fn set_cgroup_frozen(
    app_id: &str,
    target_cgroup: &Path,
    daemon_cgroup: Option<&Path>,
    freeze: bool,
) -> io::Result<bool> {
    if freeze && is_never_freeze(app_id) {
        return Ok(false);
    }
    if freeze
        && let Some(daemon) = daemon_cgroup
        && daemon != target_cgroup
    {
        let _ = evacuate_native_hosts(target_cgroup, daemon);
    }
    let freeze_file = target_cgroup.join("cgroup.freeze");
    if !freeze_file.exists() {
        return Ok(false);
    }
    fs::write(&freeze_file, if freeze { "1\n" } else { "0\n" })?;
    Ok(true)
}

/// Scans `/proc` for running BitTorrent clients and sends `SIGTERM` when `block_torrent_apps` is on.
/// Returns the names of killed processes.
pub fn sweep_torrent_apps(production: bool) -> Vec<String> {
    if !production {
        return Vec::new();
    }
    let mut killed = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return killed;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(comm) = fs::read_to_string(entry.path().join("comm")) else {
            continue;
        };
        let name = comm.trim().to_ascii_lowercase();
        if TORRENT_PROCESS_NAMES.contains(&name.as_str()) {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
            killed.push(name);
        }
    }
    killed
}

/// One focused stretch ready to store as a usage sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusSlice {
    pub app_id: String,
    pub start_unix_ms: i64,
    pub foreground_ms: i64,
    pub opens: i32,
}

/// How long a launcher, shell, or empty focus can steal the seat before a return counts as a new open.
const FOCUS_FLICKER_MS: i64 = 5_000;

/// Tracks per-app foreground usage durations and active frozen cgroups.
#[derive(Debug, Default)]
pub struct AppUsageTracker {
    current_app: Option<String>,
    current_since_ms: i64,
    current_opened: bool,
    totals_ms: HashMap<String, i64>,
    frozen_cgroups: HashSet<PathBuf>,
    last_real_app: Option<String>,
    last_real_left_ms: i64,
    last_real_opened: bool,
}

impl AppUsageTracker {
    /// Closes the previous app's stretch and starts `app_id`.
    ///
    /// Focusing the same app again, as a title or tab change does, keeps the
    /// current stretch and does not count another open. A launcher, shell, or
    /// empty focus that returns to that app within 5 seconds does not either.
    pub fn on_focus(&mut self, app_id: &str, now_unix_ms: i64) -> Option<FocusSlice> {
        let trimmed = app_id.trim();
        if self
            .current_app
            .as_deref()
            .is_some_and(|current| same_focus(current, trimmed))
        {
            return None;
        }

        let flicker = self.is_flicker_return(trimmed, now_unix_ms);
        let leaving_real = self
            .current_app
            .as_deref()
            .is_some_and(|current| !is_transient_focus(current));
        let opened_before = self.current_opened;
        let slice = self.take_slice(now_unix_ms);
        if leaving_real && let Some(current) = self.current_app.clone() {
            self.last_real_opened =
                opened_before || slice.as_ref().is_some_and(|item| item.opens > 0);
            self.last_real_app = Some(current);
            self.last_real_left_ms = now_unix_ms;
        }

        if trimmed.is_empty() {
            self.current_app = None;
            self.current_opened = false;
        } else {
            self.current_app = Some(trimmed.to_owned());
            self.current_since_ms = now_unix_ms;
            self.current_opened = flicker && self.last_real_opened;
        }
        slice
    }

    fn is_flicker_return(&self, incoming: &str, now_unix_ms: i64) -> bool {
        if incoming.is_empty() || is_transient_focus(incoming) {
            return false;
        }
        if !self.current_app.as_deref().is_none_or(is_transient_focus) {
            return false;
        }
        let Some(last) = self.last_real_app.as_deref() else {
            return false;
        };
        if !same_focus(last, incoming) {
            return false;
        }
        let away = now_unix_ms.saturating_sub(self.last_real_left_ms);
        (0..=FOCUS_FLICKER_MS).contains(&away)
    }

    /// Closes the stretch so far and keeps the same app focused.
    pub fn flush(&mut self, now_unix_ms: i64) -> Option<FocusSlice> {
        self.take_slice(now_unix_ms)
    }

    fn take_slice(&mut self, now_unix_ms: i64) -> Option<FocusSlice> {
        let app = self.current_app.clone()?;
        let start = self.current_since_ms;
        let delta = (now_unix_ms - start).clamp(0, 600_000);
        self.current_since_ms = now_unix_ms;
        if delta <= 0 {
            return None;
        }
        let opens = if self.current_opened { 0 } else { 1 };
        self.current_opened = true;
        *self.totals_ms.entry(app.clone()).or_insert(0) += delta;
        let recorded_start = if now_unix_ms - start > delta {
            now_unix_ms - delta
        } else {
            start
        };
        Some(FocusSlice {
            app_id: app,
            start_unix_ms: recorded_start,
            foreground_ms: delta,
            opens,
        })
    }

    #[must_use]
    pub fn totals_ms(&self) -> &HashMap<String, i64> {
        &self.totals_ms
    }

    pub fn record_frozen(&mut self, cgroup: PathBuf) {
        self.frozen_cgroups.insert(cgroup);
    }

    /// Thaws every cgroup currently tracked as frozen (used on daemon shutdown or unlock).
    pub fn thaw_all(&mut self) {
        for cg in self.frozen_cgroups.drain() {
            let _ = fs::write(cg.join("cgroup.freeze"), "0\n");
        }
    }
}

/// How to enforce a suspend verdict on a Linux desktop app without freezing live sockets.
///
/// Freezing (`cgroup.freeze` or `SIGSTOP`) leaves GUI processes connected to Hyprland,
/// PipeWire, and D-Bus without calling `recvmsg()`. Unread `SCM_RIGHTS` descriptors then
/// accumulate in the kernel per-UID `unix_inflight` counter until `dbus-broker` and
/// `pipewire` hit `-ETOOMANYREFS` (`RLIMIT_NOFILE` soft limit) and crash the session.
/// Terminating cleanly (`SIGTERM`) closes all session sockets immediately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuspendPlan {
    /// Terminal, compositor, dialog/auth agent, Lock-In, or an empty target.
    Refuse,
    /// Terminate these PIDs cleanly (`SIGTERM`) so all compositor/bus sockets close.
    TerminatePids(Vec<u32>),
}

/// `root` plus every process whose parent chain reaches `root`.
#[must_use]
pub fn process_tree(root: u32, rows: &[(u32, u32)]) -> Vec<u32> {
    if root == 0 {
        return Vec::new();
    }
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(pid, ppid) in rows {
        children.entry(ppid).or_default().push(pid);
    }
    let mut out = vec![root];
    let mut seen = HashSet::from([root]);
    let mut index = 0;
    while index < out.len() {
        let pid = out[index];
        index += 1;
        if let Some(kids) = children.get(&pid) {
            for child in kids {
                if seen.insert(*child) {
                    out.push(*child);
                }
            }
        }
    }
    out
}

fn same_focus(current: &str, incoming: &str) -> bool {
    current.trim().eq_ignore_ascii_case(incoming.trim())
}

fn is_transient_focus(app_id: &str) -> bool {
    super::usage_log::is_usage_shell(app_id)
}

/// Plans clean termination (`SIGTERM`) for a suspended desktop app while refusing
/// protected desktop essentials. Never freezes cgroups or `SIGSTOP`s live GUI processes.
#[must_use]
pub fn plan_suspend(app_id: &str, pid: u32, tree: &[u32]) -> SuspendPlan {
    if pid == 0 || is_never_freeze(app_id) || tree.is_empty() {
        return SuspendPlan::Refuse;
    }
    SuspendPlan::TerminatePids(tree.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zen_opens(slices: impl IntoIterator<Item = Option<FocusSlice>>) -> i32 {
        slices
            .into_iter()
            .flatten()
            .filter(|slice| slice.app_id.eq_ignore_ascii_case("zen"))
            .map(|slice| slice.opens)
            .sum()
    }

    #[test]
    fn repeated_title_changes_count_as_one_open() {
        let mut usage = AppUsageTracker::default();
        let start = 10_000_i64;
        let mut slices = Vec::new();
        for index in 0..100 {
            let app = if index == 40 { "ZEN" } else { "zen" };
            slices.push(usage.on_focus(app, start + index * 500));
        }
        let flushed = usage.flush(start + 100 * 500);
        assert_eq!(
            flushed.as_ref().map(|slice| slice.app_id.as_str()),
            Some("zen")
        );
        assert_eq!(
            flushed.as_ref().map(|slice| slice.foreground_ms),
            Some(50_000)
        );
        slices.push(flushed);
        assert_eq!(zen_opens(slices), 1);
    }

    #[test]
    fn a_brief_launcher_flicker_does_not_open_the_app_again() {
        let mut empty = AppUsageTracker::default();
        let mut slices = vec![
            empty.on_focus("zen", 0),
            empty.on_focus("", 1_000),
            empty.on_focus("zen", 4_000),
            empty.flush(8_000),
        ];
        assert_eq!(zen_opens(slices.drain(..)), 1);

        let mut launcher = AppUsageTracker::default();
        let left = launcher.on_focus("zen", 0);
        let wofi = launcher.on_focus("wofi", 2_000);
        let back = launcher.on_focus("zen", 5_000);
        let again = launcher.flush(9_000);
        assert_eq!(
            wofi.as_ref().map(|slice| slice.app_id.as_str()),
            Some("zen")
        );
        assert_ne!(
            back.as_ref().map(|slice| slice.app_id.as_str()),
            Some("zen")
        );
        assert_eq!(again.as_ref().map(|slice| slice.opens), Some(0));
        assert_eq!(zen_opens([left, wofi, back, again]), 1);

        let mut slow = AppUsageTracker::default();
        let first = slow.on_focus("zen", 0);
        let gap = slow.on_focus("", 1_000);
        let returned = slow.on_focus("zen", 7_000);
        let second = slow.flush(9_000);
        assert!(returned.is_none());
        assert_eq!(second.as_ref().map(|slice| slice.opens), Some(1));
        assert_eq!(zen_opens([first, gap, returned, second]), 2);
    }

    #[test]
    fn a_real_app_switch_counts_each_open() {
        let mut usage = AppUsageTracker::default();
        assert!(usage.on_focus("zen", 0).is_none());
        let left_zen = usage.on_focus("kitty", 1_000).expect("leave zen");
        assert_eq!(left_zen.app_id, "zen");
        assert_eq!(left_zen.opens, 1);
        let left_kitty = usage.on_focus("zen", 2_000).expect("leave kitty");
        assert_eq!(left_kitty.app_id, "kitty");
        assert_eq!(left_kitty.opens, 1);
        let back = usage.flush(4_000).expect("zen again");
        assert_eq!(back.app_id, "zen");
        assert_eq!(back.opens, 1);
    }

    #[test]
    fn a_minute_flush_counts_one_open_and_the_next_stretch_does_not() {
        let mut usage = AppUsageTracker::default();
        assert!(usage.on_focus("zen", 1_000).is_none());
        let first = usage.flush(61_000).expect("minute");
        assert_eq!(first.app_id, "zen");
        assert_eq!(first.foreground_ms, 60_000);
        assert_eq!(first.opens, 1);
        let second = usage.on_focus("waybar", 121_000).expect("switch");
        assert_eq!(second.app_id, "zen");
        assert_eq!(second.foreground_ms, 60_000);
        assert_eq!(second.opens, 0);
    }

    #[test]
    fn never_freeze_protects_terminals_and_compositor() {
        assert!(is_never_freeze("kitty"));
        assert!(is_never_freeze("Foot"));
        assert!(is_never_freeze("hyprland"));
        assert!(is_never_freeze("hyprland-dialog"));
        assert!(is_never_freeze("hyprpolkitagent"));
        assert!(is_never_freeze("hyprlock"));
        assert!(is_never_freeze("swaylock"));
        assert!(is_never_freeze("thunar"));
        assert!(is_never_freeze("lockin"));
        assert!(!is_never_freeze("discord"));
        assert!(!is_never_freeze("steam"));
    }

    #[test]
    fn parses_cgroup_v2_line() {
        let p = parse_cgroup_v2_path("0::/user.slice/user-1000.slice/app-firefox.scope\n")
            .expect("path");
        assert_eq!(
            p,
            PathBuf::from("/sys/fs/cgroup/user.slice/user-1000.slice/app-firefox.scope")
        );
    }

    #[test]
    fn suspend_refuses_desktop_essentials_and_terminates_blocked_apps() {
        let tree = process_tree(40, &[(40, 1), (41, 40)]);
        assert_eq!(tree, vec![40, 41]);
        assert_eq!(plan_suspend("kitty", 40, &tree), SuspendPlan::Refuse);
        assert_eq!(
            plan_suspend("hyprland-dialog", 40, &tree),
            SuspendPlan::Refuse
        );
        assert_eq!(plan_suspend("zen", 0, &tree), SuspendPlan::Refuse);
        assert_eq!(plan_suspend("zen", 40, &[]), SuspendPlan::Refuse);
        assert_eq!(
            plan_suspend("zen", 40, &tree),
            SuspendPlan::TerminatePids(tree)
        );
    }
}
