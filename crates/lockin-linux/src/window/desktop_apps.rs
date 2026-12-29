//! XDG `.desktop` application scanner + URL / private-tab launcher for Linux.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use lockin_proto::device::v1::{InstalledApp, InstalledApps};

use crate::window::desktop_icons::IconIndex;
use crate::window::hyprland::build_session_cmd;
use crate::window::session_env::GraphicalSession;

/// Scans standard XDG `.desktop` directories (user overrides first, Flatpak, Snap, system)
/// and returns deduplicated `InstalledApps` with merged icons.
#[must_use]
pub fn scan_desktop_apps(home: Option<&Path>) -> InstalledApps {
    let mut by_id: BTreeMap<String, InstalledApp> = BTreeMap::new();
    let icons = IconIndex::discover(home);
    for dir in application_dirs(home) {
        scan_dir(&dir, &icons, &mut by_id, 0);
    }
    InstalledApps {
        apps: by_id.into_values().collect(),
    }
}

fn application_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(h) = home {
        push_unique_app_dir(&mut dirs, h.join(".local/share/applications"));
        push_unique_app_dir(
            &mut dirs,
            h.join(".local/share/flatpak/exports/share/applications"),
        );
    }
    push_unique_app_dir(&mut dirs, PathBuf::from("/usr/local/share/applications"));
    push_unique_app_dir(&mut dirs, PathBuf::from("/usr/share/applications"));
    push_unique_app_dir(
        &mut dirs,
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
    );
    push_unique_app_dir(
        &mut dirs,
        PathBuf::from("/var/lib/snapd/desktop/applications"),
    );
    if let Ok(xdg) = std::env::var("XDG_DATA_DIRS") {
        for raw in xdg.split(':') {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                push_unique_app_dir(&mut dirs, PathBuf::from(trimmed).join("applications"));
            }
        }
    }
    dirs
}

fn push_unique_app_dir(dirs: &mut Vec<PathBuf>, dir: PathBuf) {
    if !dirs.contains(&dir) {
        dirs.push(dir);
    }
}

fn scan_dir(dir: &Path, icons: &IconIndex, out: &mut BTreeMap<String, InstalledApp>, depth: u8) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if depth == 0 && fs::metadata(&path).is_ok_and(|meta| meta.is_dir()) {
            scan_dir(&path, icons, out, 1);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some(app) = parse_desktop_entry(&path, &text, icons) {
            match out.entry(app.package_name.clone()) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(app);
                }
                std::collections::btree_map::Entry::Occupied(mut slot) => {
                    if slot.get().icon.is_empty() && !app.icon.is_empty() {
                        slot.get_mut().icon = app.icon;
                    }
                }
            }
        }
    }
}

fn parse_desktop_entry(path: &Path, text: &str, icons: &IconIndex) -> Option<InstalledApp> {
    let mut in_main = false;
    let mut name = None::<String>;
    let mut wm_class = None::<String>;
    let mut icon_name = None::<String>;
    let mut exec_bin = None::<String>;
    let mut no_display = false;
    let mut hidden = false;
    let mut entry_type = String::new();

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "Name" if name.is_none() => name = Some(v.trim().to_owned()),
            "StartupWMClass" => wm_class = Some(v.trim().to_owned()),
            "Icon" => icon_name = Some(v.trim().to_owned()),
            "Exec" if exec_bin.is_none() => exec_bin = extract_exec_binary(v),
            "NoDisplay" => no_display = v.trim().eq_ignore_ascii_case("true"),
            "Hidden" => hidden = v.trim().eq_ignore_ascii_case("true"),
            "Type" => entry_type = v.trim().to_owned(),
            _ => {}
        }
    }

    if no_display || hidden || entry_type != "Application" {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let id = wm_class
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| stem.to_owned())
        .to_ascii_lowercase();
    let label = name.unwrap_or_else(|| stem.to_owned());
    let mut icon = icon_name
        .as_deref()
        .map(|name| icons.load(name))
        .unwrap_or_default();
    if icon.is_empty() {
        for candidate in [Some(stem), Some(id.as_str()), exec_bin.as_deref()]
            .into_iter()
            .flatten()
        {
            let found = icons.load(candidate);
            if !found.is_empty() {
                icon = found;
                break;
            }
        }
    }

    Some(InstalledApp {
        package_name: id,
        label,
        icon,
    })
}

