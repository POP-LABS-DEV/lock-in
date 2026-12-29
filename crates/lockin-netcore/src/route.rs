//! Where an allowed packet goes.
//!
//! `AllowedIPs` are a longest-prefix table. An empty list is `0.0.0.0/0` and `::/0`.
//! Encapsulation uses that table to choose the peer. Failover is not decided here.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use lockin_proto::network::v1::Transport;

use crate::packet::View;
use crate::session::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Prefix {
    pub addr: IpAddr,
    pub len: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Route {
    pub prefix: Prefix,
    pub peer: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Path {
    Straight,
    Drop,
    Tunnel,
}

pub(crate) struct Query<'a> {
    pub dest: Option<IpAddr>,
    pub transport: Transport,
    pub port: u16,
    pub excluded: bool,
    pub require_vpn: bool,
    pub lan_bypass: bool,
    pub routes: Option<&'a [Route]>,
}

#[must_use]
pub(crate) fn parse_prefix(text: &str) -> Option<Prefix> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (addr_text, len) = if let Some((addr, raw)) = text.split_once('/') {
        let len: u8 = raw.trim().parse().ok()?;
        (addr.trim(), Some(len))
    } else {
        (text, None)
    };
    let addr: IpAddr = addr_text.parse().ok()?;
    let max: u8 = if addr.is_ipv4() { 32 } else { 128 };
    let len = len.unwrap_or(max);
    if len > max {
        return None;
    }
    Some(Prefix { addr, len })
}

#[must_use]
pub(crate) fn prefixes(entries: &[String]) -> Vec<Prefix> {
    if entries.is_empty() {
        return vec![
            Prefix {
                addr: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                len: 0,
            },
            Prefix {
                addr: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
                len: 0,
            },
        ];
    }
    entries
        .iter()
        .filter_map(|entry| parse_prefix(entry))
        .collect()
}

#[must_use]
pub(crate) fn covers(prefixes: &[Prefix], ip: IpAddr) -> bool {
    prefixes.iter().any(|prefix| contains(*prefix, ip))
}

#[must_use]
pub(crate) fn longest_peer(dest: IpAddr, routes: &[Route]) -> Option<usize> {
    let mut best: Option<(u8, usize)> = None;
    for route in routes {
        if !contains(route.prefix, dest) {
            continue;
        }
        let replace = best.is_none_or(|(len, _)| route.prefix.len > len);
        if replace {
            best = Some((route.prefix.len, route.peer));
        }
    }
    best.map(|(_, peer)| peer)
}

#[must_use]
pub(crate) fn is_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(addr) => {
            contains(v4([10, 0, 0, 0], 8), ip)
                || contains(v4([172, 16, 0, 0], 12), ip)
                || contains(v4([192, 168, 0, 0], 16), ip)
                || contains(v4([169, 254, 0, 0], 16), ip)
                || contains(v4([224, 0, 0, 0], 4), ip)
                || addr.is_multicast()
        }
        IpAddr::V6(addr) => {
            contains(v6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10), ip)
                || contains(v6(Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8), ip)
                || addr.is_multicast()
        }
    }
}

#[must_use]
pub(crate) fn decide(query: &Query<'_>) -> Path {
    // Loopback, including ::1/128, always bypasses (TailSocks at 127.0.0.1:1080).
    if let Some(dest) = query.dest
        && crate::split::is_loopback(dest)
    {
        return Path::Straight;
    }

    if query.excluded {
        return if query.require_vpn {
            Path::Drop
        } else {
            Path::Straight
        };
    }
    let Some(dest) = query.dest else {
        return if query.routes.is_some() {
            Path::Tunnel
        } else {
            Path::Straight
        };
    };
    let matched = query
        .routes
        .and_then(|routes| longest_peer(dest, routes))
        .is_some();
    if query.lan_bypass && !is_dns(query.transport, query.port) && is_lan(dest) {
        if query.require_vpn {
            return if matched { Path::Tunnel } else { Path::Drop };
        }
        return Path::Straight;
    }
    if query.routes.is_none() {
        return Path::Straight;
    }
    if matched {
        return Path::Tunnel;
    }
    if query.require_vpn {
        Path::Drop
    } else {
        Path::Straight
    }
}

impl Session {
    pub(crate) fn path_for(&mut self, uid: u32, view: Option<&View<'_>>) -> Path {
        let path = self.route_path(uid, view);
        // Local-direct already owns the route. A remembered WireGuard session
        // must not pull an allowed packet back into a handshake that is down.
        if self.physical_forward() == Some(true) && path == Path::Tunnel {
            Path::Straight
        } else {
            path
        }
    }

