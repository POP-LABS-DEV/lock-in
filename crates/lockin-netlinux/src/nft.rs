//! `inet lockin_net` text. This module does not run `nft`.

use std::fmt::Write as _;

use crate::rules::{FWMARK, NFT_TABLE, NameError, NetSpec, valid_ifname};

/// `lockin-relay` listens here. The output chain accepts it on loopback.
pub const RELAY_PORT: u16 = 8790;

/// `lockin-author` listens here. The output chain accepts it on loopback.
pub const AUTHOR_PORT: u16 = 8791;

/// Known public `DoH` anycast IPv4 resolvers (ported from v1 `KnownDohResolvers.kt`).
pub const KNOWN_DOH_V4: &[&str] = &[
    "1.1.1.1",
    "1.0.0.1",
    "1.1.1.2",
    "1.0.0.2",
    "1.1.1.3",
    "1.0.0.3",
    "8.8.8.8",
    "8.8.4.4",
    "9.9.9.9",
    "149.112.112.112",
    "9.9.9.10",
    "149.112.112.10",
    "208.67.222.222",
    "208.67.220.220",
    "94.140.14.14",
    "94.140.15.15",
    "45.90.28.0/24",
    "45.90.30.0/24",
    "194.242.2.2",
    "194.242.2.3",
    "185.228.168.9",
];

/// Known public `DoH` anycast IPv6 resolvers.
pub const KNOWN_DOH_V6: &[&str] = &[
    "2606:4700:4700::1111",
    "2606:4700:4700::1001",
    "2001:4860:4860::8888",
    "2001:4860:4860::8844",
    "2620:fe::fe",
    "2620:fe::9",
    "2620:119:35::35",
    "2620:119:53::53",
    "2a10:50c0::ad1:ff",
    "2a10:50c0::ad2:ff",
    "2a07:a8c0::/48",
    "2a07:a8c1::/48",
];

/// Kernel-native `NFQUEUE` + `ct mark` configuration for Local-Direct / Coexist mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NfqueueSpec {
    pub queue_num: u16,
    pub allow_mark: u32,
    pub block_mark: u32,
    /// Accept RFC1918 / link-local / ULA LAN destinations ahead of `NFQUEUE` when enabled.
    pub lan_bypass: bool,
}

/// Extended Linux nftables policy options (DoH/DoT/DoQ drop, IPv6 leak guard, DNS-only redirect,
/// Coexist allowlists for third-party Linux VPNs, and optional `NFQUEUE` + `ct mark` inspection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardenedNetSpec {
    pub base: NetSpec,
    pub block_doh_dot: bool,
    pub block_ipv6_leak: bool,
    pub dns_sink_port: Option<u16>,
    pub unmanaged_browser_cgroups: Vec<String>,
    /// Coexist mode: allow third-party VPN interfaces & marks while keeping Lock-In DNS/DoH guards.
    pub coexist_mode: bool,
    /// Validated external VPN interface names to explicitly accept in `inet lockin_net`.
    pub coexist_vpn_ifaces: Vec<String>,
    /// External VPN `(mark, mask)` pairs to explicitly accept so third-party VPN transport never drops.
    pub coexist_vpn_marks: Vec<(u32, u32)>,
    /// Optional `NFQUEUE` + `ct mark` inspection rules for Local-Direct / Coexist mode.
    pub nfqueue: Option<NfqueueSpec>,
}

impl Default for HardenedNetSpec {
    fn default() -> Self {
        Self {
            base: NetSpec::default(),
            block_doh_dot: true,
            block_ipv6_leak: true,
            dns_sink_port: None,
            unmanaged_browser_cgroups: Vec::new(),
            coexist_mode: false,
            coexist_vpn_ifaces: Vec::new(),
            coexist_vpn_marks: Vec::new(),
            nfqueue: None,
        }
    }
}

/// Atomic `nft -f -` script that rotates `allow_gen` and `block_gen` sets in-place
/// so existing conntrack flows immediately re-enter `NFQUEUE` on policy changes.
#[must_use]
pub fn nfqueue_rotate_document(allow_mark: u32, block_mark: u32) -> String {
    format!(
        "flush set inet {NFT_TABLE} allow_gen\n\
         add element inet {NFT_TABLE} allow_gen {{ {allow_mark:#x} }}\n\
         flush set inet {NFT_TABLE} block_gen\n\
         add element inet {NFT_TABLE} block_gen {{ {block_mark:#x} }}\n"
    )
}

