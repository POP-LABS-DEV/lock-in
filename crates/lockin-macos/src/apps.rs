//! Installed Mac apps from `/Applications`, `/System/Applications`, and `~/Applications`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use lockin_proto::device::v1::{InstalledApp, InstalledApps};

use crate::window::normalize_app_id;

/// Scan application bundles, including nested folders such as Utilities.
#[must_use]
pub fn scan_desktop_apps(home: Option<&Path>) -> InstalledApps {
    let mut apps = Vec::new();
    let mut dirs = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
    ];
    if let Some(h) = home {
        dirs.push(h.join("Applications"));
    }
    for dir in dirs {
        scan_dir(&dir, &mut apps, 0);
    }
    apps.sort_by_key(|a| a.label.to_lowercase());
    InstalledApps { apps }
}

fn scan_dir(dir: &Path, apps: &mut Vec<InstalledApp>, depth: u8) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("app") {
            push_app(&path, apps);
            continue;
        }
        if path.is_dir() {
            scan_dir(&path, apps, depth.saturating_add(1));
        }
    }
}

fn push_app(path: &Path, apps: &mut Vec<InstalledApp>) {
    let label = plist_string(path, "CFBundleDisplayName")
        .or_else(|| plist_string(path, "CFBundleName"))
        .or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| "App".to_owned());
    let bundle = read_bundle_id(path).unwrap_or_else(|| normalize_app_id(&label));
    if apps.iter().any(|a| a.package_name == bundle) {
        return;
    }
    apps.push(InstalledApp {
        package_name: bundle,
        label,
        icon: Vec::new(),
    });
}

fn read_bundle_id(app: &Path) -> Option<String> {
    plist_string(app, "CFBundleIdentifier").map(|id| normalize_app_id(&id))
}

fn plist_string(app: &Path, key: &str) -> Option<String> {
    let plist = app.join("Contents/Info.plist");
    if !plist.exists() {
        return None;
    }
    if let Ok(out) = Command::new("plutil")
        .args(["-extract", key, "raw", "-o", "-", &plist.to_string_lossy()])
        .output()
        && out.status.success()
    {
        let value = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !value.is_empty() {
            return Some(value);
        }
    }
    plist_xml_string(&plist, key)
}

fn plist_xml_string(plist: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(plist).ok()?;
    let marker = format!("<key>{key}</key>");
    let rest = text.split(&marker).nth(1)?;
    let start = rest.find("<string>")? + "<string>".len();
    let end = rest[start..].find("</string>")?;
    let value = rest[start..start + end].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

/// Opens a URL in `app_id`.
pub fn open_link(
    session: Option<&crate::ipc::GraphicalSession>,
    app_id: &str,
    url: &str,
    _private_tab: bool,
) {
    if !allowed_open_url(url) {
        return;
    }
    if !app_id.is_empty() && !crate::window::valid_bundle_id(app_id) {
        return;
    }
    let is_root = Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| s.trim() == "0");
    let mut cmd = if is_root {
        let Some(uid) = session
            .map(|s| s.uid)
            .or_else(|| crate::ipc::GraphicalSession::discover(None).map(|s| s.uid))
        else {
            return;
        };
        let mut c = Command::new("launchctl");
        c.args(["asuser", &uid.to_string(), "open"]);
        c
    } else {
        Command::new("open")
    };
    if !app_id.is_empty() {
        cmd.args(["-b", app_id]);
    }
    let _ = cmd.args(["--", url]).status();
}

fn allowed_open_url(url: &str) -> bool {
    let trimmed = url.trim();
    (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        && !trimmed.contains('\0')
        && !trimmed.contains('\n')
        && !trimmed.contains('\r')
}

/// Bundle ids are already canonical on Mac.
#[must_use]
pub fn resolve_app_aliases(_home: Option<&Path>, ids: &[String]) -> Vec<String> {
    ids.iter().map(|id| normalize_app_id(id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write_app(root: &Path, rel: &str, bundle: &str) {
        let app = root.join(rel);
        fs::create_dir_all(app.join("Contents")).expect("app dir");
        fs::write(
            app.join("Contents/Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{bundle}</string>
</dict></plist>
"#
            ),
        )
        .expect("plist");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn scans_safari_from_system_applications() {
        let apps = scan_desktop_apps(None);
        assert!(
            apps.apps.iter().any(|app| {
                app.package_name == "com.apple.safari" || app.label.eq_ignore_ascii_case("Safari")
            }),
            "Safari must appear in the Mac installed-app scan, got {} apps",
            apps.apps.len()
        );
        assert!(
            apps.apps.len() > 10,
            "Mac scan must see more than a handful of apps, got {}",
            apps.apps.len()
        );
    }

    #[test]
    fn scan_finds_apps_inside_utilities_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_app(dir.path(), "Safari.app", "com.apple.Safari");
        write_app(dir.path(), "Utilities/Terminal.app", "com.apple.Terminal");
        let mut apps = Vec::new();
        scan_dir(dir.path(), &mut apps, 0);
        let ids: Vec<_> = apps.iter().map(|a| a.package_name.as_str()).collect();
        assert!(ids.contains(&"com.apple.safari") || ids.contains(&"com.apple.Safari"));
        assert!(
            ids.iter()
                .any(|id| id.eq_ignore_ascii_case("com.apple.Terminal")),
            "nested Utilities apps must be listed, got {ids:?}"
        );
    }
}
