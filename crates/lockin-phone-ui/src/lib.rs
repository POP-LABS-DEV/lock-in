//! Picks the phone UI extension for a device skin.
//!
//! The policy core never sees manufacturer strings. It matches `guarded_surface` the same way it
//! matches an app. This crate only decides which extension is installed, and what patterns that
//! extension carries.
//!
//! The wiring agent calls [`bundled_catalog`] at startup, then [`select`] with the device
//! manufacturer, model, and the package resolved from the platform settings intent.

mod browsers;
mod catalog;
mod elements;
mod entities;
mod foreground;
mod install;
mod nav_graph;
mod open_apps;
mod packs;
mod quick_settings;
mod screen;
mod url_bars;

pub use browsers::is_catalog_browser;
pub use catalog::{CatalogError, bundled_catalog, parse_catalog};
pub use elements::{ELEMENT_KIND, ElementHidePlan, matched_elements, resolve_element_hide_plan};
pub use entities::{
    extract_entities, extract_web_entities, extract_web_entities_from_rules,
    matching_row_hide_rects, notification_selectors,
};
pub use foreground::{ACTIVITY_KIND, APP_KIND, APPS_EXTENSION, activity_key, foreground_selectors};
pub use install::{extension_id, installed_extension, select};
pub use nav_graph::{NavPlan, UNKNOWN_SURFACE, plan_navigation};
pub use open_apps::curated_open_app_ids;
pub use packs::{
    pack_selectors, pack_view_id_hints, resolve_surface_action, web_url_pack_selectors,
};
pub use quick_settings::{
    QS_INTERNET, QS_PRIVATE_DNS, QS_SERVICE, QS_VPN, QUICK_SETTINGS_ID, TILE_KIND,
    quick_settings_relaxations,
};
pub use screen::{
    BrowserChrome, HOST_KIND, ScreenNode, WEB_EXTENSION, browser_chrome, host_matches_any,
    hosts_from_screen, lockin_relaxation_visible, matched_surfaces, matching_hide_rects,
    parse_url_host_and_path, protected_label_visible, urls_from_screen, web_prefix_matches,
};
pub use url_bars::{MOZILLA_PACKAGES, URL_BARS, is_url_bar_view_id, view_matches};

#[cfg(test)]
mod tests;

use lockin_proto::builtin::v1::SettingsGuardConfig;
use lockin_proto::extension::v1::InstalledExtension;

/// Selector kind declared by every phone UI extension. A flow stores this the same way it stores
/// an app selector kind.
pub const GUARDED_SURFACE: &str = "guarded_surface";

/// `config_type` on a phone UI extension. The bytes are a `PhoneUiSkin`.
pub const PHONE_UI_CONFIG_TYPE: &str = "lockin.builtin.v1.PhoneUiSkin";

/// Selector id for the uncovered settings fallback. This crate does not install an extension
/// with this id. On an uncovered skin the startup bundle stores [`PhoneUiInstall::fallback`].
pub const SETTINGS_GUARD_ID: &str = "lockin.builtin.settings_guard";

/// `detect.v1` category id for the degraded path. No view ids. The detection catalog owns the
/// model. This string is only the name the fallback config points at.
pub const FALLBACK_SCREEN_CATEGORY: &str = "settings_disable";

/// What the platform knows before any skin is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceIdentity {
    pub manufacturer: String,
    pub model: String,
    /// Package that resolved from the platform settings intent. Not a name the user typed.
    pub settings_package: String,
}

/// What startup installs.
///
/// `extension` is set only when a skin matched. It is always enabled. `user_can_disable` is always
/// false: the user does not pick this extension and cannot turn it off.
///
/// `uncovered` means no skin matched. The harness records that skin as uncovered. Pattern matching
/// then uses `fallback` (protected labels and the screen category) and nothing else.
#[derive(Clone, Debug, PartialEq)]
pub struct PhoneUiInstall {
    pub extension: Option<InstalledExtension>,
    pub uncovered: bool,
    /// The installed skin's patterns are placeholders, not ids checked on a device.
    pub example: bool,
    pub fallback: SettingsGuardConfig,
    pub user_can_disable: bool,
}

/// Labels for the degraded path. The same config whether or not a skin matched. Callers use it
/// only when [`PhoneUiInstall::uncovered`] is set.
#[must_use]
pub fn fallback_config() -> SettingsGuardConfig {
    SettingsGuardConfig {
        protected_labels: vec!["Lock-In".to_owned()],
        screen_category_id: FALLBACK_SCREEN_CATEGORY.to_owned(),
        hold_minutes: 0,
    }
}
