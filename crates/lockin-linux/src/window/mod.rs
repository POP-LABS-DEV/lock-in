//! Window tracking, desktop application discovery, and cgroupv2 enforcement.

pub mod actuate;
pub mod cgroup;
pub mod desktop_apps;
pub mod desktop_icons;
pub mod hyprland;
pub mod media_usage;
pub mod night;
pub mod respond;
pub mod session_env;
pub mod session_lock;
pub mod usage_log;
pub mod wayland_fallback;

/// Normalized active-window snapshot emitted by Hyprland or Wayland fallback backends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveWindow {
    /// Stable compositor window address/id (e.g. Hyprland hex address).
    pub address: String,
    /// Normalized desktop app id (`initialClass` / `app_id`, lowercased).
    pub app_id: String,
    /// Raw window class/app_id before normalization.
    pub raw_class: String,
    /// Current window title.
    pub title: String,
    /// Owning process PID when reported by the compositor.
    pub pid: Option<u32>,
}

/// Normalizes a Wayland `app_id` or Hyprland `initialClass` for policy matching.
#[must_use]
pub fn normalize_app_id(raw: &str) -> String {
    let trimmed = raw.trim();
    let no_desktop = trimmed.strip_suffix(".desktop").unwrap_or(trimmed);
    no_desktop.to_ascii_lowercase()
}
