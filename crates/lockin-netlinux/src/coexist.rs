//! Coexist detection & kernel mark catalog for third-party Linux VPN clients.
//!
//! Supports Mullvad, `ProtonVPN`, Surfshark, `NordVPN` (`NordLynx`), Tailscale exit nodes,
//! and generic `WireGuard` (`wg*`) / `OpenVPN` (`tun*`) interfaces so Lock-In can sit at
//! Layer 1 (DNS/SNI/QUIC filtering) and pass allowed traffic through without routing
//! loops or clobbering the other VPN's transport sockets.

use std::fs;
use std::process::{Command, Stdio};

/// Well-known `(mark_value, mark_mask)` pairs used by third-party Linux VPN daemons
/// on their own encrypted outer transport sockets so they never loop back into `lockin0`.
pub const EXTERNAL_VPN_MARKS: &[(u32, u32)] = &[
    (0x0008_0000, 0x00ff_0000), // Tailscale
    (0x6d6f_6c65, 0xffff_ffff), // Mullvad WireGuard ("mole")
    (0x0000_ca6c, 0xffff_ffff), // wg-quick / Proton / Surfshark default fwmark
    (0x0000_ca6d, 0xffff_ffff), // secondary wg-quick / Proton fwmark
    (0x0000_e1f1, 0xffff_ffff), // NordLynx / NordVPN
];

/// Priority for Lock-In Layer-1 Coexist LAN/Tailscale bypass rule (runs before Coexist TUN).
pub const COEXIST_RULE_PRIORITY_BYPASS: u32 = 3950;
/// Priority for Lock-In Layer-1 Coexist external-VPN-mark bypass rules.
pub const COEXIST_RULE_PRIORITY_VPN_MARKS: u32 = 3960;
/// Priority for Lock-In Layer-1 Coexist TUN capture rule (runs ahead of default 6000/32764 rules).
pub const COEXIST_RULE_PRIORITY_TUNNEL: u32 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VpnVendor {
    Tailscale,
    Mullvad,
    Proton,
    Surfshark,
    NordLynx,
    WireGuard,
    OpenVpn,
}

impl VpnVendor {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tailscale => "Tailscale",
            Self::Mullvad => "Mullvad",
            Self::Proton => "Proton VPN",
            Self::Surfshark => "Surfshark",
            Self::NordLynx => "NordVPN",
            Self::WireGuard => "WireGuard",
            Self::OpenVpn => "OpenVPN",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedVpn {
    pub iface: String,
    pub vendor: VpnVendor,
    pub fwmark: Option<(u32, u32)>,
}

/// Classifies a Linux network interface name if it belongs to a third-party VPN client.
/// Returns `None` for Lock-In's own `lockin0`, physical NICs, Docker/bridges, and loopback.
#[must_use]
pub fn classify_vpn_iface(name: &str) -> Option<DetectedVpn> {
    if name.is_empty() || name == "lockin0" || !crate::rules::valid_ifname(name) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    if lower == "tailscale0" {
        return Some(DetectedVpn {
            iface: name.to_owned(),
            vendor: VpnVendor::Tailscale,
            fwmark: Some((0x0008_0000, 0x00ff_0000)),
        });
    }
    if lower.contains("mullvad") {
        return Some(DetectedVpn {
            iface: name.to_owned(),
            vendor: VpnVendor::Mullvad,
            fwmark: Some((0x6d6f_6c65, 0xffff_ffff)),
        });
    }
    if lower.starts_with("proton") || lower.starts_with("pvpn") {
        return Some(DetectedVpn {
            iface: name.to_owned(),
            vendor: VpnVendor::Proton,
            fwmark: Some((0x0000_ca6c, 0xffff_ffff)),
        });
    }
    if lower.starts_with("surfshark") || lower.starts_with("ss_") || lower.starts_with("ss-") {
        return Some(DetectedVpn {
            iface: name.to_owned(),
            vendor: VpnVendor::Surfshark,
            fwmark: Some((0x0000_ca6c, 0xffff_ffff)),
        });
    }
    if lower.starts_with("nordlynx") || lower.starts_with("nordtun") {
        return Some(DetectedVpn {
            iface: name.to_owned(),
            vendor: VpnVendor::NordLynx,
            fwmark: Some((0x0000_e1f1, 0xffff_ffff)),
        });
    }
    if lower.starts_with("wg") {
        return Some(DetectedVpn {
            iface: name.to_owned(),
            vendor: VpnVendor::WireGuard,
            fwmark: Some((0x0000_ca6c, 0xffff_ffff)),
        });
    }
    if lower.starts_with("tun") {
        return Some(DetectedVpn {
            iface: name.to_owned(),
            vendor: VpnVendor::OpenVpn,
            fwmark: None,
        });
    }
    None
}

/// Scans `/sys/class/net` for active competing third-party VPN interfaces.
/// Tailscale (`tailscale0`) is only included when it is actively acting as an exit node
/// (default route present in Tailscale routing table `52`).
#[must_use]
pub fn detect_other_vpns() -> Vec<DetectedVpn> {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return Vec::new();
    };
    let tailscale_exit = tailscale_exit_node_active();
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(vpn) = classify_vpn_iface(&name) {
            if vpn.vendor == VpnVendor::Tailscale && !tailscale_exit {
                continue;
            }
            found.push(vpn);
        }
    }
    found.sort_by(|a, b| a.iface.cmp(&b.iface));
    found
}

