//! Frontmost app via NSWorkspace notifications. Not a polling loop.
//!
//! The Swift host (`lockin-macos-host`) owns the AppKit run loop and pushes
//! `NSWorkspace.didActivateApplicationNotification` lines to the daemon.
//! This module parses those events. Accessibility supplies the window title
//! when that permission is granted.

use super::{ActiveWindow, normalize_app_id};

/// One NSWorkspace activation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceEvent {
    pub bundle_id: String,
    pub pid: u32,
    pub title: String,
}

/// Parses a host line: `activate\t<pid>\t<bundle>\t<title>`.
#[must_use]
pub fn parse_host_line(line: &str) -> Option<WorkspaceEvent> {
    let mut parts = line.trim().splitn(4, '\t');
    let kind = parts.next()?;
    if kind != "activate" {
        return None;
    }
    let pid = parts.next()?.parse().ok()?;
    let bundle_id = parts.next()?.to_owned();
    let title = parts.next().unwrap_or("").to_owned();
    Some(WorkspaceEvent {
        bundle_id,
        pid,
        title,
    })
}

/// Builds an [`ActiveWindow`] from a workspace event.
#[must_use]
pub fn window_from_event(event: &WorkspaceEvent) -> ActiveWindow {
    ActiveWindow {
        address: format!("{}:{}", event.pid, event.bundle_id),
        app_id: normalize_app_id(&event.bundle_id),
        raw_class: event.bundle_id.clone(),
        title: event.title.clone(),
        pid: Some(event.pid),
    }
}

/// Fallback snapshot using `osascript` when the Swift host is not connected.
/// This is a one-shot read, not a timer.
#[must_use]
pub fn query_frontmost_once() -> Option<ActiveWindow> {
    let output = std::process::Command::new("osascript")
        .args([
            "-e",
            "tell application \"System Events\" to get {bundle identifier, unix id, name} of first process whose frontmost is true",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let parts: Vec<&str> = text.trim().split(", ").collect();
    if parts.len() < 2 {
        return None;
    }
    let bundle = parts[0].trim().to_owned();
    let pid = parts[1].trim().parse().ok();
    Some(ActiveWindow {
        address: format!("{}:{bundle}", pid.unwrap_or(0)),
        app_id: normalize_app_id(&bundle),
        raw_class: bundle,
        title: parts.get(2).unwrap_or(&"").trim().to_owned(),
        pid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nsworkspace_host_line() {
        let event = parse_host_line("activate\t4242\tcom.google.Chrome\tInbox").unwrap();
        let win = window_from_event(&event);
        assert_eq!(win.app_id, "com.google.chrome");
        assert_eq!(win.pid, Some(4242));
        assert_eq!(win.title, "Inbox");
        assert!(parse_host_line("tick\t1\tx\ty").is_none());
    }
}
