//! Managed-browser keys that stop VPN and proxy add-ons.
//!
//! These keys are written only while `block_browser_vpn_extensions` is on.
//! Lock-In's own add-on keeps its own `ExtensionSettings` entry, so a default
//! `proxy` block does not apply to it.

use serde_json::{Value, json};

/// Firefox and Zen add-on IDs for known browser VPN extensions.
pub const MOZILLA_VPN_EXTENSION_IDS: &[&str] = &[
    "{732216ec-0dab-43bb-ac85-4b5e1977599d}", // Surfshark
];

/// Chromium extension IDs for known browser VPN extensions.
pub const CHROMIUM_VPN_EXTENSION_IDS: &[&str] = &[
    "ailoabdmgclmfmhdagmlohpjlbpffblp", // Surfshark
    "jplgfhpmjnbigmhklmmbgecoobifkmpa", // Proton VPN
];

const BLOCK_MESSAGE: &str = "Lock-In is blocking browser VPN extensions.";

/// Adds proxy blocks and a locked direct proxy to a Mozilla policies object.
pub fn apply_mozilla_vpn_block(policies: &mut Value, lockin_id: &str) {
    let Some(obj) = policies.as_object_mut() else {
        return;
    };
    let settings = obj.entry("ExtensionSettings").or_insert_with(|| json!({}));
    if let Some(map) = settings.as_object_mut() {
        map.insert(
            "*".to_owned(),
            json!({
                "blocked_permissions": ["proxy"],
                "blocked_install_message": BLOCK_MESSAGE
            }),
        );
        for id in MOZILLA_VPN_EXTENSION_IDS {
            map.insert(
                (*id).to_owned(),
                json!({
                    "installation_mode": "blocked",
                    "blocked_install_message": BLOCK_MESSAGE
                }),
            );
        }
        allow_lockin_proxy(map, lockin_id);
    }
    obj.insert(
        "Proxy".to_owned(),
        json!({
            "Mode": "none",
            "Locked": true
        }),
    );
}

/// Adds proxy blocks and a direct proxy to a Chromium policy object.
pub fn apply_chromium_vpn_block(policy: &mut Value, lockin_id: &str) {
    let Some(obj) = policy.as_object_mut() else {
        return;
    };
    let settings = obj.entry("ExtensionSettings").or_insert_with(|| json!({}));
    if let Some(map) = settings.as_object_mut() {
        map.insert(
            "*".to_owned(),
            json!({
                "blocked_permissions": ["proxy"]
            }),
        );
        for id in CHROMIUM_VPN_EXTENSION_IDS {
            map.insert(
                (*id).to_owned(),
                json!({
                    "installation_mode": "blocked"
                }),
            );
        }
        allow_lockin_proxy(map, lockin_id);
    }
    obj.insert(
        "ProxySettings".to_owned(),
        json!({
            "ProxyMode": "direct"
        }),
    );
}

fn allow_lockin_proxy(map: &mut serde_json::Map<String, Value>, lockin_id: &str) {
    if lockin_id.is_empty() {
        return;
    }
    let entry = map.entry(lockin_id.to_owned()).or_insert_with(|| json!({}));
    if let Some(obj) = entry.as_object_mut() {
        obj.insert("blocked_permissions".to_owned(), json!([]));
    }
}
