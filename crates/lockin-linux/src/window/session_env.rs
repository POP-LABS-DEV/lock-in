//! Discovers the active graphical desktop user session (`UID`, `XDG_RUNTIME_DIR`,
//! `WAYLAND_DISPLAY`, `HYPRLAND_INSTANCE_SIGNATURE`, `DBUS_SESSION_BUS_ADDRESS`, `HOME`)
//! when `lockind` runs as root.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::hardening::root_sweep::resolve_locked_username;

#[derive(Debug, Clone, Default)]
pub struct GraphicalSession {
    pub username: String,
    pub uid: u32,
    pub gid: u32,
    pub home: PathBuf,
    pub xdg_runtime_dir: PathBuf,
    pub wayland_display: Option<String>,
    pub hyprland_signature: Option<String>,
    pub dbus_address: Option<String>,
}

impl GraphicalSession {
    /// Detects the active graphical desktop session from environment variables (dev mode)
    /// or `/run/user/<uid>` & `/proc/<pid>/environ` (root daemon mode).
    #[must_use]
    pub fn discover(explicit_user: Option<&str>) -> Option<Self> {
        let username = resolve_locked_username(explicit_user)?;
        let (uid, gid, home) = lookup_passwd(&username)?;
        let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
            .ok()
            .filter(|v| !v.is_empty())
            .map_or_else(|| PathBuf::from(format!("/run/user/{uid}")), PathBuf::from);

        let mut session = Self {
            username,
            uid,
            gid,
            home,
            xdg_runtime_dir: runtime_dir.clone(),
            wayland_display: std::env::var("WAYLAND_DISPLAY")
                .ok()
                .filter(|s| !s.is_empty()),
            hyprland_signature: std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
                .ok()
                .filter(|s| !s.is_empty()),
            dbus_address: std::env::var("DBUS_SESSION_BUS_ADDRESS")
                .ok()
                .filter(|s| !s.is_empty()),
        };

        if session.hyprland_signature.is_none() {
            session.hyprland_signature = find_hyprland_signature(&runtime_dir, uid);
        }
        if session.wayland_display.is_none() {
            session.wayland_display = find_wayland_socket(&runtime_dir);
        }
        if session.dbus_address.is_none() {
            let bus = runtime_dir.join("bus");
            if bus.exists() {
                session.dbus_address = Some(format!("unix:path={}", bus.display()));
            }
        }
        Some(session)
    }

    /// True when this session can open a window on the current desktop.
    #[must_use]
    pub fn can_open_window(&self) -> bool {
        self.wayland_display.is_some() || self.hyprland_event_socket().is_some()
    }

    /// Path to Hyprland's event socket (`.socket2.sock`) if Hyprland is active.
    #[must_use]
    pub fn hyprland_event_socket(&self) -> Option<PathBuf> {
        let sig = self.hyprland_signature.as_deref()?;
        let runtime_sock = self
            .xdg_runtime_dir
            .join("hypr")
            .join(sig)
            .join(".socket2.sock");
        if runtime_sock.exists() {
            return Some(runtime_sock);
        }
        let legacy = PathBuf::from("/tmp/hypr").join(sig).join(".socket2.sock");
        legacy.exists().then_some(legacy)
    }

    /// Path to Hyprland's IPC request socket (`.socket.sock`) if Hyprland is active.
    #[must_use]
    pub fn hyprland_command_socket(&self) -> Option<PathBuf> {
        let sig = self.hyprland_signature.as_deref()?;
        let runtime_sock = self
            .xdg_runtime_dir
            .join("hypr")
            .join(sig)
            .join(".socket.sock");
        if runtime_sock.exists() {
            return Some(runtime_sock);
        }
        let legacy = PathBuf::from("/tmp/hypr").join(sig).join(".socket.sock");
        legacy.exists().then_some(legacy)
    }
}

/// Picks the session used to confirm device lock.
///
/// `lockind` starts at boot, so the session stored then often has no Wayland
/// display. A later discover that can open a window wins. A cached session that
/// can open a window is kept when the new discover cannot.
#[must_use]
pub fn session_for_confirm(
    live: Option<GraphicalSession>,
    cached: Option<GraphicalSession>,
) -> Option<GraphicalSession> {
    if live.as_ref().is_some_and(GraphicalSession::can_open_window) {
        return live;
    }
    if cached
        .as_ref()
        .is_some_and(GraphicalSession::can_open_window)
    {
        return cached;
    }
    live.or(cached)
}

