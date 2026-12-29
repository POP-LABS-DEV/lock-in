//! Hyprland IPC backend: `.socket2.sock` event stream, `hyprctl -j` state queries,
//! serialized Lua window close (`hl.dispatch(hl.dsp.window.close(...))`),
//! and display friction (`hyprshade` / `brightnessctl`).

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::{Mutex, mpsc};

use crate::window::session_env::GraphicalSession;
use crate::window::{ActiveWindow, normalize_app_id};

#[derive(Debug, Default, Deserialize)]
struct HyprWorkspaceRef {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct HyprMonitor {
    #[serde(default, rename = "activeWorkspace")]
    active_workspace: HyprWorkspaceRef,
    #[serde(default, rename = "specialWorkspace")]
    special_workspace: HyprWorkspaceRef,
}

#[derive(Debug, Deserialize)]
struct HyprClient {
    #[serde(default)]
    address: String,
    #[serde(default, rename = "initialClass")]
    initial_class: String,
    #[serde(default)]
    class: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    pid: i64,
    #[serde(default)]
    mapped: bool,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    size: [i32; 2],
    #[serde(default)]
    workspace: HyprWorkspaceRef,
    #[serde(default = "default_focus_history", rename = "focusHistoryID")]
    focus_history_id: i64,
}

const fn default_focus_history() -> i64 {
    -1
}

/// A mapped, currently visible Hyprland window (focused or unfocused split/floating/PiP).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleWindow {
    pub address: String,
    pub app_id: String,
    pub raw_class: String,
    pub title: String,
    pub pid: Option<u32>,
    pub focused: bool,
}

/// Streams active-window updates from Hyprland's `.socket2.sock` until disconnected.
///
/// # Errors
/// Returns an IO error if the event socket cannot be opened.
pub async fn watch_hyprland_events(
    session: &GraphicalSession,
    tx: mpsc::Sender<ActiveWindow>,
) -> io::Result<()> {
    let sock_path = session
        .hyprland_event_socket()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "hyprland socket2 not found"))?;
    let stream = UnixStream::connect(&sock_path).await?;
    let mut lines = BufReader::new(stream).lines();

    // hyprctl stays off this task. A blocking query used to stall the socket read,
    // Hyprland closed it, and the enforcement loop attached again about every 20s.
    let (wake_tx, mut wake_rx) = mpsc::channel::<()>(1);
    let session = session.clone();
    let query = tokio::spawn(async move {
        while wake_rx.recv().await.is_some() {
            while wake_rx.try_recv().is_ok() {}
            let session = session.clone();
            let active = tokio::task::spawn_blocking(move || query_active_window(&session))
                .await
                .ok()
                .flatten()
                .unwrap_or_else(cleared_window);
            if matches!(
                tx.try_send(active),
                Err(mpsc::error::TrySendError::Closed(_))
            ) {
                break;
            }
        }
    });
    let _query = AbortJoin(query);
    let _ = wake_tx.try_send(());

    while let Ok(Some(line)) = lines.next_line().await {
        let Some((event, _)) = line.split_once(">>") else {
            continue;
        };
        // `windowtitlev2` is intentionally absent. Terminal spinners and page-load
        // titles rewrite it many times a second, and each one used to spawn
        // `hyprctl -j activewindow`. The enforcement loop re-reads the focused
        // window once a second, which is soon enough for a real title change.
        if event_needs_active_window_query(event) {
            let _ = wake_tx.try_send(());
        }
    }
    Ok(())
}

struct AbortJoin(tokio::task::JoinHandle<()>);

impl Drop for AbortJoin {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn cleared_window() -> ActiveWindow {
    ActiveWindow {
        address: String::new(),
        app_id: String::new(),
        raw_class: String::new(),
        title: String::new(),
        pid: None,
    }
}

/// Why the screen-watch loop woke up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenWake {
    /// Focus, open, close, or workspace changed, so the visible window set may have changed.
    Layout,
    /// One window's title stayed the same long enough to treat it as a real change.
    /// `address` is the socket form, with no `0x` prefix.
    Title { address: String, title: String },
}

