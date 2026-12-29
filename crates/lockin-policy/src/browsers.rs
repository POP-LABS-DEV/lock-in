//! Browser package ids from `catalog/browsers.json`.
//!
//! The Browsers app list reads this file at match time. A saved list with no
//! packages still includes every catalog browser.

use std::sync::OnceLock;

struct CatalogBrowsers {
    android: Vec<String>,
    linux: Vec<String>,
    macos: Vec<String>,
    ios: Vec<String>,
}

fn catalog() -> &'static CatalogBrowsers {
    static IDS: OnceLock<CatalogBrowsers> = OnceLock::new();
    IDS.get_or_init(|| {
        let raw = include_str!("../../../catalog/browsers.json");
        let mut android = Vec::new();
        let mut linux = Vec::new();
        let mut macos = Vec::new();
        let mut ios = Vec::new();
        let mut platform = String::new();
        for (key, value) in json_strings(raw) {
            match key {
                "platform" => platform = value,
                "appIds" => {
                    let dest = match platform.as_str() {
                        "PLATFORM_ANDROID" => &mut android,
                        "PLATFORM_LINUX" => &mut linux,
                        "PLATFORM_MACOS" => &mut macos,
                        "PLATFORM_IOS" => &mut ios,
                        _ => continue,
                    };
                    if value.is_empty() || dest.iter().any(|existing| existing == &value) {
                        continue;
                    }
                    dest.push(value);
                }
                _ => {}
            }
        }
        CatalogBrowsers {
            android,
            linux,
            macos,
            ios,
        }
    })
}

/// `"key": "value"` pairs, in file order. `appIds` values are each array element.
fn json_strings(raw: &str) -> Vec<(&str, String)> {
    let mut out = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let Some((key, next)) = json_string(raw, i) else {
            break;
        };
        let mut j = next;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b':' {
            i = next;
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() {
            break;
        }
        if bytes[j] == b'"' {
            let Some((value, after)) = json_string(raw, j) else {
                break;
            };
            out.push((key, value.to_owned()));
            i = after;
            continue;
        }
        if bytes[j] == b'[' {
            let mut k = j + 1;
            let mut depth = 1;
            let mut only_strings = true;
            let mut strings = Vec::new();
            while k < bytes.len() && depth > 0 {
                if bytes[k] == b'"' {
                    let Some((value, after)) = json_string(raw, k) else {
                        break;
                    };
                    if depth == 1 {
                        strings.push(value.to_owned());
                    }
                    k = after;
                    continue;
                }
                match bytes[k] {
                    b'[' => {
                        depth += 1;
                        only_strings = false;
                    }
                    b']' => depth -= 1,
                    b'{' => only_strings = false,
                    _ => {}
                }
                k += 1;
            }
            if only_strings {
                for value in strings {
                    out.push((key, value));
                }
                i = k;
                continue;
            }
            // Objects inside the array still have their own keys. Keep scanning.
            i = j + 1;
            continue;
        }
        i = j + 1;
    }
    out
}

fn json_string(raw: &str, start: usize) -> Option<(&str, usize)> {
    let bytes = raw.as_bytes();
    if start >= bytes.len() || bytes[start] != b'"' {
        return None;
    }
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i = i.saturating_add(2);
            continue;
        }
        if bytes[i] == b'"' {
            return Some((&raw[start + 1..i], i + 1));
        }
        i += 1;
    }
    None
}

/// Android package names, in catalog order.
#[must_use]
pub fn android_browser_ids() -> &'static [String] {
    &catalog().android
}

/// Linux app ids, in catalog order.
#[must_use]
pub fn linux_browser_ids() -> &'static [String] {
    &catalog().linux
}

/// macOS bundle ids, in catalog order.
#[must_use]
pub fn macos_browser_ids() -> &'static [String] {
    &catalog().macos
}

/// iOS bundle ids, in catalog order.
#[must_use]
pub fn ios_browser_ids() -> &'static [String] {
    &catalog().ios
}

/// Exact Android/iOS/macOS bundle id, or a case-insensitive Linux app id.
#[must_use]
pub fn is_catalog_browser(app_id: &str) -> bool {
    if app_id.is_empty() {
        return false;
    }
    catalog().android.iter().any(|id| id == app_id)
        || catalog().macos.iter().any(|id| id == app_id)
        || catalog().ios.iter().any(|id| id == app_id)
        || catalog()
            .linux
            .iter()
            .any(|id| id.eq_ignore_ascii_case(app_id))
}

#[cfg(test)]
mod tests {
    use super::is_catalog_browser;

    #[test]
    fn android_ids_are_filled() {
        let ids = super::android_browser_ids();
        assert!(
            ids.iter().any(|id| id == "org.mozilla.firefox"),
            "android={ids:?}\nlinux={:?}",
            super::linux_browser_ids()
        );
    }

    #[test]
    fn catalog_includes_phone_and_desktop_browsers() {
        assert!(is_catalog_browser("org.mozilla.firefox"));
        assert!(is_catalog_browser("org.mozilla.fenix"));
        assert!(is_catalog_browser("com.android.chrome"));
        assert!(is_catalog_browser("zen"));
        assert!(is_catalog_browser("org.gnome.Epiphany"));
        assert!(is_catalog_browser("com.apple.Safari"));
        assert!(is_catalog_browser("com.apple.mobilesafari"));
        assert!(is_catalog_browser("com.google.Chrome"));
        assert!(!is_catalog_browser("com.instagram.android"));
        assert!(!is_catalog_browser("com.google.android.contacts"));
    }
}
