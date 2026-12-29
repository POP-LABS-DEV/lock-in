//! Persistent `lockin-grab` capture.
//!
//! Spawning the helper per frame paid for a fresh Wayland connection every time. One process
//! stays connected and serves frames over stdin/stdout. It exits when the compositor does, and
//! the next capture starts it again.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};

use crate::window::hyprland::build_session_cmd;
use crate::window::session_env::GraphicalSession;

/// Longest edge asked of the compositor. The model never uses more.
pub const CAPTURE_MAX_EDGE: u32 = 640;

const MAX_PAYLOAD: u32 = 64 * 1024 * 1024;

enum GrabRead {
    Frame(Vec<u8>, u32, u32),
    NoFrame,
    Broken,
}

pub struct GrabSession {
    helper: Option<PathBuf>,
    child: Option<Child>,
    wayland: Option<String>,
    signature: Option<String>,
}

impl GrabSession {
    #[must_use]
    pub fn new(helper: Option<PathBuf>) -> Self {
        Self {
            helper,
            child: None,
            wayland: None,
            signature: None,
        }
    }

    /// One RGBA frame for a window, or `None` when the window is black, gone, or the capture
    /// could not run. A dead helper is restarted on the next call.
    pub fn capture(
        &mut self,
        session: &GraphicalSession,
        address: &str,
        max_edge: u32,
    ) -> Option<(Vec<u8>, u32, u32)> {
        if self.wayland != session.wayland_display || self.signature != session.hyprland_signature {
            self.shutdown();
            self.wayland.clone_from(&session.wayland_display);
            self.signature.clone_from(&session.hyprland_signature);
        }
        // A helper that exited on its own stays a zombie until something waits.
        // The screen loop can sit in hyprctl for a long time and never get here
        // otherwise, so reap before the next frame and start a new helper.
        reap_if_exited(&mut self.child);
        if self.child.is_none() && !self.spawn(session) {
            return None;
        }
        match self.exchange(address, max_edge) {
            GrabRead::Frame(rgba, width, height) => Some((rgba, width, height)),
            GrabRead::NoFrame => None,
            GrabRead::Broken => {
                self.shutdown();
                None
            }
        }
    }

    fn spawn(&mut self, session: &GraphicalSession) -> bool {
        let Some(helper) = self.helper.clone() else {
            return false;
        };
        if !helper.is_file() {
            return false;
        }
        let bin = helper.to_string_lossy().into_owned();
        self.child = build_session_cmd(session, &bin, &["--daemon"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        self.child.is_some()
    }

    fn exchange(&mut self, address: &str, max_edge: u32) -> GrabRead {
        let Some(child) = self.child.as_mut() else {
            return GrabRead::Broken;
        };
        let line = format!("{address} {max_edge}\n");
        let Some(stdin) = child.stdin.as_mut() else {
            return GrabRead::Broken;
        };
        if stdin.write_all(line.as_bytes()).is_err() {
            return GrabRead::Broken;
        }
        let Some(stdout) = child.stdout.as_mut() else {
            return GrabRead::Broken;
        };
        let Some(payload) = read_payload(stdout) else {
            return GrabRead::Broken;
        };
        decode_payload(&payload)
    }

    fn shutdown(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for GrabSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn reap_if_exited(child: &mut Option<Child>) {
    let exited = match child.as_mut() {
        Some(live) => !matches!(live.try_wait(), Ok(None)),
        None => false,
    };
    if exited {
        child.take();
    }
}

fn read_payload(reader: &mut impl Read) -> Option<Vec<u8>> {
    let mut header = [0_u8; 4];
    reader.read_exact(&mut header).ok()?;
    let len = u32::from_le_bytes(header);
    if !(12..=MAX_PAYLOAD).contains(&len) {
        return None;
    }
    let mut payload = vec![0_u8; usize::try_from(len).ok()?];
    reader.read_exact(&mut payload).ok()?;
    Some(payload)
}

fn decode_payload(payload: &[u8]) -> GrabRead {
    if payload.len() < 12 {
        return GrabRead::Broken;
    }
    if le_u32(&payload[..4]) != 0 {
        return GrabRead::NoFrame;
    }
    let width = le_u32(&payload[4..8]);
    let height = le_u32(&payload[8..12]);
    let pixels = usize::try_from(width)
        .ok()
        .zip(usize::try_from(height).ok())
        .and_then(|(w, h)| w.checked_mul(h))
        .and_then(|px| px.checked_mul(3));
    let Some(rgb_len) = pixels else {
        return GrabRead::Broken;
    };
    if width == 0 || height == 0 || payload.len() < 12 + rgb_len {
        return GrabRead::Broken;
    }
    let rgb = &payload[12..12 + rgb_len];
    let mut rgba = Vec::with_capacity(rgb_len / 3 * 4);
    let (triples, _) = rgb.as_chunks::<3>();
    for pixel in triples {
        rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
    }
    GrabRead::Frame(rgba, width, height)
}

fn le_u32(bytes: &[u8]) -> u32 {
    let mut buf = [0_u8; 4];
    buf.copy_from_slice(&bytes[..4]);
    u32::from_le_bytes(buf)
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::Duration;

    use super::{GrabRead, decode_payload, reap_if_exited};

    fn record(status: u32, width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
        let mut payload = Vec::new();
        for value in [status, width, height] {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        payload.extend_from_slice(rgb);
        payload
    }

    #[test]
    fn a_frame_record_expands_to_opaque_rgba() {
        let GrabRead::Frame(rgba, width, height) =
            decode_payload(&record(0, 2, 1, &[1, 2, 3, 4, 5, 6]))
        else {
            panic!("expected a frame");
        };
        assert_eq!((width, height), (2, 1));
        assert_eq!(rgba, vec![1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn a_black_frame_and_a_failed_capture_carry_no_pixels() {
        assert!(matches!(
            decode_payload(&record(2, 0, 0, &[])),
            GrabRead::NoFrame
        ));
        assert!(matches!(
            decode_payload(&record(5, 0, 0, &[])),
            GrabRead::NoFrame
        ));
    }

    #[test]
    fn an_exited_helper_is_reaped() {
        let mut child = Some(
            Command::new("true")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("true"),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while child.is_some() && std::time::Instant::now() < deadline {
            reap_if_exited(&mut child);
            if child.is_some() {
                thread::sleep(Duration::from_millis(10));
            }
        }
        assert!(child.is_none());
    }

    #[test]
    fn a_running_helper_is_left_in_place() {
        let mut owned = Some(
            Command::new("sleep")
                .arg("30")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("sleep"),
        );
        reap_if_exited(&mut owned);
        let mut child = owned.expect("still running");
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn a_truncated_record_is_unusable() {
        assert!(matches!(
            decode_payload(&record(0, 2, 1, &[1, 2, 3])),
            GrabRead::Broken
        ));
        assert!(matches!(decode_payload(&[0, 1]), GrabRead::Broken));
    }
}
