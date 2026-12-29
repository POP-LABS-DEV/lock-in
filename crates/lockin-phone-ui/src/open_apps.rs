//! Curated always-open app ids from `catalog/bundle/settings.json`. Sole membership source.

use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Deserialize)]
struct SettingsFile {
    #[serde(rename = "curatedOpenAppIds")]
    curated_open_app_ids: Vec<String>,
}

fn curated_ids() -> &'static [String] {
    static IDS: OnceLock<Vec<String>> = OnceLock::new();
    IDS.get_or_init(|| {
        let file: SettingsFile =
            serde_json::from_str(include_str!("../../../catalog/bundle/settings.json"))
                .expect("catalog/bundle/settings.json parses");
        file.curated_open_app_ids
            .into_iter()
            .filter(|id| !id.is_empty())
            .collect()
    })
}

/// Curated defaults that stay open when installed, until the user dismisses them.
#[must_use]
pub fn curated_open_app_ids() -> &'static [String] {
    curated_ids()
}

#[cfg(test)]
mod tests {
    use super::curated_open_app_ids;

    #[test]
    fn catalog_includes_banks() {
        let ids = curated_open_app_ids();
        assert!(ids.iter().any(|id| id == "com.rbc.mobile.android"));
        assert!(ids.iter().any(|id| id == "com.td"));
        assert!(!ids.iter().any(|id| id == "com.android.chrome"));
    }
}
