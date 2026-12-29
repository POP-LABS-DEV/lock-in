//! Bidirectional `host.sock` to `lockin-macos-host`.
//!
//! The daemon launches the helper, reads activate/frame/location lines, and
//! writes overlay / hide / quit / capture commands.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::Mutex as AsyncMutex;

use crate::overlay::{OverlayCopy, hide_command, show_command};
use crate::paths::MacPaths;

/// Live host connection and child process.
#[derive(Clone, Default)]
pub struct HostLink {
    writer: Arc<AsyncMutex<Option<tokio::net::unix::OwnedWriteHalf>>>,
    pending: Arc<Mutex<Vec<String>>>,
    child: Arc<Mutex<Option<Child>>>,
}

impl HostLink {
    /// Spawn the Swift helper if the binary exists.
    pub fn launch(&self, paths: &MacPaths) {
        let helper = resolve_helper(paths);
        if !helper.exists() {
            tracing::warn!(path = %helper.display(), "lockin-macos-host missing");
            return;
        }
        match Command::new(&helper)
            .arg(&paths.state_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => {
                *self
                    .child
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(child);
                tracing::info!(path = %helper.display(), "launched lockin-macos-host");
            }
            Err(err) => tracing::warn!(%err, "failed to launch lockin-macos-host"),
        }
    }

    /// Remember the accepted host stream writer and flush queued commands.
    pub async fn attach(&self, stream: UnixStream) -> BufReader<tokio::net::unix::OwnedReadHalf> {
        let (read, write) = stream.into_split();
        *self.writer.lock().await = Some(write);
        let queued = {
            let mut pending = self
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *pending)
        };
        for line in queued {
            self.send(&line).await;
        }
        BufReader::new(read)
    }

    /// Send one command line to the host. Queues the line when the host is not attached yet.
    pub async fn send(&self, line: &str) {
        let mut payload = line.to_owned();
        if !payload.ends_with('\n') {
            payload.push('\n');
        }
        let mut guard = self.writer.lock().await;
        if let Some(writer) = guard.as_mut() {
            if writer.write_all(payload.as_bytes()).await.is_err() {
                *guard = None;
                self.queue(payload);
            }
        } else {
            self.queue(payload);
        }
    }

    fn queue(&self, payload: String) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.len() >= 64 {
            pending.remove(0);
        }
        pending.push(payload);
    }

    /// Queued command count. Used by tests.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Show the overlay with verdict copy.
    pub async fn show_overlay(&self, app_id: &str, copy: &OverlayCopy) {
        self.send(&show_command(app_id, copy)).await;
    }

    /// Hide the overlay.
    pub async fn hide_overlay(&self) {
        self.send(&hide_command()).await;
    }

    /// Ask the host to hide `app_id`.
    pub async fn hide_app(&self, app_id: &str) {
        self.send(&format!("hide\t{app_id}")).await;
    }

    /// Ask the host to quit `app_id`.
    pub async fn quit_app(&self, app_id: &str) {
        self.send(&format!("quit\t{app_id}")).await;
    }

    /// Ask ScreenCaptureKit for one JPEG frame.
    pub async fn capture(&self, app_id: &str) {
        self.send(&format!("capture\t{app_id}")).await;
    }
}

fn resolve_helper(paths: &MacPaths) -> PathBuf {
    if paths.host_helper.exists() {
        return paths.host_helper.clone();
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("lockin-macos-host");
        if sibling.exists() {
            return sibling;
        }
        #[cfg(debug_assertions)]
        {
            let native = dir.join("../../macos-native/lockin-macos-host");
            if native.exists() {
                return native;
            }
        }
    }
    #[cfg(debug_assertions)]
    {
        PathBuf::from("target/macos-native/lockin-macos-host")
    }
    #[cfg(not(debug_assertions))]
    {
        paths.host_helper.clone()
    }
}

/// Parse `frame\tapp\tw\th\tbase64`.
#[must_use]
pub fn parse_frame_line(line: &str) -> Option<(String, u32, u32, Vec<u8>)> {
    let mut parts = line.trim().splitn(5, '\t');
    if parts.next()? != "frame" {
        return None;
    }
    let app = parts.next()?.to_owned();
    let width = parts.next()?.parse().ok()?;
    let height = parts.next()?.parse().ok()?;
    let b64 = parts.next()?;
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).ok()?;
    Some((app, width, height, bytes))
}

/// Parse `location\tlat\tlon\tacc`.
#[must_use]
pub fn parse_location_line(line: &str) -> Option<(f64, f64, f64)> {
    let mut parts = line.trim().split('\t');
    if parts.next()? != "location" {
        return None;
    }
    let lat = parts.next()?;
    if lat == "none" {
        return None;
    }
    Some((
        lat.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ))
}

/// Overlay command roundtrip helper used by tests.
#[must_use]
pub fn overlay_roundtrip_line(app_id: &str, copy: &OverlayCopy) -> String {
    show_command(app_id, copy)
}

/// True when `line` is a hide command.
#[must_use]
pub fn is_hide_command(line: &str) -> bool {
    line.trim() == hide_command().trim()
}

/// Default host socket path under `state_dir`.
#[must_use]
pub fn host_sock(state_dir: &Path) -> PathBuf {
    state_dir.join("host.sock")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::OverlayCopy;

    #[test]
    fn overlay_show_and_hide_roundtrip() {
        let copy = OverlayCopy {
            headline: "Chrome is blocked".to_owned(),
            detail: "Evening".to_owned(),
            rule: "evening".to_owned(),
            ends: "until 99".to_owned(),
        };
        let line = overlay_roundtrip_line("com.google.chrome", &copy);
        assert!(line.starts_with("overlay show\tcom.google.chrome\t"));
        assert!(line.contains("Chrome is blocked"));
        assert!(is_hide_command("overlay hide\n"));
        let frame = parse_frame_line("frame\tcom.apple.Safari\t10\t8\t/9j/").unwrap();
        assert_eq!(frame.0, "com.apple.Safari");
        assert_eq!(frame.1, 10);
    }

    #[tokio::test]
    async fn queues_overlay_commands_until_the_host_attaches() {
        let host = HostLink::default();
        host.hide_overlay().await;
        assert_eq!(host.pending_len(), 1);
    }
}