/// Expands selected desktop app IDs (from `.desktop` `package_name` or manual input) into
/// lowercased binary/process/WMClass tokens matching `SocketOwnerCache::app_id`.
#[must_use]
pub fn resolve_app_aliases(home: Option<&Path>, selected_ids: &[String]) -> Vec<String> {
    use std::collections::BTreeSet;

    if selected_ids.is_empty() {
        return Vec::new();
    }
    let wanted: BTreeSet<String> = selected_ids
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let mut out = wanted.clone();

    let mut dirs = vec![
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
    ];
    if let Some(h) = home {
        dirs.push(h.join(".local/share/applications"));
        dirs.push(h.join(".local/share/flatpak/exports/share/applications"));
    }

    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let aliases = desktop_entry_aliases(&path, &text);
            if aliases.iter().any(|a| wanted.contains(a)) {
                out.extend(aliases);
            }
        }
    }
    out.into_iter().collect()
}

fn desktop_entry_aliases(path: &Path, text: &str) -> Vec<String> {
    let mut in_main = false;
    let mut out = Vec::new();
    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
        let lower = stem.to_ascii_lowercase();
        if let Some(last) = lower.rsplit('.').next()
            && !last.is_empty()
        {
            out.push(last.to_owned());
        }
        out.push(lower);
    }
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k.trim() {
            "StartupWMClass" => {
                let norm = v.trim().to_ascii_lowercase();
                if !norm.is_empty() {
                    out.push(norm);
                }
            }
            "Exec" => {
                if let Some(bin) = extract_exec_binary(v) {
                    out.push(bin);
                }
            }
            _ => {}
        }
    }
    out
}

fn extract_exec_binary(exec_line: &str) -> Option<String> {
    for token in exec_line.split_whitespace() {
        let cleaned = token.trim_matches('"').trim_matches('\'');
        if cleaned.is_empty()
            || cleaned == "env"
            || cleaned.contains('=')
            || cleaned.starts_with('%')
            || cleaned == "flatpak"
            || cleaned == "run"
            || cleaned.starts_with('-')
        {
            continue;
        }
        let base = Path::new(cleaned)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(cleaned)
            .to_ascii_lowercase();
        if !base.is_empty() {
            return Some(base);
        }
    }
    None
}

/// Desktop label for one process. `desktop_id` is the file stem, not the binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayHit {
    pub desktop_id: String,
    pub display_name: String,
    pub icon_key: String,
}

#[derive(Clone, Debug)]
struct IndexedDesktop {
    desktop_id: String,
    display_name: String,
    icon_key: String,
}

struct DisplayRecord {
    app: IndexedDesktop,
    keys: Vec<String>,
}

/// `.desktop` names keyed by cgroup id, file stem, WM class, and exec basename.
///
/// Separate from [`resolve_app_aliases`]. A hit adds the desktop id and leaves
/// the executable basename alone, so `namida` and `com.msob7y.namida` both remain.
#[derive(Clone, Debug, Default)]
pub struct DisplayIndex {
    by_key: HashMap<String, IndexedDesktop>,
}

impl DisplayIndex {
    /// User application directories first, then system directories. The first key wins.
    #[must_use]
    pub fn load(home: Option<&Path>) -> Self {
        let mut index = Self::default();
        for dir in application_dirs(home) {
            index_dir(&dir, &mut index, 0);
        }
        index
    }

    /// Cgroup scope first, then the executable basename.
    ///
    /// A cgroup id missing from the index is still returned. Its display name
    /// stays that id until a `.desktop` file supplies `Name=`.
    #[must_use]
    pub fn resolve(&self, cgroup: Option<&str>, binary: &str) -> Option<DisplayHit> {
        if let Some(id) = cgroup.and_then(lockin_netlinux::sock_owner::desktop_id_from_cgroup) {
            if let Some(found) = self.find(&id) {
                return Some(found);
            }
            return Some(DisplayHit {
                desktop_id: id.clone(),
                display_name: id,
                icon_key: String::new(),
            });
        }
        let binary = binary.trim();
        if binary.is_empty() {
            None
        } else {
            self.find(binary)
        }
    }

    fn find(&self, key: &str) -> Option<DisplayHit> {
        self.by_key
            .get(&key.to_ascii_lowercase())
            .map(|app| DisplayHit {
                desktop_id: app.desktop_id.clone(),
                display_name: app.display_name.clone(),
                icon_key: app.icon_key.clone(),
            })
    }

    #[cfg(test)]
    fn from_dir(dir: &Path) -> Self {
        let mut index = Self::default();
        index_dir(dir, &mut index, 0);
        index
    }

    #[cfg(test)]
    fn index_path(&mut self, dir: &Path) {
        index_dir(dir, self, 0);
    }
}

fn index_dir(dir: &Path, index: &mut DisplayIndex, depth: u8) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if depth == 0 && fs::metadata(&path).is_ok_and(|meta| meta.is_dir()) {
            index_dir(&path, index, 1);
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Some(record) = parse_display_record(&path, &text) else {
            continue;
        };
        for key in record.keys {
            index
                .by_key
                .entry(key)
                .or_insert_with(|| record.app.clone());
        }
    }
}

