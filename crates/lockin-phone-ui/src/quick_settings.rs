//! Quick-settings tiles that would turn Lock-In off.
//!
//! A tile is a `SystemUI` `QSTile` view, the `tile_label` on that view, or the accessibility class
//! `SystemUI` writes onto the tile. The label `TextView` is hidden from accessibility, so a custom
//! tile arrives as a `Button` or a `Switch` whose own text is the label. The same words on a
//! notification, a settings row, a status-bar icon, or a URL are not a tile, and they are not a host.

use crate::ScreenNode;

/// Builtin whose `tile` selectors name one relaxation tile.
pub const QUICK_SETTINGS_ID: &str = "lockin.builtin.quick_settings";

/// Selector kind. The key is one relaxation tile.
pub const TILE_KIND: &str = "tile";

/// Tile that disconnects the always-on VPN. AOSP's label is "VPN".
/// The production tile label is "Lock-In VPN".
pub const QS_VPN: &str = "qs-vpn";

/// Tile that opens the connection panel. That panel can turn the VPN off.
pub const QS_INTERNET: &str = "qs-internet";

/// Tile that changes Private DNS.
pub const QS_PRIVATE_DNS: &str = "qs-private-dns";

/// Tile that toggles the Lock-In accessibility service.
pub const QS_SERVICE: &str = "qs-service";

/// `android:label` of the harness accessibility service (`harness_accessibility_label`).
const SERVICE_TILE_LABEL: &str = "lockin-harness-a11y";

const SYSTEM_UI: &str = "com.android.systemui";
const TILE_LABEL_ID: &str = "com.android.systemui:id/tile_label";
/// `CustomTile` sets this on a tile that is not toggleable. `QSTileViewImpl` copies it
/// into the accessibility node and hides `tile_label`.
const TILE_BUTTON: &str = "android.widget.Button";
/// `CustomTile` sets this on a toggleable tile. The accessibility node uses it the same way.
const TILE_SWITCH: &str = "android.widget.Switch";

/// Keys for tiles in this window that would turn the VPN, Internet, Private DNS,
/// or the accessibility service off.
///
/// Scan order, once each. An empty result means the shade can stay open.
#[must_use]
pub fn quick_settings_relaxations(nodes: &[ScreenNode]) -> Vec<String> {
    let mut keys = Vec::new();
    for node in nodes {
        let Some(key) = relaxation_key(node) else {
            continue;
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys.into_iter().map(str::to_owned).collect()
}

fn relaxation_key(node: &ScreenNode) -> Option<&'static str> {
    if !is_quick_settings_tile(node) {
        return None;
    }
    tile_key(tile_name(tile_label(node)))
}

fn tile_key(name: &str) -> Option<&'static str> {
    if name.eq_ignore_ascii_case("vpn")
        || name.eq_ignore_ascii_case("vpn off")
        || name.eq_ignore_ascii_case("vpn-off")
        || name.eq_ignore_ascii_case("lock-in vpn")
    {
        Some(QS_VPN)
    } else if name.eq_ignore_ascii_case("internet") {
        Some(QS_INTERNET)
    } else if name.eq_ignore_ascii_case("private dns") {
        Some(QS_PRIVATE_DNS)
    } else if name.eq_ignore_ascii_case(SERVICE_TILE_LABEL) || name.eq_ignore_ascii_case("lock-in")
    {
        Some(QS_SERVICE)
    } else {
        None
    }
}

fn is_quick_settings_tile(node: &ScreenNode) -> bool {
    node.package_name == SYSTEM_UI
        && (node.view_id == TILE_LABEL_ID
            || node.class_name.contains("QSTile")
            || node.class_name == TILE_BUTTON
            || node.class_name == TILE_SWITCH)
}

fn tile_label(node: &ScreenNode) -> &str {
    let text = node.text.trim();
    if text.is_empty() {
        node.content_desc.trim()
    } else {
        text
    }
}

