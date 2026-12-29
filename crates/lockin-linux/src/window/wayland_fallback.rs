//! Non-Hyprland Wayland fallback window tracker (`lswt` / `swaymsg` / `niri`).
//!
//! Parses NDJSON toplevel snapshots so Sway, Niri, River, GNOME, and KDE sessions still receive
//! active-window events even when Hyprland is not the active compositor.

use std::io;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::mpsc;

use crate::window::hyprland::build_session_cmd;
use crate::window::session_env::GraphicalSession;
use crate::window::{ActiveWindow, normalize_app_id};

#[derive(Debug, Deserialize)]
struct LswtRow {
    #[serde(default, rename = "app-id")]
    app_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    activated: bool,
    #[serde(default)]
    identifier: String,
}

/// Polls active Wayland toplevels via `lswt -j` or `niri msg -j focused-window` as fallback.
///
/// # Errors
/// Returns an IO error only if channel delivery terminates unexpectedly.
pub async fn watch_wayland_fallback(
    session: &GraphicalSession,
    tx: mpsc::Sender<ActiveWindow>,
) -> io::Result<()> {
    let mut last: Option<ActiveWindow> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(750));
    loop {
        tick.tick().await;
        if let Some(current) = query_fallback_active(session)
            && last.as_ref() != Some(&current)
        {
            last = Some(current.clone());
            if tx.send(current).await.is_err() {
                break;
            }
        }
    }
    Ok(())
}

/// Queries the currently focused toplevel on non-Hyprland Wayland compositors.
#[must_use]
pub fn query_fallback_active(session: &GraphicalSession) -> Option<ActiveWindow> {
    if let Some(win) = query_niri(session) {
        return Some(win);
    }
    query_lswt(session)
}

fn query_niri(session: &GraphicalSession) -> Option<ActiveWindow> {
    let out = build_session_cmd(session, "niri", &["msg", "-j", "focused-window"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let app_id = val.get("app_id")?.as_str()?;
    let title = val
        .get("title")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let id = val
        .get("id")
        .and_then(serde_json::Value::as_u64)
        .map_or_else(String::new, |n| n.to_string());
    let pid = val
        .get("pid")
        .and_then(serde_json::Value::as_u64)
        .and_then(|p| u32::try_from(p).ok());
    Some(ActiveWindow {
        address: id,
        app_id: normalize_app_id(app_id),
        raw_class: app_id.to_owned(),
        title: title.to_owned(),
        pid,
    })
}

fn query_lswt(session: &GraphicalSession) -> Option<ActiveWindow> {
    let out = build_session_cmd(session, "lswt", &["-j"])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let rows = val.get("toplevels")?.as_array()?;
    for item in rows {
        if let Ok(row) = serde_json::from_value::<LswtRow>(item.clone())
            && row.activated
            && !row.app_id.is_empty()
        {
            return Some(ActiveWindow {
                address: row.identifier,
                app_id: normalize_app_id(&row.app_id),
                raw_class: row.app_id,
                title: row.title,
                pid: None,
            });
        }
    }
    None
}
