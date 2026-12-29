//! Host cases for a private-tab handoff. No device.
//!
//! `private-tab-firefox`: Firefox's handoff includes `private_browsing_mode=true`
//! when the flow asks.
//! `private-tab-chrome`: Chrome does not open incognito for another app. The
//! case records that limit, leaves the switch off, and does not attach Chrome's
//! incognito extra.
//!
//! Register this file with one line in `lib.rs`:
//!
//! ```text
//! mod private_tab;
//! ```
//!
//! `cargo test -p lockin-harness private_tab` runs the cases. `just harness check`
//! does not, until `runner.rs` calls [`private_tab_failed`].

#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "cmd_check does not call this module until runner.rs is wired"
    )
)]

use std::fs;
use std::path::Path;

use lockin_policy::{FIREFOX_PRIVATE_EXTRA, PrivateTabLimit, private_tab};
use serde::Deserialize;

const FIREFOX: &str = "org.mozilla.firefox";
const CHROME: &str = "com.android.chrome";
const CHROME_INCOGNITO_EXTRA: &str = "com.google.android.apps.chrome.EXTRA_OPEN_NEW_INCOGNITO_TAB";

const HOST_IDS: &[&str] = &["private-tab-firefox", "private-tab-chrome"];

struct Line {
    id: &'static str,
    ok: bool,
    detail: String,
}

#[derive(Deserialize)]
struct CatalogFile {
    entries: Vec<CatalogEntry>,
}

#[derive(Deserialize)]
struct CatalogEntry {
    #[serde(default)]
    platform: String,
    #[serde(default, rename = "appIds")]
    app_ids: Vec<String>,
    #[serde(default, rename = "privateTab")]
    private_tab: Option<CatalogPrivateTab>,
}

#[derive(Deserialize)]
struct CatalogPrivateTab {
    #[serde(default, rename = "acceptedFromOtherApps")]
    accepted_from_other_apps: bool,
    #[serde(default, rename = "booleanExtra")]
    boolean_extra: String,
}

/// Prints the two host cases. True when a handoff or the catalog disagrees.
#[must_use]
pub(crate) fn private_tab_failed() -> bool {
    println!("private-tab");
    let ran = match rows() {
        Ok(ran) => ran,
        Err(err) => {
            println!("  catalog {err}");
            return true;
        }
    };
    let drifted =
        ran.len() != HOST_IDS.len() || ran.iter().zip(HOST_IDS).any(|(row, id)| row.id != *id);
    if drifted {
        println!("  case ids do not match the host id list");
    }
    let mut failed = drifted;
    for row in &ran {
        let state = if row.ok { "ok" } else { "mismatch" };
        if !row.ok {
            failed = true;
        }
        println!("  {:<22} {state}", row.id);
        if !row.ok {
            for line in row.detail.lines() {
                println!("    {line}");
            }
        }
    }
    failed
}

/// True when `id` is one of these host cases.
#[must_use]
pub(crate) fn is_host_id(id: &str) -> bool {
    HOST_IDS.contains(&id)
}

fn rows() -> Result<Vec<Line>, String> {
    let catalog = load_catalog()?;
    Ok(vec![firefox_case(&catalog), chrome_case(&catalog)])
}

fn firefox_case(catalog: &[CatalogEntry]) -> Line {
    let id = "private-tab-firefox";
    let Some(entry) = android_entry(catalog, FIREFOX) else {
        return fail(id, "catalog has no Android Firefox entry");
    };
    let Some(tab) = entry.private_tab.as_ref() else {
        return fail(id, "catalog Firefox has no privateTab");
    };
    let mut gaps = Vec::new();
    if !tab.accepted_from_other_apps {
        gaps.push("catalog Firefox does not accept a private tab from another app".to_owned());
    }
    if tab.boolean_extra != FIREFOX_PRIVATE_EXTRA {
        gaps.push(format!(
            "catalog extra {extra}, expected {FIREFOX_PRIVATE_EXTRA}",
            extra = tab.boolean_extra
        ));
    }
    let asked = private_tab(FIREFOX, true);
    match asked.extra() {
        Some(extra) if extra.name == FIREFOX_PRIVATE_EXTRA && extra.value => {}
        Some(extra) => gaps.push(format!("extra {}={}", extra.name, extra.value)),
        None => gaps.push("Firefox handoff has no private extra".to_owned()),
    }
    if asked.limit().is_some() {
        gaps.push("Firefox private launch was recorded as a limit".to_owned());
    }
    if !asked.launched_private() || !asked.switch_on() {
        gaps.push("Firefox private launch left the switch off".to_owned());
    }
    let skipped = private_tab(FIREFOX, false);
    if skipped.extra().is_some() || skipped.limit() != Some(PrivateTabLimit::NotRequested) {
        gaps.push("Firefox attached a private extra when the flow did not ask".to_owned());
    }
    line(id, &gaps)
}