fn lookup_passwd(username: &str) -> Option<(u32, u32, PathBuf)> {
    let text = fs::read_to_string("/etc/passwd").ok()?;
    for line in text.lines() {
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() >= 6 && cols[0] == username {
            let uid = cols[2].parse::<u32>().ok()?;
            let gid = cols[3].parse::<u32>().ok()?;
            return Some((uid, gid, PathBuf::from(cols[5])));
        }
    }
    None
}

fn owned_by_session(path: &Path, uid: u32) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.uid() == uid)
}

fn find_hyprland_signature(runtime_dir: &Path, uid: u32) -> Option<String> {
    let mut live: Vec<(std::time::SystemTime, String)> = Vec::new();
    for base in [runtime_dir.join("hypr"), PathBuf::from("/tmp/hypr")] {
        let Ok(entries) = fs::read_dir(&base) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !owned_by_session(&p, uid) {
                continue;
            }
            let sock2 = p.join(".socket2.sock");
            let sock = p.join(".socket.sock");
            if sock.exists() && !owned_by_session(&sock, uid) {
                continue;
            }
            if sock2.exists() && !owned_by_session(&sock2, uid) {
                continue;
            }
            let live_sock = if sock2.exists() { sock2 } else { sock };
            if !live_sock.exists() {
                continue;
            }
            // Probe connectability so stale dead Hyprland instance dirs are ignored.
            if std::os::unix::net::UnixStream::connect(&live_sock).is_err() {
                continue;
            }
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                let mtime = fs::symlink_metadata(&live_sock)
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                live.push((mtime, name.to_owned()));
            }
        }
    }
    live.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    live.into_iter().next().map(|(_, name)| name)
}

fn is_wayland_display_socket_name(name: &str) -> bool {
    name.strip_prefix("wayland-")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

fn find_wayland_socket(runtime_dir: &std::path::Path) -> Option<String> {
    let Ok(entries) = fs::read_dir(runtime_dir) else {
        return None;
    };
    let mut live: Vec<(std::time::SystemTime, String)> = Vec::new();
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !is_wayland_display_socket_name(&name) {
            continue;
        }
        let path = entry.path();
        if std::os::unix::net::UnixStream::connect(&path).is_err() {
            continue;
        }
        let mtime = fs::metadata(&path)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        live.push((mtime, name));
    }
    live.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    live.into_iter().next().map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_socket_filter_rejects_locks_and_sidecar_daemons() {
        assert!(is_wayland_display_socket_name("wayland-0"));
        assert!(is_wayland_display_socket_name("wayland-1"));
        assert!(is_wayland_display_socket_name("wayland-12"));
        assert!(!is_wayland_display_socket_name("wayland-1.lock"));
        assert!(!is_wayland_display_socket_name(
            "wayland-1-awww-daemon.sock"
        ));
        assert!(!is_wayland_display_socket_name("wayland-"));
        assert!(!is_wayland_display_socket_name("bus"));
    }

    fn session_with_display(name: Option<&str>) -> GraphicalSession {
        GraphicalSession {
            username: "chris".to_owned(),
            uid: 1000,
            wayland_display: name.map(str::to_owned),
            ..GraphicalSession::default()
        }
    }

    #[test]
    fn confirm_prefers_a_live_display_over_the_boot_session() {
        let cached = session_with_display(None);
        let live = session_with_display(Some("wayland-1"));
        let picked = session_for_confirm(Some(live.clone()), Some(cached)).expect("session");
        assert_eq!(picked.wayland_display.as_deref(), Some("wayland-1"));
    }

    #[test]
    fn confirm_keeps_a_cached_display_when_rediscovery_has_none() {
        let cached = session_with_display(Some("wayland-1"));
        let live = session_with_display(None);
        let picked = session_for_confirm(Some(live), Some(cached)).expect("session");
        assert_eq!(picked.wayland_display.as_deref(), Some("wayland-1"));
    }
}