/// Hardened nftables document covering IPv4/IPv6 leak prevention, DoH/DoT/DoQ blocking,
/// DNS-only NAT redirection, and unmanaged-browser egress isolation while strictly keeping
/// `policy accept` and allowing `lo`, `tailscale0`, `100.64.0.0/10`, and `meta mark 0x4c49`.
///
/// # Errors
/// Returns [`NameError`] when `spec.base.tun_name` is not a safe interface name.
pub fn hardened_document(spec: &HardenedNetSpec) -> Result<String, NameError> {
    if !valid_ifname(&spec.base.tun_name) {
        return Err(NameError);
    }
    let mut out = String::new();
    let doh4 = KNOWN_DOH_V4.join(", ");
    let doh6 = KNOWN_DOH_V6.join(", ");
    let _ = write!(
        out,
        "table inet {NFT_TABLE} {{\n\
         \tset doh4 {{ type ipv4_addr; flags interval; elements = {{ {doh4} }} }}\n\
         \tset doh6 {{ type ipv6_addr; flags interval; elements = {{ {doh6} }} }}\n",
    );
    if let Some(nfq) = spec.nfqueue {
        let _ = write!(
            out,
            "\tset allow_gen {{ type mark; elements = {{ {allow:#x} }} }}\n\
             \tset block_gen {{ type mark; elements = {{ {block:#x} }} }}\n",
            allow = nfq.allow_mark,
            block = nfq.block_mark,
        );
    }
    let _ = write!(
        out,
        "\tchain output {{\n\
         \t\ttype filter hook output priority 0; policy accept;\n\
         \t\toifname \"lo\" accept\n\
         \t\toifname \"tailscale0\" ip daddr 100.64.0.0/10 accept\n\
         \t\toifname \"tailscale0\" ip6 daddr fd7a:115c:a1e0::/48 accept\n\
         \t\tip daddr 127.0.0.0/8 accept\n\
         \t\tip6 daddr ::1 accept\n\
         \t\ttcp dport {RELAY_PORT} ip daddr 127.0.0.0/8 accept\n\
         \t\ttcp dport {AUTHOR_PORT} ip daddr 127.0.0.0/8 accept\n\
         \t\ttcp dport {RELAY_PORT} ip6 daddr ::1 accept\n\
         \t\ttcp dport {AUTHOR_PORT} ip6 daddr ::1 accept\n\
         \t\tip daddr 100.64.0.0/10 accept\n\
         \t\tip6 daddr fd7a:115c:a1e0::/48 accept\n\
         \t\tmeta mark & 0xff0000 == 0x80000 accept\n\
         \t\tmeta mark {FWMARK:#x} accept\n\
         \t\toifname \"{tun}\" accept\n",
        tun = spec.base.tun_name,
    );
    if spec.coexist_mode {
        for &(val, mask) in &spec.coexist_vpn_marks {
            if mask == u32::MAX {
                let _ = writeln!(out, "\t\tmeta mark {val:#x} accept");
            } else {
                let _ = writeln!(out, "\t\tmeta mark & {mask:#x} == {val:#x} accept");
            }
        }
    }
    if spec.base.require_vpn {
        out.push_str(
            "\t\tudp dport 53 drop\n\
             \t\ttcp dport 53 drop\n\
             \t\ttcp dport 853 drop\n\
             \t\tudp dport 853 drop\n",
        );
    }
    if spec.block_doh_dot {
        out.push_str(
            "\t\ttcp dport 853 drop\n\
             \t\tudp dport 853 drop\n\
             \t\tip daddr @doh4 tcp dport 443 drop\n\
             \t\tip daddr @doh4 udp dport 443 drop\n\
             \t\tip6 daddr @doh6 tcp dport 443 drop\n\
             \t\tip6 daddr @doh6 udp dport 443 drop\n",
        );
    }
    if spec.block_ipv6_leak && spec.nfqueue.is_none() {
        append_ipv6_leak_guard(&mut out);
    }
    if spec.coexist_mode && spec.nfqueue.is_none() {
        for iface in &spec.coexist_vpn_ifaces {
            if valid_ifname(iface)
                && iface != "lo"
                && iface != "tailscale0"
                && iface != &spec.base.tun_name
            {
                let _ = writeln!(out, "\t\toifname \"{iface}\" accept");
            }
        }
    }
    if let Some(nfq) = spec.nfqueue {
        append_nfqueue_rules(&mut out, nfq);
        if spec.block_ipv6_leak {
            // TCP/UDP IPv6 already entered NFQUEUE above; drop non-TCP/UDP internet IPv6.
            append_ipv6_leak_guard(&mut out);
        }
    }
    out.push_str("\t}\n");
    if spec.nfqueue.is_some() {
        append_nfqueue_post_chain(&mut out);
    }
    if let Some(port) = spec.dns_sink_port {
        append_dns_nat_chain(&mut out, port);
    }
    out.push_str("}\n");
    append_browser_table(&mut out, &spec.unmanaged_browser_cgroups);
    Ok(out)
}