/// How long a title must sit still before screen watch treats it as a content change.
/// A spinner rewrites the title faster than this and never wakes capture.
const TITLE_STABLE: Duration = Duration::from_millis(500);

const LAYOUT_EVENTS: &[&str] = &["activewindowv2", "openwindow", "closewindow", "workspace"];

const FOCUS_QUERY_EVENTS: &[&str] = &[
    "activewindowv2",
    "openwindow",
    "closewindow",
    "focusedmon",
    "workspace",
    "workspacev2",
];

fn event_needs_active_window_query(event: &str) -> bool {
    FOCUS_QUERY_EVENTS.contains(&event)
}

/// Splits a `windowtitlev2` payload (`<hex>,<title>`) into the address and title.
/// Titles may contain commas. The address is returned without a `0x` prefix.
pub(crate) fn parse_title_event(payload: &str) -> Option<(String, String)> {
    let (addr, title) = payload.split_once(',')?;
    let addr = addr
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if addr.is_empty() || !addr.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((addr.to_owned(), title.trim().to_owned()))
}

/// Hyprland's event socket omits the `0x` prefix that `hyprctl` includes.
#[must_use]
pub(crate) fn window_addresses_match(stored: &str, event_addr: &str) -> bool {
    fn hex(addr: &str) -> &str {
        addr.trim()
            .trim_start_matches("0x")
            .trim_start_matches("0X")
    }
    let stored = hex(stored);
    let event_addr = hex(event_addr);
    !stored.is_empty() && stored.eq_ignore_ascii_case(event_addr)
}

