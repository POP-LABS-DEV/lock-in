//! Flow key and flow parsing for IPv4 and IPv6 TCP and UDP packets.

use smoltcp::wire::{IpAddress, IpEndpoint};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct FlowKey {
    pub(super) src: IpAddr,
    pub(super) sport: u16,
    pub(super) dst: IpAddr,
    pub(super) dport: u16,
    pub(super) tcp: bool,
}

pub(super) struct Flow {
    pub(super) id: u64,
    pub(super) pin_gen: u64,
    pub(super) handle: smoltcp::iface::SocketHandle,
    pub(super) tcp: bool,
    pub(super) app: SocketAddr,
    pub(super) dest: SocketAddr,
    pub(super) stack_port: u16,
    pub(super) seen_ms: i64,
    /// When this seat was installed. Handshake expiry uses this clock so SYN
    /// retries cannot keep a stuck handshake forever.
    pub(super) opened_ms: i64,
    pub(super) pending_tx: VecDeque<u8>,
    pub(super) remote_eof: bool,
}

pub(super) struct Parsed {
    pub(super) key: FlowKey,
    pub(super) dest: SocketAddr,
}

pub(super) fn ip_endpoint(addr: SocketAddr) -> IpEndpoint {
    match addr {
        SocketAddr::V4(v4) => IpEndpoint::new(IpAddress::Ipv4(*v4.ip()), v4.port()),
        SocketAddr::V6(v6) => IpEndpoint::new(IpAddress::Ipv6(*v6.ip()), v6.port()),
    }
}

/// Neighbor Solicitation (135) and Router Solicitation (133) stay inside the TUN.
pub(super) fn is_icmpv6_solicitation(packet: &[u8]) -> bool {
    packet.len() >= 41 && packet[0] >> 4 == 6 && packet[6] == 58 && matches!(packet[40], 133 | 135)
}

pub(super) fn parse_packet(packet: &[u8]) -> Option<Parsed> {
    match packet.first().map(|byte| byte >> 4) {
        Some(4) => parse_v4(packet),
        Some(6) => parse_v6(packet),
        _ => None,
    }
}

pub(super) fn parse_v4(packet: &[u8]) -> Option<Parsed> {
    if packet.first().is_none_or(|byte| byte >> 4 != 4) || packet.len() < 20 {
        return None;
    }
    let header_len = usize::from(packet[0] & 0x0f) * 4;
    let total_len = usize::from(u16::from_be_bytes([packet[2], packet[3]]));
    if packet.len() < total_len || total_len < header_len || header_len < 20 {
        return None;
    }
    let proto = packet[9];
    let tcp = match proto {
        6 => true,
        17 => false,
        _ => return None,
    };
    let src_ip = Ipv4Addr::new(packet[12], packet[13], packet[14], packet[15]);
    let dst_ip = Ipv4Addr::new(packet[16], packet[17], packet[18], packet[19]);
    let payload = &packet[header_len..total_len];
    if payload.len() < 4 {
        return None;
    }
    let sport = u16::from_be_bytes([payload[0], payload[1]]);
    let dport = u16::from_be_bytes([payload[2], payload[3]]);
    Some(Parsed {
        key: FlowKey {
            src: IpAddr::V4(src_ip),
            sport,
            dst: IpAddr::V4(dst_ip),
            dport,
            tcp,
        },
        dest: SocketAddr::from((dst_ip, dport)),
    })
}

pub(super) fn parse_v6(packet: &[u8]) -> Option<Parsed> {
    if packet.len() < 44 || packet[0] >> 4 != 6 {
        return None;
    }
    let tcp = match packet[6] {
        6 => true,
        17 => false,
        _ => return None,
    };
    let payload_len = usize::from(u16::from_be_bytes([packet[4], packet[5]]));
    if payload_len < 4 || packet.len() < 40 + payload_len {
        return None;
    }
    let mut src_octets = [0_u8; 16];
    let mut dst_octets = [0_u8; 16];
    src_octets.copy_from_slice(&packet[8..24]);
    dst_octets.copy_from_slice(&packet[24..40]);
    let src_ip = Ipv6Addr::from(src_octets);
    let dst_ip = Ipv6Addr::from(dst_octets);
    let transport = &packet[40..40 + payload_len];
    let sport = u16::from_be_bytes([transport[0], transport[1]]);
    let dport = u16::from_be_bytes([transport[2], transport[3]]);
    Some(Parsed {
        key: FlowKey {
            src: IpAddr::V6(src_ip),
            sport,
            dst: IpAddr::V6(dst_ip),
            dport,
            tcp,
        },
        dest: SocketAddr::from((dst_ip, dport)),
    })
}