/// Prevent internet IPv6 leaks while keeping `::1`, Tailscale, link-local,
/// ULA LAN, link-local multicast (ND/RS/DHCPv6/mDNS), and marked sockets open.
fn append_ipv6_leak_guard(out: &mut String) {
    out.push_str("\t\tip6 daddr != { fe80::/10, fc00::/7, ff02::/16 } meta nfproto ipv6 drop\n");
}

fn append_dns_nat_chain(out: &mut String, port: u16) {
    let _ = write!(
        out,
        "\tchain output_nat {{\n\
         \t\ttype nat hook output priority dstnat; policy accept;\n\
         \t\tmeta mark {FWMARK:#x} accept\n\
         \t\toifname \"lo\" accept\n\
         \t\tmeta l4proto {{ udp, tcp }} th dport 53 redirect to :{port}\n\
         \t}}\n"
    );
}

fn append_nfqueue_rules(out: &mut String, nfq: NfqueueSpec) {
    if nfq.lan_bypass {
        out.push_str(
            "\t\tip daddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16 } accept\n\
             \t\tip6 daddr { fe80::/10, fc00::/7 } accept\n",
        );
    }
    let _ = write!(
        out,
        "\t\tct mark @allow_gen counter accept\n\
         \t\tct mark @block_gen meta l4proto tcp counter reject with tcp reset\n\
         \t\tct mark @block_gen counter drop\n\
         \t\tmeta l4proto {{ tcp, udp }} counter queue num {q}\n",
        q = nfq.queue_num,
    );
}

/// Runs at `priority 1` after `output` (`priority 0`): `queue` is a terminal verdict for its own
/// chain, so `NF_ACCEPT` with `NFQA_MARK` resumes here and persists `meta mark` onto `ct mark`.
fn append_nfqueue_post_chain(out: &mut String) {
    out.push_str(
        "\tchain output_post {\n\
         \t\ttype filter hook output priority 1; policy accept;\n\
         \t\tmeta mark @allow_gen ct mark set meta mark counter accept\n\
         \t\tmeta mark @block_gen ct mark set meta mark meta l4proto tcp counter reject with tcp reset\n\
         \t\tmeta mark @block_gen ct mark set meta mark counter drop\n\
         \t}\n",
    );
}

fn append_browser_table(out: &mut String, cgroups: &[String]) {
    if cgroups.is_empty() {
        return;
    }
    out.push_str("table inet lockin_browsers {\n\tchain output {\n\t\ttype filter hook output priority 0; policy accept;\n");
    for cg in cgroups {
        if let Some(sanitized) = sanitize_cgroup_path(cg) {
            let level = sanitized.split('/').count();
            let _ = writeln!(
                out,
                "\t\tsocket cgroupv2 level {level} \"{sanitized}\" meta l4proto {{ tcp, udp }} th dport {{ 80, 443, 487, 853 }} drop"
            );
        }
    }
    out.push_str("\t}\n}\n");
}

