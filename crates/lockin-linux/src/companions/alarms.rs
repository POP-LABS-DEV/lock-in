//! Linux desktop alarm audio preview & ringing (`paplay` / `pw-play` + `notify-send`).

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::window::hyprland::build_session_cmd;
use crate::window::session_env::GraphicalSession;

#[derive(Clone, Default)]
pub struct AlarmAudioPlayer {
    child: Arc<Mutex<Option<Child>>>,
}

impl AlarmAudioPlayer {
    /// Plays a stored alarm sound file (or system bell fallback) via `paplay`/`pw-play`.
    pub fn play(
        &self,
        state_dir: &Path,
        session: Option<&GraphicalSession>,
        sound_id: &str,
        _volume_percent: i32,
    ) {
        self.stop();
        let file = resolve_sound_file(state_dir, sound_id);
        let Some(path) = file else {
            return;
        };
        let path_str = path.to_string_lossy().into_owned();
        let spawned = if let Some(s) = session {
            build_session_cmd(s, "paplay", &[&path_str])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        } else if crate::window::hyprland::daemon_is_root() {
            None
        } else {
            Command::new("paplay")
                .arg(&path_str)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        };
        if let Some(child) = spawned {
            let mut slot = self
                .child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *slot = Some(child);
        }
    }

    pub fn stop(&self) {
        let mut slot = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn notify_ring(session: Option<&GraphicalSession>, title: &str, detail: &str) {
        if let Some(s) = session {
            let _ = build_session_cmd(s, "notify-send", &["-u", "critical", title, detail]).spawn();
        } else if !crate::window::hyprland::daemon_is_root() {
            let _ = Command::new("notify-send")
                .args(["-u", "critical", title, detail])
                .spawn();
        }
    }
}

fn resolve_sound_file(state_dir: &Path, sound_id: &str) -> Option<std::path::PathBuf> {
    if !sound_id.is_empty() {
        let sounds_dir = state_dir.join("alarm-sounds");
        if let Ok(entries) = std::fs::read_dir(&sounds_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|stem| stem == sound_id)
                {
                    return Some(p);
                }
            }
        }
    }
    for fallback in [
        "/usr/share/sounds/freedesktop/stereo/alarm-clock-elapsed.oga",
        "/usr/share/sounds/freedesktop/stereo/bell.oga",
    ] {
        let p = std::path::PathBuf::from(fallback);
        if p.exists() {
            return Some(p);
        }
    }
    None
}