/// Wakes `tx` when the visible windows change, and when a title has stayed still.
/// A spinner never settles, so it does not wake the capture loop. Reconnects after
/// the socket drops, and stops when `tx` is dropped.
pub async fn watch_screen_events(session: GraphicalSession, tx: mpsc::Sender<ScreenWake>) {
    loop {
        if tx.is_closed() {
            return;
        }
        let Some(path) = session.hyprland_event_socket() else {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        };
        if let Ok(stream) = UnixStream::connect(&path).await
            && !relay_screen_events(stream, &tx).await
        {
            return;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Reads one socket session. Returns false when `tx` is closed.
async fn relay_screen_events(stream: UnixStream, tx: &mpsc::Sender<ScreenWake>) -> bool {
    let mut lines = BufReader::new(stream).lines();
    let mut pending: HashMap<String, (String, tokio::time::Instant)> = HashMap::new();
    loop {
        let next_stable = pending.values().map(|(_, at)| *at + TITLE_STABLE).min();
        tokio::select! {
            line = lines.next_line() => {
                let Ok(Some(line)) = line else {
                    return true;
                };
                let Some((event, payload)) = line.split_once(">>") else {
                    continue;
                };
                if event == "windowtitlev2" {
                    if let Some((address, title)) = parse_title_event(payload) {
                        pending.insert(address, (title, tokio::time::Instant::now()));
                    }
                    continue;
                }
                if LAYOUT_EVENTS.contains(&event) && tx.send(ScreenWake::Layout).await.is_err() {
                    return false;
                }
            }
            () = sleep_until_stable(next_stable) => {
                let now = tokio::time::Instant::now();
                let ready: Vec<(String, String)> = pending
                    .iter()
                    .filter(|(_, (_, at))| *at + TITLE_STABLE <= now)
                    .map(|(addr, (title, _))| (addr.clone(), title.clone()))
                    .collect();
                if ready.is_empty() {
                    continue;
                }
                for (addr, _) in &ready {
                    pending.remove(addr);
                }
                for (address, title) in ready {
                    if tx
                        .send(ScreenWake::Title { address, title })
                        .await
                        .is_err()
                    {
                        return false;
                    }
                }
            }
        }
    }
}

async fn sleep_until_stable(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending::<()>().await,
    }
}

/// Queries `hyprctl -j activewindow` inside the user's Hyprland session.
#[must_use]
pub fn query_active_window(session: &GraphicalSession) -> Option<ActiveWindow> {
    let out = hyprctl_output(session, &["-j", "activewindow"])?;
    let client: HyprClient = serde_json::from_slice(&out).ok()?;
    let raw = if client.initial_class.is_empty() {
        client.class
    } else {
        client.initial_class
    };
    if raw.is_empty() && client.address.is_empty() {
        return None;
    }
    Some(ActiveWindow {
        address: client.address,
        app_id: normalize_app_id(&raw),
        raw_class: raw,
        title: client.title,
        pid: u32::try_from(client.pid).ok().filter(|p| *p > 0),
    })
}

/// Lists all open Hyprland windows.
#[must_use]
pub fn list_clients(session: &GraphicalSession) -> Vec<ActiveWindow> {
    let Some(out) = hyprctl_output(session, &["-j", "clients"]) else {
        return Vec::new();
    };
    let Ok(clients) = serde_json::from_slice::<Vec<HyprClient>>(&out) else {
        return Vec::new();
    };
    clients
        .into_iter()
        .map(|c| {
            let raw = if c.initial_class.is_empty() {
                c.class
            } else {
                c.initial_class
            };
            ActiveWindow {
                address: c.address,
                app_id: normalize_app_id(&raw),
                raw_class: raw,
                title: c.title,
                pid: u32::try_from(c.pid).ok().filter(|p| *p > 0),
            }
        })
        .collect()
}

/// Lists all mapped, currently visible Hyprland windows across every monitor's active workspace,
/// active special workspace, and pinned floating/PiP windows — matching Lock-In v1's
/// `HyprlandOnScreenWindows` strategy. The currently focused window is sorted first.
#[must_use]
pub fn query_visible_windows(session: &GraphicalSession) -> Vec<VisibleWindow> {
    let Some(monitors_json) = hyprctl_output(session, &["-j", "monitors"]) else {
        return Vec::new();
    };
    let Some(clients_json) = hyprctl_output(session, &["-j", "clients"]) else {
        return Vec::new();
    };
    let active_addr = query_active_window(session).map(|w| w.address);
    parse_visible_windows(&monitors_json, &clients_json, active_addr.as_deref())
}

/// Pure parser for `hyprctl -j monitors` + `hyprctl -j clients` selecting visible windows.
#[must_use]
pub fn parse_visible_windows(
    monitors_json: &[u8],
    clients_json: &[u8],
    active_addr: Option<&str>,
) -> Vec<VisibleWindow> {
    let Ok(monitors) = serde_json::from_slice::<Vec<HyprMonitor>>(monitors_json) else {
        return Vec::new();
    };
    let Ok(clients) = serde_json::from_slice::<Vec<HyprClient>>(clients_json) else {
        return Vec::new();
    };

    let mut visible_ws: HashSet<i64> = HashSet::new();
    for mon in &monitors {
        if mon.active_workspace.id != 0 {
            visible_ws.insert(mon.active_workspace.id);
        }
        if mon.special_workspace.id != 0 && !mon.special_workspace.name.is_empty() {
            visible_ws.insert(mon.special_workspace.id);
        }
    }

    let active_norm = active_addr.map(|a| a.trim().to_ascii_lowercase());
    let mut out: Vec<VisibleWindow> = clients
        .into_iter()
        .filter(|c| {
            c.mapped
                && !c.hidden
                && c.size[0] > 0
                && c.size[1] > 0
                && !c.address.is_empty()
                && (c.pinned || visible_ws.contains(&c.workspace.id))
        })
        .map(|c| {
            let raw = if c.initial_class.is_empty() {
                c.class
            } else {
                c.initial_class
            };
            let focused = active_norm.as_deref().map_or_else(
                || c.focus_history_id == 0,
                |act| c.address.trim().eq_ignore_ascii_case(act),
            );
            VisibleWindow {
                address: c.address,
                app_id: normalize_app_id(&raw),
                raw_class: raw,
                title: c.title,
                pid: u32::try_from(c.pid).ok().filter(|p| *p > 0),
                focused,
            }
        })
        .collect();

    // Put the focused window first so active interaction is scanned before split/PiP panes.
    out.sort_by_key(|w| (!w.focused, w.address.clone()));
    out
}

/// Closes a Hyprland window safely, serialized against `capture_guard` so
/// `hyprland-toplevel-export-v1` never holds a dangling handle during close.
pub async fn close_window_safe(
    session: &GraphicalSession,
    address: &str,
    capture_guard: &Arc<Mutex<()>>,
) -> bool {
    let trimmed = address.trim();
    if !is_safe_hex_address(trimmed) {
        return false;
    }
    let _guard = capture_guard.lock().await;
    // Prefer modern Lua dispatch (`hyprctl eval`), falling back to legacy `dispatch closewindow`.
    // In Hyprland 0.57+, `hl.dsp.window.close` requires a table `{ window = 'address:...' }`;
    // passing a bare string pushes `nil` and closes whichever window currently has focus.
    let lua = close_window_lua(trimmed);
    if hyprctl_status(session, &["eval", &lua]) {
        return true;
    }
    hyprctl_status(
        session,
        &["dispatch", "closewindow", &format!("address:{trimmed}")],
    )
}

fn close_window_lua(address: &str) -> String {
    format!(
        "local w = hl.get_window('address:{address}'); \
         if w then hl.dispatch(hl.dsp.window.close({{ window = 'address:{address}' }})) end"
    )
}

/// Applies or clears display friction (grayscale shader via `hyprshade` and/or screen dimming).
pub fn apply_display_friction(
    session: &GraphicalSession,
    grayscale: bool,
    dim_percent: Option<u8>,
) {
    if grayscale {
        let _ = run_as_session(session, "hyprshade", &["on", "grayscale"]);
    } else {
        let _ = run_as_session(session, "hyprshade", &["off"]);
    }
    if let Some(pct) = dim_percent {
        let clamped = pct.clamp(5, 100);
        let arg = format!("{clamped}%");
        let _ = run_as_session(session, "brightnessctl", &["set", &arg]);
    }
}

fn is_safe_hex_address(addr: &str) -> bool {
    let rest = addr.strip_prefix("0x").unwrap_or(addr);
    !rest.is_empty() && rest.len() <= 20 && rest.bytes().all(|b| b.is_ascii_hexdigit())
}

const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);

/// Formats read-only JSON queries for Hyprland's direct `.socket.sock` IPC protocol,
/// avoiding `hyprctl` subprocess forks + helper threads + 20ms sleep polling on every tick.
fn hypr_socket_request(args: &[&str]) -> Option<String> {
    match args {
        ["-j", cmd] if matches!(*cmd, "activewindow" | "monitors" | "clients") => {
            Some(format!("j/{cmd}"))
        }
        _ => None,
    }
}

fn hypr_socket_query(session: &GraphicalSession, request: &str) -> Option<Vec<u8>> {
    let sock_path = session.hyprland_command_socket()?;
    let mut stream = StdUnixStream::connect(sock_path).ok()?;
    let _ = stream.set_read_timeout(Some(COMMAND_TIMEOUT));
    let _ = stream.set_write_timeout(Some(COMMAND_TIMEOUT));
    stream.write_all(request.as_bytes()).ok()?;
    let mut out = Vec::with_capacity(4096);
    stream.read_to_end(&mut out).ok()?;
    (!out.is_empty()).then_some(out)
}

fn hyprctl_output(session: &GraphicalSession, args: &[&str]) -> Option<Vec<u8>> {
    if let Some(req) = hypr_socket_request(args)
        && let Some(out) = hypr_socket_query(session, &req)
    {
        return Some(out);
    }
    let mut child = build_session_cmd(session, "hyprctl", args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    collect_output(&mut child, COMMAND_TIMEOUT)
}

fn hyprctl_status(session: &GraphicalSession, args: &[&str]) -> bool {
    let Some(stdout) = hyprctl_output(session, args) else {
        return false;
    };
    let stdout = String::from_utf8_lossy(&stdout);
    let trimmed = stdout.trim();
    !trimmed.starts_with("error:") && !trimmed.eq_ignore_ascii_case("unknown request")
}

fn run_as_session(session: &GraphicalSession, bin: &str, args: &[&str]) -> bool {
    let Ok(mut child) = build_session_cmd(session, bin, args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    wait_status(&mut child, COMMAND_TIMEOUT).is_some_and(|status| status.success())
}

/// Waits up to `timeout`, then kills and reaps. A hung `hyprctl` used to stay
/// forever and leave the screen-capture helper unreaped behind it.
fn wait_status(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn collect_output(child: &mut Child, timeout: Duration) -> Option<Vec<u8>> {
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let status = wait_status(child, timeout)?;
    let buf = rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    status.success().then_some(buf)
}

/// True when this process is running as root.
#[must_use]
pub fn daemon_is_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("Uid:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u32>().ok())
        })
        == Some(0)
}

/// Constructs a `Command` targeting the user's Hyprland/Wayland session.
#[must_use]
pub fn build_session_cmd(session: &GraphicalSession, bin: &str, args: &[&str]) -> Command {
    let running_as_root = daemon_is_root();

    let mut cmd = Command::new(bin);
    cmd.args(args);
    if running_as_root && session.uid != 0 {
        // Drop supplementary groups, then gid/uid, without spawning `runuser`.
        // `Command::groups` is unstable, so the child does this in `pre_exec`
        // while it is still privileged.
        crate::sys_native::command_drop_session_user(&mut cmd, session.uid, session.gid);
        cmd.env("USER", &session.username);
        cmd.env("HOME", &session.home);
    }
    cmd.env("XDG_RUNTIME_DIR", &session.xdg_runtime_dir);
    if let Some(sig) = &session.hyprland_signature {
        cmd.env("HYPRLAND_INSTANCE_SIGNATURE", sig);
    }
    if let Some(wl) = &session.wayland_display {
        cmd.env("WAYLAND_DISPLAY", wl);
    }
    if let Some(dbus) = &session.dbus_address {
        cmd.env("DBUS_SESSION_BUS_ADDRESS", dbus);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_churn_does_not_query_the_focused_window() {
        assert!(event_needs_active_window_query("activewindowv2"));
        assert!(event_needs_active_window_query("openwindow"));
        assert!(event_needs_active_window_query("closewindow"));
        assert!(event_needs_active_window_query("workspace"));
        assert!(event_needs_active_window_query("workspacev2"));
        assert!(event_needs_active_window_query("focusedmon"));
        assert!(!event_needs_active_window_query("windowtitlev2"));
        assert!(!event_needs_active_window_query("windowtitle"));
    }

    #[test]
    fn parses_windowtitlev2_and_matches_hyprctl_address() {
        let (addr, title) = parse_title_event("564cdb655560,⠙ - grok, still going").expect("title");
        assert_eq!(addr, "564cdb655560");
        assert_eq!(title, "⠙ - grok, still going");
        assert!(window_addresses_match("0x564cdb655560", &addr));
        assert!(window_addresses_match("0X564CDB655560", "564cdb655560"));
        assert!(!window_addresses_match("0x111", "222"));
        assert!(parse_title_event("not hex,title").is_none());
        assert!(parse_title_event("abc").is_none());
    }

    #[test]
    fn a_finished_command_is_collected() {
        let mut child = Command::new("echo")
            .arg("hi")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("echo");
        let out = collect_output(&mut child, Duration::from_secs(2)).expect("output");
        assert_eq!(out, b"hi\n");
    }

    #[test]
    fn a_hung_command_is_killed_and_reaped() {
        let mut child = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("sleep");
        let started = Instant::now();
        assert!(wait_status(&mut child, Duration::from_millis(200)).is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn hex_address_validation_rejects_injection() {
        assert!(is_safe_hex_address("0x55a8f12c3400"));
        assert!(is_safe_hex_address("deadbeef"));
        assert!(!is_safe_hex_address("0x1234'); os.execute('id"));
        assert!(!is_safe_hex_address(""));
    }

    #[test]
    fn close_window_lua_targets_explicit_window_table_and_guards_existence() {
        let lua = close_window_lua("0x5570988c9b70");
        assert!(lua.contains("hl.get_window('address:0x5570988c9b70')"));
        assert!(lua.contains("hl.dsp.window.close({ window = 'address:0x5570988c9b70' })"));
        assert!(
            !lua.contains("hl.dsp.window.close('"),
            "must never pass a bare string to hl.dsp.window.close (closes active window)"
        );
    }

    #[test]
    fn parses_visible_hyprland_windows_including_split_special_and_pinned() {
        let monitors = br#"[
            {
                "activeWorkspace": {"id": 2, "name": "2"},
                "specialWorkspace": {"id": -98, "name": "special:scratch"}
            }
        ]"#;
        let clients = br#"[
            {
                "address": "0x100",
                "initialClass": "zen",
                "title": "Tab A",
                "pid": 1001,
                "mapped": true,
                "hidden": false,
                "pinned": false,
                "size": [960, 1080],
                "workspace": {"id": 2, "name": "2"},
                "focusHistoryID": 1
            },
            {
                "address": "0x200",
                "initialClass": "discord",
                "title": "Chat",
                "pid": 1002,
                "mapped": true,
                "hidden": false,
                "pinned": false,
                "size": [960, 1080],
                "workspace": {"id": 2, "name": "2"},
                "focusHistoryID": 0
            },
            {
                "address": "0x300",
                "initialClass": "mpv",
                "title": "PiP",
                "pid": 1003,
                "mapped": true,
                "hidden": false,
                "pinned": true,
                "size": [480, 270],
                "workspace": {"id": 9, "name": "9"},
                "focusHistoryID": 3
            },
            {
                "address": "0x400",
                "initialClass": "telegram",
                "title": "Scratch",
                "pid": 1004,
                "mapped": true,
                "hidden": false,
                "pinned": false,
                "size": [800, 600],
                "workspace": {"id": -98, "name": "special:scratch"},
                "focusHistoryID": 2
            },
            {
                "address": "0x500",
                "initialClass": "firefox",
                "title": "Offscreen WS",
                "pid": 1005,
                "mapped": true,
                "hidden": false,
                "pinned": false,
                "size": [1920, 1080],
                "workspace": {"id": 5, "name": "5"},
                "focusHistoryID": 4
            },
            {
                "address": "0x600",
                "initialClass": "chrome",
                "title": "Hidden",
                "pid": 1006,
                "mapped": true,
                "hidden": true,
                "pinned": false,
                "size": [1920, 1080],
                "workspace": {"id": 2, "name": "2"},
                "focusHistoryID": 5
            }
        ]"#;

        let visible = parse_visible_windows(monitors, clients, Some("0x200"));
        let addrs: Vec<&str> = visible.iter().map(|w| w.address.as_str()).collect();
        assert_eq!(addrs, vec!["0x200", "0x100", "0x300", "0x400"]);
        assert!(visible[0].focused);
        assert!(!visible[1].focused);
    }
}