fn sanitize_cgroup_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed.len() > 256 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '@' | ':'))
    {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

/// Filter table. Chain policy stays `accept`.
///
/// Loopback, Tailscale, the carrier mark, and the local relay and author
/// ports are accepted. Unmarked DNS and `DoT` are dropped only when
/// `spec.require_vpn` is set.
///
/// # Errors
///
/// [`NameError`] when `spec.tun_name` is not a safe interface name.
pub fn document(spec: &NetSpec) -> Result<String, NameError> {
    if !valid_ifname(&spec.tun_name) {
        return Err(NameError);
    }
    let mut out = String::new();
    let _ = write!(
        out,
        "table inet {NFT_TABLE} {{\n\
         \tchain output {{\n\
         \t\ttype filter hook output priority 0; policy accept;\n\
         \t\toifname \"lo\" accept\n\
         \t\toifname \"tailscale0\" ip daddr 100.64.0.0/10 accept\n\
         \t\toifname \"tailscale0\" ip6 daddr fd7a:115c:a1e0::/48 accept\n\
         \t\tip daddr 127.0.0.0/8 accept\n\
         \t\tip6 daddr ::1 accept\n\
         \t\ttcp dport {RELAY_PORT} ip daddr 127.0.0.0/8 accept\n\
         \t\ttcp dport {AUTHOR_PORT} ip daddr 127.0.0.0/8 accept\n\
         \t\ttcp dport {RELAY_PORT} ip6 daddr ::1 accept\n\
         \t\ttcp dport {AUTHOR_PORT} ip6 daddr ::1 accept\n\
         \t\tip daddr 100.64.0.0/10 accept\n\
         \t\tip6 daddr fd7a:115c:a1e0::/48 accept\n\
         \t\tmeta mark & 0xff0000 == 0x80000 accept\n\
         \t\tmeta mark {FWMARK:#x} accept\n\
         \t\toifname \"{tun}\" accept\n",
        tun = spec.tun_name,
    );
    if spec.require_vpn {
        out.push_str(
            "\t\tudp dport 53 drop\n\
             \t\ttcp dport 53 drop\n\
             \t\ttcp dport 853 drop\n",
        );
    }
    out.push_str("\t}\n}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coexist::EXTERNAL_VPN_MARKS;
    use crate::rules::rules_stay_scoped;

    #[test]
    fn coexist_hardened_nft_keeps_scope_and_guards_dns() {
        let spec = HardenedNetSpec {
            base: NetSpec {
                tun_name: "lockin0".to_owned(),
                require_vpn: false,
            },
            block_doh_dot: true,
            block_ipv6_leak: true,
            dns_sink_port: Some(crate::DEFAULT_DNS_SINK_PORT),
            unmanaged_browser_cgroups: Vec::new(),
            coexist_mode: true,
            coexist_vpn_ifaces: vec!["wg0-mullvad".to_owned(), "nordlynx".to_owned()],
            coexist_vpn_marks: EXTERNAL_VPN_MARKS.to_vec(),
            ..Default::default()
        };
        let doc = hardened_document(&spec).expect("nft doc");
        assert!(rules_stay_scoped(&doc));
        assert!(doc.contains("meta mark 0x6d6f6c65 accept"));
        assert!(doc.contains("meta mark 0xca6c accept"));
        assert!(doc.contains("meta mark 0xe1f1 accept"));
        assert!(doc.contains("oifname \"wg0-mullvad\" accept"));
        assert!(doc.contains("oifname \"nordlynx\" accept"));
        assert!(doc.contains("ip daddr @doh4 tcp dport 443 drop"));
        assert!(doc.contains("redirect to :48753"));
        // External iface accept must come AFTER DoH/DoT drop so DoH cannot bypass.
        let doh_pos = doc.find("ip daddr @doh4 tcp dport 443 drop").unwrap();
        let iface_pos = doc.find("oifname \"wg0-mullvad\" accept").unwrap();
        assert!(doh_pos < iface_pos);
    }

    #[test]
    fn nfqueue_hardened_nft_keeps_scope_inspects_coexist_ifaces_and_rotates() {
        let spec = HardenedNetSpec {
            base: NetSpec {
                tun_name: "lockin0".to_owned(),
                require_vpn: false,
            },
            block_doh_dot: true,
            block_ipv6_leak: false,
            dns_sink_port: Some(crate::DEFAULT_DNS_SINK_PORT),
            coexist_mode: true,
            coexist_vpn_ifaces: vec!["wg0-mullvad".to_owned()],
            coexist_vpn_marks: EXTERNAL_VPN_MARKS.to_vec(),
            nfqueue: Some(NfqueueSpec {
                queue_num: crate::DEFAULT_NFQUEUE_NUM,
                allow_mark: 0x4c49_0001,
                block_mark: 0x4c4a_0001,
                lan_bypass: true,
            }),
            ..Default::default()
        };
        let doc = hardened_document(&spec).expect("nfqueue doc");
        assert!(rules_stay_scoped(&doc), "{doc}");
        assert!(doc.contains("set allow_gen { type mark; elements = { 0x4c490001 } }"));
        assert!(doc.contains("set block_gen { type mark; elements = { 0x4c4a0001 } }"));
        assert!(doc.contains("ct mark @allow_gen counter accept"));
        assert!(doc.contains("meta l4proto { tcp, udp } counter queue num 48754"));
        assert!(doc.contains("chain output_post {"));
        assert!(doc.contains("type filter hook output priority 1; policy accept;"));
        assert!(doc.contains("meta mark @allow_gen ct mark set meta mark counter accept"));
        // Outer VPN marks bypass NFQUEUE, but inner traffic on wg0-mullvad must NOT bypass NFQUEUE.
        assert!(doc.contains("meta mark 0x6d6f6c65 accept"));
        assert!(!doc.contains("oifname \"wg0-mullvad\" accept"));
        let rotate = nfqueue_rotate_document(0x4c49_0002, 0x4c4a_0002);
        assert!(rotate.contains("flush set inet lockin_net allow_gen"));
        assert!(rotate.contains("add element inet lockin_net allow_gen { 0x4c490002 }"));
        assert!(rotate.contains("add element inet lockin_net block_gen { 0x4c4a0002 }"));
    }

    #[test]
    fn ipv6_leak_guard_spares_lan_ula_nd_and_tailscale_across_modes() {
        let drop_rule = "ip6 daddr != { fe80::/10, fc00::/7, ff02::/16 } meta nfproto ipv6 drop";

        // 1. Coexist TUN: drop rule runs after outer VPN marks and BEFORE external iface accepts.
        let coexist_tun = HardenedNetSpec {
            base: NetSpec {
                tun_name: "lockin0".to_owned(),
                require_vpn: false,
            },
            block_doh_dot: true,
            block_ipv6_leak: true,
            dns_sink_port: Some(crate::DEFAULT_DNS_SINK_PORT),
            coexist_mode: true,
            coexist_vpn_ifaces: vec!["wg0-mullvad".to_owned()],
            coexist_vpn_marks: EXTERNAL_VPN_MARKS.to_vec(),
            ..Default::default()
        };
        let doc = hardened_document(&coexist_tun).expect("coexist tun doc");
        assert!(rules_stay_scoped(&doc), "{doc}");
        assert!(doc.contains("ip6 daddr fd7a:115c:a1e0::/48 accept"));
        assert!(doc.contains(drop_rule), "{doc}");
        let mark_pos = doc.find("meta mark 0x6d6f6c65 accept").unwrap();
        let drop_pos = doc.find(drop_rule).unwrap();
        let iface_pos = doc.find("oifname \"wg0-mullvad\" accept").unwrap();
        assert!(mark_pos < drop_pos);
        assert!(drop_pos < iface_pos);

        // 2. NFQUEUE Direct: drop rule runs AFTER queue so TCP/UDP IPv6 stay inspected.
        let nfq = HardenedNetSpec {
            base: NetSpec {
                tun_name: "lockin0".to_owned(),
                require_vpn: false,
            },
            block_doh_dot: true,
            block_ipv6_leak: true,
            dns_sink_port: Some(crate::DEFAULT_DNS_SINK_PORT),
            coexist_mode: false,
            nfqueue: Some(NfqueueSpec {
                queue_num: crate::DEFAULT_NFQUEUE_NUM,
                allow_mark: 0x4c49_0001,
                block_mark: 0x4c4a_0001,
                lan_bypass: true,
            }),
            ..Default::default()
        };
        let nfq_doc = hardened_document(&nfq).expect("nfq doc");
        assert!(rules_stay_scoped(&nfq_doc), "{nfq_doc}");
        let queue_pos = nfq_doc
            .find("meta l4proto { tcp, udp } counter queue num 48754")
            .unwrap();
        let nfq_drop_pos = nfq_doc.find(drop_rule).unwrap();
        assert!(queue_pos < nfq_drop_pos);
    }
}