fn parse_display_record(path: &Path, text: &str) -> Option<DisplayRecord> {
    let mut in_main = false;
    let mut name = None::<String>;
    let mut wm_class = None::<String>;
    let mut icon_key = String::new();
    let mut exec_bin = None::<String>;
    let mut try_exec = None::<String>;
    let mut no_display = false;
    let mut hidden = false;
    let mut entry_type = String::new();

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "Name" if name.is_none() => name = Some(value.trim().to_owned()),
            "StartupWMClass" => wm_class = Some(value.trim().to_owned()),
            "Icon" if icon_key.is_empty() => icon_key = value.trim().to_owned(),
            "Exec" if exec_bin.is_none() => exec_bin = extract_exec_binary(value),
            "TryExec" if try_exec.is_none() => try_exec = extract_exec_binary(value),
            "NoDisplay" => no_display = value.trim().eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.trim().eq_ignore_ascii_case("true"),
            "Type" => entry_type = value.trim().to_owned(),
            _ => {}
        }
    }

    if no_display || hidden || entry_type != "Application" {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    if stem.is_empty() {
        return None;
    }
    let mut keys = vec![stem.to_ascii_lowercase()];
    if let Some(class) = wm_class.filter(|class| !class.is_empty()) {
        keys.push(class.to_ascii_lowercase());
    }
    if let Some(bin) = exec_bin {
        keys.push(bin);
    }
    if let Some(bin) = try_exec {
        keys.push(bin);
    }
    keys.retain(|key| !key.is_empty());
    Some(DisplayRecord {
        app: IndexedDesktop {
            desktop_id: stem.to_owned(),
            display_name: name.unwrap_or_else(|| stem.to_owned()),
            icon_key,
        },
        keys,
    })
}

/// Opens a URL in `app_id`, honoring `private_tab` via `lockin_policy::linux_private_tab_argv`
/// when available, or falling back to `xdg-open`.
pub fn open_link(session: Option<&GraphicalSession>, app_id: &str, url: &str, private_tab: bool) {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return;
    }
    if private_tab
        && let Some(argv) = lockin_policy::linux_private_tab_argv(app_id, url)
        && let Some((bin, rest)) = argv.split_first()
    {
        let args: Vec<&str> = rest.iter().map(String::as_str).collect();
        spawn_in_session(session, bin, &args);
        return;
    }
    spawn_in_session(session, "xdg-open", &[url]);
}

