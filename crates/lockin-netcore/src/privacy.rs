//! Lockdown checks for traffic that would miss the tunnel.
//!
//! This module does not store DNS names or tunnel keys. The session may keep
//! the last bypass destination, and nothing earlier.
//!
//! No live tunnel counts as no IPv6 route, except admitted local-direct, which
//! carries IPv6 TCP and UDP. A live tunnel counts as IPv6 only when it has
//! both an IPv6 interface address and an IPv6 `AllowedIPs` prefix. Those
//! packets are not dropped here: `fn allow` encapsulates them.
//!
//! Neighbor and Router Solicitation stay dropped. A v6 packet the egress can
//! carry that exceeds the tunnel MTU is turned into `ICMPv6` Packet Too Big
//! before it is sealed. An IPv4-only tunnel still drops other IPv6.

use std::net::{IpAddr, Ipv6Addr};

use lockin_proto::activity::v1::{TamperKind, TamperRecord};
use lockin_proto::network::v1::{BypassKind, NetworkMode, Transport};

use crate::packet::View;

const DNS: u16 = 53;
const PRIVATE_DNS_DETAIL: &str = "private DNS on";
const DOT: u16 = 853;
const HTTPS: u16 = 443;
const STUN: u16 = 3478;
const STUN_ALT: u16 = 19302;

const V4_RESOLVERS: [[u8; 4]; 5] = [
    [1, 1, 1, 1],
    [1, 0, 0, 1],
    [8, 8, 8, 8],
    [8, 8, 4, 4],
    [9, 9, 9, 9],
];

const V6_RESOLVERS: [Ipv6Addr; 6] = [
    Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111),
    Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1001),
    Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888),
    Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8844),
    Ipv6Addr::new(0x2620, 0x00fe, 0, 0, 0, 0, 0, 0x00fe),
    Ipv6Addr::new(0x2620, 0x00fe, 0, 0, 0, 0, 0, 0x0009),
];

/// One packet, borrowed fields only. `Copy`, so the check does not allocate.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy)]
pub(crate) struct Facts {
    pub require_vpn: bool,
    pub tunnel_encrypted: bool,
    pub tunnel_has_ipv6: bool,
    pub sni_blocked: bool,
    pub dest: IpAddr,
    pub transport: Transport,
    pub dst_port: u16,
}

impl Facts {
    fn dot(self) -> bool {
        self.dst_port == DOT
            && (self.transport == Transport::Tcp || self.transport == Transport::Udp)
    }

    fn stun_leak(self) -> bool {
        !self.tunnel_encrypted
            && self.transport == Transport::Udp
            && (self.dst_port == STUN || self.dst_port == STUN_ALT)
    }

    fn tcp_dns(self) -> bool {
        self.transport == Transport::Tcp && self.dst_port == DNS
    }

    fn udp_dns(self) -> bool {
        self.transport == Transport::Udp && self.dst_port == DNS
    }

    fn doh(self) -> bool {
        doh_shape(self.transport, self.dst_port, self.dest)
    }

    fn ipv6_unrouted(self) -> bool {
        self.dest.is_ipv6() && !self.tunnel_has_ipv6 && !self.udp_dns()
    }
}

/// Drops leak ports and IPv6 that the tunnel cannot carry.
/// UDP/53 is left for `dns_query`, which may still inject a local answer.
/// A blocked-name SNI on a `DoH` address is not decided here.
/// STUN (`3478`, `19302`) is dropped whenever traffic would leave outside an
/// encrypted tunnel, and allowed once encapsulated inside a live tunnel.
#[must_use]
pub(crate) fn early_leak(facts: Facts) -> Option<BypassKind> {
    if !facts.require_vpn {
        return None;
    }
    if facts.sni_blocked && facts.doh() {
        return None;
    }
    if facts.dot() || facts.stun_leak() || facts.tcp_dns() || facts.doh() || facts.ipv6_unrouted() {
        return Some(BypassKind::VpnDown);
    }
    None
}

/// `copy_out` refuses [`crate::Egress::Straight`] while the VPN is required.
#[must_use]
pub(crate) fn refuse_straight(require_vpn: bool) -> Option<BypassKind> {
    require_vpn.then_some(BypassKind::VpnDown)
}

/// Unreadable UDP/53 is dropped when the VPN is required.
#[must_use]
pub(crate) fn unparsed_dns(require_vpn: bool) -> Option<BypassKind> {
    require_vpn.then_some(BypassKind::VpnDown)
}

