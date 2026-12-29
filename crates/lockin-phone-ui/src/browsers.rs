//! Android browser app ids from `catalog/browsers.json`. Sole membership source.

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Deserialize)]
struct CatalogFile {
    entries: Vec<CatalogEntry>,
}

#[derive(Deserialize)]
struct CatalogEntry {
    platform: String,
    #[serde(default, rename = "appIds")]
    app_ids: Vec<String>,
}

fn android_app_ids() -> &'static HashSet<String> {
    static IDS: OnceLock<HashSet<String>> = OnceLock::new();
    IDS.get_or_init(|| {
        let file: CatalogFile =
            serde_json::from_str(include_str!("../../../catalog/browsers.json"))
                .expect("catalog/browsers.json parses");
        file.entries
            .into_iter()
            .filter(|entry| entry.platform == "PLATFORM_ANDROID")
            .flat_map(|entry| entry.app_ids)
            .filter(|id| !id.is_empty())
            .collect()
    })
}

/// Exact membership in the Android rows of `catalog/browsers.json`.
#[must_use]
pub fn is_catalog_browser(package: &str) -> bool {
    android_app_ids().contains(package)
}

#[cfg(test)]
mod tests {
    use super::is_catalog_browser;

    #[test]
    fn catalog_android_ids_include_firefox_family() {
        assert!(is_catalog_browser("org.mozilla.fenix"));
        assert!(is_catalog_browser("org.mozilla.fenix.nightly"));
        assert!(is_catalog_browser("org.mozilla.firefox"));
        assert!(!is_catalog_browser("com.example.notabrowser"));
    }
}
