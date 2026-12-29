//! Split tunneling policy, CIDR matching, and loopback preservation.
//!
//! Evaluates routing decisions across per-app UID rules and destination CIDR ranges.
//! Traffic to loopback (127.0.0.0/8) is unconditionally bypassed to preserve
//! local services such as Tailscale's `TailSocks` SOCKS5 proxy at 127.0.0.1:1080.

use std::collections::HashSet;
use std::net::IpAddr;

/// CIDR prefix representing an IP network.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IpNet {
    pub addr: IpAddr,
    pub prefix_len: u8,
}

impl IpNet {
    /// Creates a new network prefix if the length is within bounds.
    #[must_use]
    pub fn new(addr: IpAddr, prefix_len: u8) -> Option<Self> {
        let max_len = if addr.is_ipv4() { 32 } else { 128 };
        if prefix_len > max_len {
            return None;
        }
        Some(Self { addr, prefix_len })
    }

    /// Parses a CIDR notation string like "192.168.0.0/16" or "10.0.0.1/32".
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let (ip_str, prefix_str) = s.split_once('/')?;
        let addr = ip_str.trim().parse::<IpAddr>().ok()?;
        let prefix_len = prefix_str.trim().parse::<u8>().ok()?;
        Self::new(addr, prefix_len)
    }

    /// Checks whether an IP address falls within this CIDR prefix.
    #[must_use]
    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.addr, ip) {
            (IpAddr::V4(net), IpAddr::V4(addr)) => {
                let bits = u32::from(self.prefix_len.min(32));
                let mask = if bits == 0 {
                    0
                } else {
                    u32::MAX << (32 - bits)
                };
                (u32::from(net) & mask) == (u32::from(addr) & mask)
            }
            (IpAddr::V6(net), IpAddr::V6(addr)) => {
                let bits = u32::from(self.prefix_len.min(128));
                let mask = if bits == 0 {
                    0
                } else {
                    u128::MAX << (128 - bits)
                };
                (u128::from(net) & mask) == (u128::from(addr) & mask)
            }
            _ => false,
        }
    }
}

/// Routing decision determined by the split tunneling policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteDecision {
    /// Packet must be routed through the VPN tunnel.
    Tunnel,
    /// Packet must bypass the VPN tunnel and route via physical underlay.
    Bypass,
    /// Packet must be dropped (fail-closed, e.g., when tunnel is down).
    Drop,
}

/// Returns true if the IP is loopback.
///
/// Preserves Tailscale's `TailSocks` SOCKS5 proxy at 127.0.0.1:1080 and local IPC.
/// Traffic to 127.0.0.0/8 must always bypass tunnel interception.
///
/// `::1/128` is loopback, same as `127.0.0.0/8`.
#[must_use]
pub fn is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(addr) => addr.is_loopback(),
        IpAddr::V6(addr) => addr.is_loopback(),
    }
}

/// Policy configuring split tunneling rules by UID, app ID, and destination CIDR.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SplitPolicy {
    /// UIDs that bypass the VPN tunnel (route via physical underlay).
    pub excluded_uids: HashSet<u32>,
    /// UIDs that must go through the tunnel; fail-closed if tunnel down.
    pub included_uids: HashSet<u32>,
    /// Lowercased app IDs / binary names that bypass the VPN tunnel (Linux desktop parity).
    pub excluded_apps: HashSet<String>,
    /// Lowercased app IDs / binary names that must go through the tunnel; fail-closed if down.
    pub included_apps: HashSet<String>,
    /// CIDR ranges that bypass the tunnel (e.g., RFC 1918 LAN).
    pub bypass_cidrs: Vec<IpNet>,
    /// Default action for UIDs not in either set.
    pub default_tunneled: bool,
}

impl SplitPolicy {
    /// Evaluates route decision in priority order:
    /// 1. Destination IP is loopback (`127.0.0.0/8`) -> always bypass
    /// 2. Source UID is in `excluded_uids` -> bypass (physical underlay)
    /// 3. Source UID is in `included_uids` -> tunnel, fail-closed
    ///    (if tunnel unavailable, drop packet; do NOT fall through to bypass)
    /// 4. Destination IP matches any `bypass_cidrs` -> bypass
    /// 5. Default: apply `default_tunneled` (tunnel if true, bypass if false)
    #[must_use]
    pub fn decide(&self, uid: u32, dest: Option<IpAddr>, tunnel_available: bool) -> RouteDecision {
        self.decide_for(uid, "", dest, tunnel_available)
    }