/// Allowed DNS is forwarded outside the tunnel only while an established route is live.
/// With no tunnel, the query would go to whatever resolver the packet named.
#[must_use]
pub(crate) fn dns_forward_outside(
    require_vpn: bool,
    established_route: bool,
) -> Option<BypassKind> {
    (require_vpn && !established_route).then_some(BypassKind::VpnDown)
}

/// SNI on TCP/443 to a well-known resolver, when the payload has one.
#[must_use]
pub(crate) fn doh_sni(view: &View<'_>) -> Option<String> {
    if !doh_shape(view.transport, view.dst_port, view.dest) {
        return None;
    }
    match crate::quic::tls_sni(view.payload) {
        crate::quic::TlsRead::Found(name) => Some(name),
        _ => None,
    }
}

/// True when any entry parses as an IPv6 prefix. A colon that is not a prefix does not count.
#[must_use]
pub(crate) fn allowed_ips_route_ipv6(cidrs: &[String]) -> bool {
    cidrs.iter().any(|cidr| prefix_is_ipv6(cidr))
}

/// True when any interface `Address` parses as an IPv6 prefix.
#[must_use]
pub(crate) fn addresses_have_ipv6(addresses: &[String]) -> bool {
    addresses.iter().any(|address| prefix_is_ipv6(address))
}

fn prefix_is_ipv6(text: &str) -> bool {
    crate::route::parse_prefix(text).is_some_and(|prefix| prefix.addr.is_ipv6())
}

fn doh_shape(transport: Transport, dst_port: u16, dest: IpAddr) -> bool {
    transport == Transport::Tcp && dst_port == HTTPS && known_resolver(dest)
}

fn known_resolver(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(addr) => V4_RESOLVERS.iter().any(|octets| addr.octets() == *octets),
        IpAddr::V6(addr) => V6_RESOLVERS.contains(&addr),
    }
}

/// Android Private DNS, as a setting. Not a packet, and it stores no query name.
///
/// The switch is an observation about the OS resolver. It does not select a
/// transport mode. The transition from off writes one
/// `TAMPER_KIND_PRIVATE_DNS_CHANGE` record. Off leaves the configured mode
/// alone and writes nothing.
#[derive(Default)]
pub(crate) struct PrivateDns {
    on: bool,
    records: Vec<TamperRecord>,
}

impl PrivateDns {
    /// `on` is the platform's Private DNS switch. A repeat `on` does not write again.
    /// Returns whether the switch flipped.
    pub(crate) fn note(&mut self, on: bool, now_unix_ms: i64) -> bool {
        let flipped = on != self.on;
        if on && !self.on {
            self.records.push(TamperRecord {
                id: format!("private-dns:{now_unix_ms}"),
                at_unix_ms: now_unix_ms,
                kind: i32::from(TamperKind::PrivateDnsChange),
                app_id: String::new(),
                detail: PRIVATE_DNS_DETAIL.to_owned(),
            });
        }
        self.on = on;
        flipped
    }

    /// The mode the policy already has. Private DNS does not change it.
    #[allow(clippy::unused_self)]
    #[must_use]
    pub(crate) fn running(&self, configured: NetworkMode) -> NetworkMode {
        configured
    }

    /// Records written on a transition to Private DNS on.
    #[must_use]
    pub(crate) fn records(&self) -> &[TamperRecord] {
        &self.records
    }
}

#[cfg(test)]
mod tests {
    use super::{addresses_have_ipv6, allowed_ips_route_ipv6};

    #[test]
    fn ipv6_cidr_parse_ignores_colons_that_are_not_prefixes() {
        assert!(allowed_ips_route_ipv6(&["::/0".into()]));
        assert!(allowed_ips_route_ipv6(&[
            "0.0.0.0/0".into(),
            "2001:db8::/32".into()
        ]));
        assert!(!allowed_ips_route_ipv6(&["0.0.0.0/0".into()]));
        assert!(!allowed_ips_route_ipv6(&["endpoint:51820".into()]));
        assert!(!allowed_ips_route_ipv6(&[]));
        assert!(addresses_have_ipv6(&[
            "10.0.0.2/32".into(),
            "fd00:107::2/128".into()
        ]));
        assert!(!addresses_have_ipv6(&["10.0.0.2/32".into()]));
    }
}