/// True when Tailscale is configured with a default exit-node route in table 52.
#[must_use]
pub fn tailscale_exit_node_active() -> bool {
    let Ok(out) = Command::new("ip")
        .args(["route", "show", "table", "52"])
        .stderr(Stdio::null())
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .any(|line| line.starts_with("default ") && line.contains("tailscale0"))
}

/// Returns the primary detected third-party VPN interface name, if any.
#[must_use]
pub fn primary_other_vpn_iface() -> String {
    detect_other_vpns()
        .into_iter()
        .next()
        .map_or_default(|v| v.iface)
}

/// True if another VPN has inserted an `ip rule` with a priority lower (higher precedence)
/// than `lockin_priority` that would capture normal unmarked traffic before `lockin0`.
#[must_use]
pub fn competing_rule_ahead_of(ip_rule_output: &str, lockin_priority: u32) -> bool {
    for line in ip_rule_output.lines() {
        let trimmed = line.trim();
        let Some((prio_str, rest)) = trimmed.split_once(':') else {
            continue;
        };
        let Ok(prio) = prio_str.trim().parse::<u32>() else {
            continue;
        };
        if prio == 0 || prio >= lockin_priority {
            continue;
        }
        // Ignore Lock-In's own LAN bypass, Tailscale CGNAT bypass, and the
        // early `lookup 52` that keeps subnet routes off the tunnel.
        if rest.contains("suppress_prefixlength")
            || rest.contains("lookup local")
            || rest.contains("100.64.0.0/10")
            || rest.contains("fd7a:115c:a1e0::/48")
            || rule_looks_up(rest, "52")
            || rest.contains("0x4c49")
            || lockin_lan_lookup_main(rest)
        {
            continue;
        }
        if rest.contains("from all") && rest.contains("lookup ") && !rest.contains("lookup main") {
            return true;
        }
    }
    false
}

/// True when this rule's action is `lookup <table>` for that exact table id.
fn rule_looks_up(rest: &str, table: &str) -> bool {
    let mut words = rest.split_whitespace();
    while let Some(word) = words.next() {
        if word == "lookup" && words.next() == Some(table) {
            return true;
        }
    }
    false
}

/// One policy rule that keeps a Tailscale destination on Tailscale's table.
///
/// Tailscale puts peer and subnet routes in table 52, not in `main`. Coexist
/// capture runs before Tailscale's own rule, so these have to run first.
/// Sending `100.64.0.0/10` to `main` hands those packets to the wifi router,
/// which cannot reach the tailnet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TailscaleRule {
    pub v6: bool,
    pub priority: u32,
    pub to_prefix: Option<&'static str>,
    pub table: &'static str,
}