    /// Evaluates route decision considering both numeric UID and normalized `app_id`.
    #[must_use]
    pub fn decide_for(
        &self,
        uid: u32,
        app_id: &str,
        dest: Option<IpAddr>,
        tunnel_available: bool,
    ) -> RouteDecision {
        // 1. Loopback always bypasses (preserves TailSocks at 127.0.0.1:1080).
        if let Some(dest) = dest
            && is_loopback(dest)
        {
            return RouteDecision::Bypass;
        }

        let norm_app = app_id.trim().to_ascii_lowercase();

        // 2. Excluded UIDs or apps always bypass.
        if self.excluded_uids.contains(&uid)
            || (!norm_app.is_empty() && self.excluded_apps.contains(&norm_app))
        {
            return RouteDecision::Bypass;
        }

        // 3. Included UIDs or apps must go through tunnel; fail-closed if down.
        if self.included_uids.contains(&uid)
            || (!norm_app.is_empty() && self.included_apps.contains(&norm_app))
        {
            return if tunnel_available {
                RouteDecision::Tunnel
            } else {
                RouteDecision::Drop
            };
        }

        // 4. Destination in bypass CIDRs bypasses.
        if let Some(dest) = dest
            && self.bypass_cidrs.iter().any(|cidr| cidr.contains(dest))
        {
            return RouteDecision::Bypass;
        }

        // 5. Default action.
        if self.default_tunneled {
            if tunnel_available {
                RouteDecision::Tunnel
            } else {
                RouteDecision::Drop
            }
        } else {
            RouteDecision::Bypass
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn test_split_loopback_always_bypasses() {
        let policy = SplitPolicy {
            included_uids: [10042].into_iter().collect(),
            default_tunneled: true,
            ..Default::default()
        };

        // Even for an included UID with default_tunneled=true, loopback bypasses.
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert_eq!(
            policy.decide(10042, Some(loopback), false),
            RouteDecision::Bypass
        );
        let loopback_socks = IpAddr::V4(Ipv4Addr::new(127, 0, 1, 10));
        assert_eq!(
            policy.decide(10042, Some(loopback_socks), true),
            RouteDecision::Bypass
        );
        let v6 = "::1".parse().unwrap();
        assert!(is_loopback(v6));
        assert_eq!(policy.decide(10042, Some(v6), false), RouteDecision::Bypass);
    }

    #[test]
    fn test_split_excluded_uid_bypasses() {
        let policy = SplitPolicy {
            excluded_uids: [10050].into_iter().collect(),
            default_tunneled: true,
            ..Default::default()
        };

        let remote = IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1));
        assert_eq!(
            policy.decide(10050, Some(remote), true),
            RouteDecision::Bypass
        );
        assert_eq!(
            policy.decide(10050, Some(remote), false),
            RouteDecision::Bypass
        );
    }

    #[test]
    fn test_split_included_uid_fail_closed() {
        let policy = SplitPolicy {
            included_uids: [10060].into_iter().collect(),
            default_tunneled: false,
            ..Default::default()
        };

        let remote = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));
        // When tunnel available -> Tunnel
        assert_eq!(
            policy.decide(10060, Some(remote), true),
            RouteDecision::Tunnel
        );
        // When tunnel unavailable -> Drop (fail-closed, not bypass!)
        assert_eq!(
            policy.decide(10060, Some(remote), false),
            RouteDecision::Drop
        );
    }

    #[test]
    fn test_split_cidr_bypass() {
        let lan_cidr = IpNet::parse("192.168.0.0/16").unwrap();
        let policy = SplitPolicy {
            bypass_cidrs: vec![lan_cidr],
            default_tunneled: true,
            ..Default::default()
        };

        // Destination 192.168.1.1 matches bypass_cidrs rule -> Bypass
        let lan_dest = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1));
        assert_eq!(
            policy.decide(10070, Some(lan_dest), true),
            RouteDecision::Bypass
        );

        // Public IP does not match bypass_cidrs -> Default (Tunnel)
        let public_dest = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
        assert_eq!(
            policy.decide(10070, Some(public_dest), true),
            RouteDecision::Tunnel
        );
    }

    #[test]
    fn test_split_app_id_bypass_and_include_on_shared_uid() {
        let policy = SplitPolicy {
            excluded_apps: ["steam".to_owned()].into_iter().collect(),
            included_apps: ["firefox".to_owned()].into_iter().collect(),
            default_tunneled: false,
            ..Default::default()
        };
        let remote = IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1));
        assert_eq!(
            policy.decide_for(1000, "Steam", Some(remote), true),
            RouteDecision::Bypass
        );
        assert_eq!(
            policy.decide_for(1000, "firefox", Some(remote), true),
            RouteDecision::Tunnel
        );
        assert_eq!(
            policy.decide_for(1000, "firefox", Some(remote), false),
            RouteDecision::Drop
        );
        assert_eq!(
            policy.decide_for(1000, "curl", Some(remote), true),
            RouteDecision::Bypass
        );
    }
}