fn spawn_in_session(session: Option<&GraphicalSession>, bin: &str, args: &[&str]) {
    if let Some(s) = session {
        let _ = build_session_cmd(s, bin, args).spawn();
        return;
    }
    // Root must not launch desktop helpers without a session user.
    if crate::window::hyprland::daemon_is_root() {
        return;
    }
    let _ = std::process::Command::new(bin).args(args).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_file_and_skips_hidden() {
        let ok = parse_desktop_entry(
            Path::new("/usr/share/applications/firefox.desktop"),
            "[Desktop Entry]\nType=Application\nName=Firefox\nStartupWMClass=firefox\n",
            &IconIndex::empty(),
        )
        .expect("parsed");
        assert_eq!(ok.package_name, "firefox");
        assert_eq!(ok.label, "Firefox");

        let hidden = parse_desktop_entry(
            Path::new("/usr/share/applications/helper.desktop"),
            "[Desktop Entry]\nType=Application\nName=Helper\nNoDisplay=true\n",
            &IconIndex::empty(),
        );
        assert!(hidden.is_none());
    }

    #[test]
    fn resolves_fallback_icon_by_exec_and_user_override_wins() {
        let home = tempfile::tempdir().expect("temp");
        let apps_sub = home.path().join(".local/share/applications/custom");
        let icons_dir = home.path().join(".local/share/icons/hicolor/48x48/apps");
        fs::create_dir_all(&apps_sub).expect("apps sub");
        fs::create_dir_all(&icons_dir).expect("icons dir");
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([0x22, 0x88, 0xCC, 255]),
        ))
        .save(icons_dir.join("cool-player.png"))
        .expect("png");

        fs::write(
            home.path().join(".local/share/applications/cool.desktop"),
            "[Desktop Entry]\nType=Application\nName=Cool Override\nExec=/usr/bin/cool-player --tray\n",
        )
        .expect("user desktop");
        fs::write(
            apps_sub.join("sub.desktop"),
            "[Desktop Entry]\nType=Application\nName=Sub App\nIcon=cool-player\n",
        )
        .expect("sub desktop");

        let scanned = scan_desktop_apps(Some(home.path()));
        let cool = scanned
            .apps
            .iter()
            .find(|a| a.package_name == "cool")
            .expect("found cool");
        assert_eq!(cool.label, "Cool Override");
        assert!(cool.icon.starts_with(b"\x89PNG"));
        let sub = scanned
            .apps
            .iter()
            .find(|a| a.package_name == "sub")
            .expect("found sub in subdir");
        assert!(sub.icon.starts_with(b"\x89PNG"));
    }

    #[test]
    fn namida_binary_keeps_the_desktop_stem() {
        let dir = tempfile::tempdir().expect("temp");
        fs::write(
            dir.path().join("com.msob7y.namida.desktop"),
            "[Desktop Entry]\nType=Application\nName=Namida\nExec=namida\nIcon=namida\n",
        )
        .expect("desktop");
        let index = DisplayIndex::from_dir(dir.path());
        let hit = index.resolve(None, "namida").expect("namida");
        assert_eq!(hit.desktop_id, "com.msob7y.namida");
        assert_eq!(hit.display_name, "Namida");
        assert_eq!(hit.icon_key, "namida");
        assert_eq!(
            index
                .resolve(None, "com.msob7y.namida")
                .expect("stem")
                .desktop_id,
            "com.msob7y.namida"
        );
    }

    #[test]
    fn cgroup_names_zen_and_wins_over_the_exec_basename() {
        let dir = tempfile::tempdir().expect("temp");
        fs::write(
            dir.path().join("app.zen_browser.zen.desktop"),
            "[Desktop Entry]\nType=Application\nName=Zen\nStartupWMClass=zen\nExec=zen\nIcon=zen-browser\n",
        )
        .expect("zen");
        fs::write(
            dir.path().join("com.msob7y.namida.desktop"),
            "[Desktop Entry]\nType=Application\nName=Namida\nExec=namida\nIcon=namida\n",
        )
        .expect("namida");
        let index = DisplayIndex::from_dir(dir.path());
        let cgroup = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-app.zen_browser.zen-4242.scope\n";
        let hit = index.resolve(Some(cgroup), "zen-bin").expect("zen");
        assert_eq!(hit.desktop_id, "app.zen_browser.zen");
        assert_eq!(hit.display_name, "Zen");
        assert_eq!(hit.icon_key, "zen-browser");
        assert!(index.resolve(None, "zen-bin").is_none());
        let mixed = index.resolve(Some(cgroup), "namida").expect("cgroup wins");
        assert_eq!(mixed.display_name, "Zen");
        assert_eq!(mixed.desktop_id, "app.zen_browser.zen");
    }

    #[test]
    fn empty_index_still_returns_the_cgroup_id() {
        let index = DisplayIndex::default();
        let hit = index
            .resolve(Some("0::/app-flatpak-com.msob7y.namida-9.scope"), "namida")
            .expect("cgroup");
        assert_eq!(hit.desktop_id, "com.msob7y.namida");
        assert_eq!(hit.display_name, "com.msob7y.namida");
        assert_eq!(hit.icon_key, "");
        assert!(index.resolve(None, "namida").is_none());
    }

    #[test]
    fn exec_wrappers_are_not_desktop_keys_and_the_first_file_wins() {
        let first = tempfile::tempdir().expect("first");
        let second = tempfile::tempdir().expect("second");
        fs::write(
            first.path().join("com.example.Wrapped.desktop"),
            "[Desktop Entry]\nType=Application\nName=Wrapped\nExec=env FOO=1 flatpak run com.example.Wrapped\nTryExec=/usr/bin/wrapped-bin\nIcon=wrapped\n",
        )
        .expect("wrapped");
        fs::write(
            first.path().join("hidden-namida.desktop"),
            "[Desktop Entry]\nType=Application\nName=Hidden\nNoDisplay=true\nExec=namida\n",
        )
        .expect("hidden");
        fs::write(
            second.path().join("namida-later.desktop"),
            "[Desktop Entry]\nType=Application\nName=Later\nExec=wrapped-bin\n",
        )
        .expect("later");
        let mut index = DisplayIndex::from_dir(first.path());
        index.index_path(second.path());
        assert!(index.resolve(None, "env").is_none());
        assert!(index.resolve(None, "flatpak").is_none());
        assert!(index.resolve(None, "namida").is_none());
        let by_exec = index.resolve(None, "com.example.Wrapped").expect("exec");
        assert_eq!(by_exec.desktop_id, "com.example.Wrapped");
        assert_eq!(by_exec.display_name, "Wrapped");
        assert_eq!(by_exec.icon_key, "wrapped");
        let by_try = index.resolve(None, "wrapped-bin").expect("tryexec");
        assert_eq!(by_try.desktop_id, "com.example.Wrapped");
        assert_eq!(by_try.display_name, "Wrapped");
    }
}