fn chrome_case(catalog: &[CatalogEntry]) -> Line {
    let id = "private-tab-chrome";
    let Some(entry) = android_entry(catalog, CHROME) else {
        return fail(id, "catalog has no Android Chrome entry");
    };
    let Some(tab) = entry.private_tab.as_ref() else {
        return fail(id, "catalog Chrome has no privateTab");
    };
    let mut gaps = Vec::new();
    if tab.accepted_from_other_apps {
        gaps.push("catalog Chrome accepts a private tab from another app".to_owned());
    }
    if tab.boolean_extra != CHROME_INCOGNITO_EXTRA {
        gaps.push(format!(
            "catalog Chrome extra {extra}",
            extra = tab.boolean_extra
        ));
    }
    let asked = private_tab(CHROME, true);
    if asked.launched_private() || asked.switch_on() {
        gaps.push("Chrome was treated as a private launch".to_owned());
    }
    if asked.limit() != Some(PrivateTabLimit::ChromeIgnoresOtherApps) {
        let limit = asked.limit().map_or("launch", PrivateTabLimit::token);
        gaps.push(format!("Chrome limit {limit}"));
    }
    if let Some(extra) = asked.extra() {
        gaps.push(format!(
            "Chrome handoff included {}={}",
            extra.name, extra.value
        ));
    }
    if asked
        .extra()
        .is_some_and(|extra| extra.name == tab.boolean_extra)
    {
        gaps.push("Chrome handoff included its incognito extra".to_owned());
    }
    let skipped = private_tab(CHROME, false);
    if skipped.limit() != Some(PrivateTabLimit::NotRequested) || skipped.extra().is_some() {
        gaps.push("Chrome recorded the incognito limit when the flow did not ask".to_owned());
    }
    line(id, &gaps)
}

fn android_entry<'a>(catalog: &'a [CatalogEntry], app_id: &str) -> Option<&'a CatalogEntry> {
    catalog.iter().find(|entry| {
        entry.platform == "PLATFORM_ANDROID" && entry.app_ids.iter().any(|id| id == app_id)
    })
}

fn load_catalog() -> Result<Vec<CatalogEntry>, String> {
    let local = Path::new("catalog/browsers.json");
    let path = if local.exists() {
        local.to_path_buf()
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/browsers.json")
    };
    let text = fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    let file: CatalogFile =
        serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(file.entries)
}

fn line(id: &'static str, gaps: &[String]) -> Line {
    Line {
        id,
        ok: gaps.is_empty(),
        detail: gaps.join("; "),
    }
}

fn fail(id: &'static str, detail: impl Into<String>) -> Line {
    Line {
        id,
        ok: false,
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{HOST_IDS, is_host_id, private_tab_failed, rows};

    #[test]
    fn private_tab_firefox_and_chrome() {
        assert!(is_host_id("private-tab-firefox"));
        assert!(is_host_id("private-tab-chrome"));
        assert!(!is_host_id("link-trampoline"));
        assert!(!is_host_id("webview-host"));
        let ran = rows().expect("catalog");
        assert_eq!(ran.iter().map(|row| row.id).collect::<Vec<_>>(), HOST_IDS);
        let failed: Vec<_> = ran
            .iter()
            .filter(|row| !row.ok)
            .map(|row| format!("{}: {}", row.id, row.detail))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
        assert!(!private_tab_failed());
    }
}