/// Rules installed ahead of tunnel capture.
///
/// CGNAT and the Tailscale IPv6 range always use table 52. When Tailscale is
/// not an exit node, a bare `lookup 52` also keeps subnet routes (a media
/// server on a home LAN advertised through Tailscale) off the tunnel. That
/// bare lookup is omitted for an exit node, because table 52 then has a
/// default route and would take the whole internet around the filter.
#[must_use]
pub fn tailscale_bypass_rules(base_priority: u32, exit_node: bool) -> Vec<TailscaleRule> {
    let mut rules = vec![
        TailscaleRule {
            v6: false,
            priority: base_priority,
            to_prefix: Some("100.64.0.0/10"),
            table: "52",
        },
        TailscaleRule {
            v6: true,
            priority: base_priority,
            to_prefix: Some("fd7a:115c:a1e0::/48"),
            table: "52",
        },
    ];
    if !exit_node {
        rules.push(TailscaleRule {
            v6: false,
            priority: base_priority + 1,
            to_prefix: None,
            table: "52",
        });
        rules.push(TailscaleRule {
            v6: true,
            priority: base_priority + 1,
            to_prefix: None,
            table: "52",
        });
    }
    rules
}

/// Private and link-local destinations that must use `lookup main`.
///
/// `100.64.0.0/10` and `fd7a:115c:a1e0::/48` are Tailscale, not LAN.
pub const LAN_LOOKUP_MAIN_V4: &[&str] = &[
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
];

/// Link-local IPv6. Not the Tailscale ULA.
pub const LAN_LOOKUP_MAIN_V6: &[&str] = &["fe80::/10"];

/// One `to <prefix> lookup main` rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanLookupRule {
    pub v6: bool,
    pub priority: u32,
    pub to_prefix: &'static str,
}

/// Priority of the RFC1918 rules: two steps after the Tailscale base.
///
/// Base is `to 100.64.0.0/10 lookup 52`. Base + 1 is the bare `lookup 52`
/// that keeps advertised subnet routes off the tunnel when Tailscale is not
/// an exit node. These rules are base + 2, so a destination that exists in
/// table 52 is taken there, and everything else in these prefixes falls
/// through to `main` before tunnel capture.
#[must_use]
pub const fn lan_lookup_main_priority(tailscale_base: u32) -> u32 {
    tailscale_base.saturating_add(2)
}

/// RFC1918, link-local, and IPv6 link-local `lookup main` rules.
///
/// `priority` is [`lan_lookup_main_priority`], not the Tailscale base.
#[must_use]
pub fn lan_lookup_main_rules(priority: u32) -> Vec<LanLookupRule> {
    let mut rules = Vec::with_capacity(LAN_LOOKUP_MAIN_V4.len() + LAN_LOOKUP_MAIN_V6.len());
    for prefix in LAN_LOOKUP_MAIN_V4 {
        rules.push(LanLookupRule {
            v6: false,
            priority,
            to_prefix: prefix,
        });
    }
    for prefix in LAN_LOOKUP_MAIN_V6 {
        rules.push(LanLookupRule {
            v6: true,
            priority,
            to_prefix: prefix,
        });
    }
    rules
}

/// True when this line is one of Lock-In's private-LAN `lookup main` rules.
fn lockin_lan_lookup_main(rest: &str) -> bool {
    if !rule_looks_up(rest, "main") {
        return false;
    }
    LAN_LOOKUP_MAIN_V4
        .iter()
        .chain(LAN_LOOKUP_MAIN_V6.iter())
        .any(|prefix| rest.contains(prefix))
}