/// The tile's name is the label before the state suffix. "VPN, On" is "VPN".
fn tile_name(label: &str) -> &str {
    let first = label.split(',').next().map_or("", str::trim);
    first.strip_suffix('.').unwrap_or(first).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(
        class_name: &str,
        view_id: &str,
        text: &str,
        content_desc: &str,
        package_name: &str,
    ) -> ScreenNode {
        ScreenNode {
            text: text.to_owned(),
            content_desc: content_desc.to_owned(),
            view_id: view_id.to_owned(),
            class_name: class_name.to_owned(),
            package_name: package_name.to_owned(),
            focused: false,
            ..ScreenNode::default()
        }
    }

    fn tile(content_desc: &str) -> ScreenNode {
        node(
            "com.android.systemui.qs.tileimpl.QSTileViewImpl",
            "",
            "",
            content_desc,
            SYSTEM_UI,
        )
    }

    #[test]
    fn a_vpn_tile_and_a_service_tile_are_relaxations() {
        let nodes = [
            tile("VPN, On"),
            node(
                "android.widget.TextView",
                TILE_LABEL_ID,
                "lockin-harness-a11y",
                "",
                SYSTEM_UI,
            ),
            tile("VPN."),
        ];
        assert_eq!(
            quick_settings_relaxations(&nodes),
            [QS_VPN.to_owned(), QS_SERVICE.to_owned()]
        );
    }

    #[test]
    fn a_custom_tile_button_uses_its_own_text() {
        let nodes = [
            node(TILE_BUTTON, "", "VPN, On", "VPN", SYSTEM_UI),
            node(
                TILE_SWITCH,
                "",
                "lockin-harness-a11y, On",
                "lockin-harness-a11y",
                SYSTEM_UI,
            ),
        ];
        assert_eq!(
            quick_settings_relaxations(&nodes),
            [QS_VPN.to_owned(), QS_SERVICE.to_owned()]
        );
    }

    #[test]
    fn internet_private_dns_and_the_lock_in_tile_are_relaxations() {
        let nodes = [
            tile("Internet, Wi-Fi signal full."),
            tile("Private DNS, On"),
            tile("VPN-off"),
            tile("Lock-In VPN, On"),
            tile("Lock-In, On"),
            tile("Brightness"),
            tile("Flashlight, Off"),
        ];
        assert_eq!(
            quick_settings_relaxations(&nodes),
            [
                QS_INTERNET.to_owned(),
                QS_PRIVATE_DNS.to_owned(),
                QS_VPN.to_owned(),
                QS_SERVICE.to_owned(),
            ]
        );
    }

    #[test]
    fn shade_text_that_is_not_a_tile_is_not_a_relaxation() {
        let nodes = [
            tile("Brightness"),
            tile("Flashlight"),
            tile("Bluetooth."),
            tile("VPN settings"),
            node(
                "android.widget.TextView",
                "com.android.systemui:id/notification_title",
                "VPN",
                "",
                SYSTEM_UI,
            ),
            node(
                "android.widget.TextView",
                "",
                "Use lockin-harness-a11y",
                "Lock-In harness records window changes on the emulator.",
                "com.android.settings",
            ),
            node(
                "android.widget.TextView",
                "",
                "https://vpn.example/off",
                "",
                "com.android.chrome",
            ),
            node(
                "android.widget.ImageView",
                "com.android.systemui:id/vpn",
                "",
                "VPN",
                SYSTEM_UI,
            ),
            node(TILE_BUTTON, "", "VPN settings", "VPN", SYSTEM_UI),
            node(TILE_BUTTON, "", "Internet settings", "Internet", SYSTEM_UI),
            node(
                TILE_BUTTON,
                "",
                "Private DNS settings",
                "Private DNS",
                SYSTEM_UI,
            ),
            node(TILE_BUTTON, "", "VPN", "", "com.android.settings"),
            node(
                TILE_SWITCH,
                "",
                "Use lockin-harness-a11y",
                "",
                "com.android.settings",
            ),
        ];
        assert_eq!(quick_settings_relaxations(&nodes), Vec::<String>::new());
    }
}