    fn route_path(&mut self, uid: u32, view: Option<&View<'_>>) -> Path {
        self.refresh_routes();
        let dest = view.map(|item| item.dest);

        // Loopback, including ::1/128, always bypasses (TailSocks and local IPC).
        if let Some(dest) = dest
            && crate::split::is_loopback(dest)
        {
            return Path::Straight;
        }

        // When SplitPolicy is configured on the session, it drives the route decision.
        if let Some(split) = &self.split_policy {
            let tunnel_available = self.route_cache.routes.is_some();
            match split.decide_for(uid, self.app_id.as_str(), dest, tunnel_available) {
                crate::split::RouteDecision::Bypass => {
                    return if self.protections.require_vpn {
                        Path::Drop
                    } else {
                        Path::Straight
                    };
                }
                crate::split::RouteDecision::Drop => return Path::Drop,
                crate::split::RouteDecision::Tunnel => {
                    if !tunnel_available {
                        return Path::Drop;
                    }
                    if let Some(dest) = dest {
                        let matched = self
                            .route_cache
                            .routes
                            .as_deref()
                            .and_then(|routes| longest_peer(dest, routes))
                            .is_some();
                        if !matched {
                            return if self.protections.require_vpn {
                                Path::Drop
                            } else {
                                Path::Straight
                            };
                        }
                    }
                    return Path::Tunnel;
                }
            }
        }

        let query = Query {
            dest,
            transport: view.map_or(Transport::Unspecified, |item| item.transport),
            port: view.map_or(0, |item| item.dst_port),
            excluded: self.uid_excluded(uid),
            require_vpn: self.protections.require_vpn,
            lan_bypass: self.lan_bypass,
            routes: self.route_cache.routes.as_deref(),
        };
        decide(&query)
    }

    fn refresh_routes(&mut self) {
        let (owner, id) = if let Some(id) = self.hop_ids.last() {
            (RouteOwner::Hop, Some(id.as_str()))
        } else if let Some(id) = self.openvpn_active_id.as_deref() {
            (RouteOwner::OpenVpn, Some(id))
        } else if let Some(live) = self.live.as_ref() {
            (RouteOwner::Live, Some(live.id.as_str()))
        } else {
            (RouteOwner::None, None)
        };
        if self.route_cache.owner == owner && self.route_cache.id_matches(id) {
            return;
        }
        let Some(id) = id else {
            self.route_cache.clear();
            return;
        };
        let id = id.to_owned();
        let routes = if owner == RouteOwner::OpenVpn {
            Some(default_routes())
        } else if let Some(tunnel) = self.tunnels.get(&id) {
            tunnel.wireguard.as_ref().map(routes_of).or_else(|| {
                if owner == RouteOwner::Hop {
                    Some(default_routes())
                } else {
                    None
                }
            })
        } else if owner == RouteOwner::Hop && (id == "direct" || id.starts_with("direct-")) {
            Some(default_routes())
        } else {
            None
        };
        self.route_cache.owner = owner;
        self.route_cache.id = id;
        self.route_cache.routes = routes;
    }
}

fn default_routes() -> Vec<Route> {
    prefixes(&[])
        .into_iter()
        .map(|prefix| Route { prefix, peer: 0 })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RouteOwner {
    None,
    Live,
    OpenVpn,
    Hop,
}

pub(crate) struct RouteCache {
    owner: RouteOwner,
    id: String,
    routes: Option<Vec<Route>>,
}

impl Default for RouteCache {
    fn default() -> Self {
        Self {
            owner: RouteOwner::None,
            id: String::new(),
            routes: None,
        }
    }
}

impl RouteCache {
    fn clear(&mut self) {
        self.owner = RouteOwner::None;
        self.id.clear();
        self.routes = None;
    }

    fn id_matches(&self, id: Option<&str>) -> bool {
        match id {
            Some(id) => self.id == id,
            None => self.id.is_empty(),
        }
    }
}

fn routes_of(config: &lockin_proto::network::v1::WireGuardConfig) -> Vec<Route> {
    let mut routes = Vec::new();
    for (peer, spec) in config.peers.iter().enumerate() {
        for prefix in prefixes(&spec.allowed_ips) {
            routes.push(Route { prefix, peer });
        }
    }
    routes
}

fn contains(prefix: Prefix, ip: IpAddr) -> bool {
    match (prefix.addr, ip) {
        (IpAddr::V4(net), IpAddr::V4(addr)) => v4_hit(net, addr, prefix.len),
        (IpAddr::V6(net), IpAddr::V6(addr)) => v6_hit(net, addr, prefix.len),
        _ => false,
    }
}

fn v4(octets: [u8; 4], len: u8) -> Prefix {
    Prefix {
        addr: IpAddr::V4(Ipv4Addr::from(octets)),
        len,
    }
}

fn v6(addr: Ipv6Addr, len: u8) -> Prefix {
    Prefix {
        addr: IpAddr::V6(addr),
        len,
    }
}

fn v4_hit(net: Ipv4Addr, addr: Ipv4Addr, len: u8) -> bool {
    let bits = u32::from(len.min(32));
    let mask = if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    };
    (u32::from(net) & mask) == (u32::from(addr) & mask)
}

fn v6_hit(net: Ipv6Addr, addr: Ipv6Addr, len: u8) -> bool {
    let bits = u32::from(len.min(128));
    let mask = if bits == 0 {
        0
    } else {
        u128::MAX << (128 - bits)
    };
    (u128::from(net) & mask) == (u128::from(addr) & mask)
}

fn is_dns(transport: Transport, port: u16) -> bool {
    port == 53 && matches!(transport, Transport::Tcp | Transport::Udp)
}

#[cfg(test)]
mod tests {
    use lockin_proto::network::v1::Transport;

    use super::{Path, Prefix, Query, Route, decide};

    #[test]
    fn loopback_v6_stays_straight_when_vpn_required() {
        let routes = [Route {
            prefix: Prefix {
                addr: "10.0.0.0".parse().unwrap(),
                len: 8,
            },
            peer: 0,
        }];
        let query = Query {
            dest: Some("::1".parse().unwrap()),
            transport: Transport::Tcp,
            port: 80,
            excluded: false,
            require_vpn: true,
            lan_bypass: false,
            routes: Some(&routes),
        };
        assert_eq!(decide(&query), Path::Straight);
    }
}