/// The old bypass. Cleanup still deletes it so an upgrade does not leave
/// tailnet addresses on the wifi route.
#[must_use]
pub fn legacy_cgnat_main_rule(priority: u32) -> TailscaleRule {
    TailscaleRule {
        v6: false,
        priority,
        to_prefix: Some("100.64.0.0/10"),
        table: "main",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;

    #[test]
    fn classifies_all_major_linux_vpn_interfaces() {
        assert_eq!(classify_vpn_iface("lockin0"), None);
        assert_eq!(classify_vpn_iface("enp4s0"), None);
        assert_eq!(classify_vpn_iface("wlan0"), None);
        assert_eq!(classify_vpn_iface("docker0"), None);

        assert_eq!(
            classify_vpn_iface("wg0-mullvad").map(|v| v.vendor),
            Some(VpnVendor::Mullvad)
        );
        assert_eq!(
            classify_vpn_iface("nordlynx").map(|v| v.vendor),
            Some(VpnVendor::NordLynx)
        );
        assert_eq!(
            classify_vpn_iface("proton0").map(|v| v.vendor),
            Some(VpnVendor::Proton)
        );
        assert_eq!(
            classify_vpn_iface("surfshark_wg").map(|v| v.vendor),
            Some(VpnVendor::Surfshark)
        );
        assert_eq!(
            classify_vpn_iface("wg0").map(|v| v.vendor),
            Some(VpnVendor::WireGuard)
        );
        assert_eq!(
            classify_vpn_iface("tun0").map(|v| v.vendor),
            Some(VpnVendor::OpenVpn)
        );
        assert_eq!(
            classify_vpn_iface("tailscale0").map(|v| v.vendor),
            Some(VpnVendor::Tailscale)
        );
    }

    #[test]
    fn detects_competing_rule_ahead_of_lockin() {
        let sample = "\
0:\tfrom all lookup local
100:\tfrom all not fwmark 0x6d6f6c65 lookup 1836018789
3950:\tfrom all lookup main suppress_prefixlength 0
4000:\tfrom all not fwmark 0x4c49 lookup 51820
32766:\tfrom all lookup main
";
        assert!(competing_rule_ahead_of(
            sample,
            COEXIST_RULE_PRIORITY_TUNNEL
        ));
        assert!(!competing_rule_ahead_of(sample, 50));
    }

    #[test]
    fn tailscale_bypass_uses_table_52_and_skips_an_exit_node_default() {
        let normal = tailscale_bypass_rules(3951, false);
        assert!(normal.iter().all(|rule| rule.table == "52"));
        assert!(normal.iter().any(|rule| {
            !rule.v6 && rule.to_prefix == Some("100.64.0.0/10") && rule.priority == 3951
        }));
        assert!(normal.iter().any(|rule| {
            rule.v6 && rule.to_prefix == Some("fd7a:115c:a1e0::/48") && rule.priority == 3951
        }));
        assert!(
            normal
                .iter()
                .any(|rule| { !rule.v6 && rule.to_prefix.is_none() && rule.priority == 3952 })
        );
        let exit = tailscale_bypass_rules(3951, true);
        assert!(exit.iter().all(|rule| rule.to_prefix.is_some()));
        assert_eq!(legacy_cgnat_main_rule(3951).table, "main");
    }

    #[test]
    fn our_tailscale_table_is_not_a_competing_vpn() {
        let sample = "\
0:\tfrom all lookup local
3951:\tfrom all to 100.64.0.0/10 lookup 52
3952:\tfrom all lookup 52
4000:\tfrom all not fwmark 0x4c49 lookup 51820
";
        assert!(!competing_rule_ahead_of(
            sample,
            COEXIST_RULE_PRIORITY_TUNNEL
        ));
    }

    #[test]
    fn lan_lookup_main_is_after_table_52_and_is_not_a_competing_vpn() {
        assert_eq!(lan_lookup_main_priority(3951), 3953);
        assert_eq!(lan_lookup_main_priority(5951), 5953);
        let rules = lan_lookup_main_rules(3953);
        let text: Vec<String> = rules
            .iter()
            .map(|rule| {
                format!(
                    "to {} lookup main priority {}",
                    rule.to_prefix, rule.priority
                )
            })
            .collect();
        assert_eq!(
            text,
            vec![
                "to 10.0.0.0/8 lookup main priority 3953",
                "to 172.16.0.0/12 lookup main priority 3953",
                "to 192.168.0.0/16 lookup main priority 3953",
                "to 169.254.0.0/16 lookup main priority 3953",
                "to fe80::/10 lookup main priority 3953",
            ]
        );
        assert!(rules.last().is_some_and(|rule| rule.v6));
        assert!(rules.iter().take(4).all(|rule| !rule.v6));
        let joined = text.join("\n");
        assert!(!joined.contains("100.64.0.0/10"));
        assert!(!joined.contains("fd7a:115c:a1e0::/48"));

        let mut sample = String::from(
            "\
0:\tfrom all lookup local
3951:\tfrom all to 100.64.0.0/10 lookup 52
3952:\tfrom all lookup 52
",
        );
        for rule in &rules {
            let _ = writeln!(
                sample,
                "{}:\tfrom all to {} lookup main",
                rule.priority, rule.to_prefix
            );
        }
        sample.push_str("4000:\tfrom all not fwmark 0x4c49 lookup 51820\n");
        assert!(!competing_rule_ahead_of(
            &sample,
            COEXIST_RULE_PRIORITY_TUNNEL
        ));
        assert!(competing_rule_ahead_of(
            "3953:\tfrom all to 10.0.0.0/8 lookup 999\n",
            COEXIST_RULE_PRIORITY_TUNNEL
        ));
    }
}
