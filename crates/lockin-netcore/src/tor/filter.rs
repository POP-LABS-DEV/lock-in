//! Fail-closed packet filtering and QUIC mitigation for Tor traffic.

use std::net::{IpAddr, Ipv4Addr};

use super::onion_dns::SyntheticOnionDns;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TorFilterVerdict {
    /// Traffic is not Tor-routed; bypasses Tor filter.
    Bypass,
    /// Allowed TCP stream traffic routed through Arti.
    AllowTcp {
        src_ip: IpAddr,
        dst_ip: IpAddr,
        src_port: u16,
        dst_port: u16,
        is_onion: bool,
    },
    /// Dropped because protocol is unsupported by Tor (fail-closed, no leak).
    DropUnsupported { reason: &'static str },
    /// QUIC on UDP 443 rejected with ICMP Port Unreachable injection to trigger immediate TCP fallback.
    RejectQuicWithIcmpUnreachable { icmp_packet: Vec<u8> },
}

/// Hostname Arti should dial for a synthetic destination.
///
/// `connect((host, port))` is hostname-only. A `fc00:7072::/64` address is not
/// that host. The mapped onion name is. An unmapped ULA is `None` so the
/// caller drops the packet instead of dialing the address.
#[must_use]
pub fn arti_connect_host(dns: &SyntheticOnionDns, dst: IpAddr) -> Option<String> {
    if !SyntheticOnionDns::is_synthetic_ip(&dst) {
        return None;
    }
    let name = dns.reverse_lookup(&dst)?;
    if name.parse::<IpAddr>().is_ok() {
        return None;
    }
    Some(name.to_owned())
}

/// Evaluates an outbound raw IP packet against Tor fail-closed rules.
///
/// Tor is strictly a TCP/stream overlay. UDP, ICMP, and raw IP protocols cannot be tunneled
/// through Tor and MUST be dropped fail-closed to prevent deanonymization leaks.
pub fn filter_tor_packet(packet: &[u8], app_is_tor_isolated: bool) -> TorFilterVerdict {
    if packet.is_empty() {
        return TorFilterVerdict::Bypass;
    }

    let version = packet[0] >> 4;
    match version {
        4 => filter_ipv4_tor_packet(packet, app_is_tor_isolated),
        6 => filter_ipv6_tor_packet(packet, app_is_tor_isolated),
        _ => TorFilterVerdict::Bypass,
    }
}

fn filter_ipv4_tor_packet(packet: &[u8], app_is_tor_isolated: bool) -> TorFilterVerdict {
    if packet.len() < 20 {
        return TorFilterVerdict::Bypass;
    }

    let ihl = ((packet[0] & 0x0F) * 4) as usize;
    if packet.len() < ihl {
        return TorFilterVerdict::Bypass;
    }

    let protocol = packet[9];
    let src_ip = IpAddr::V4(Ipv4Addr::new(
        packet[12], packet[13], packet[14], packet[15],
    ));
    let dst_ip = IpAddr::V4(Ipv4Addr::new(
        packet[16], packet[17], packet[18], packet[19],
    ));

    let is_synthetic_dest = SyntheticOnionDns::is_synthetic_ip(&dst_ip);
    let is_tor_traffic = app_is_tor_isolated || is_synthetic_dest;

    if !is_tor_traffic {
        return TorFilterVerdict::Bypass;
    }

    match protocol {
        // TCP Protocol (6)
        6 => {
            if packet.len() < ihl + 4 {
                return TorFilterVerdict::DropUnsupported {
                    reason: "Malformed TCP packet",
                };
            }
            let src_port = u16::from_be_bytes([packet[ihl], packet[ihl + 1]]);
            let dst_port = u16::from_be_bytes([packet[ihl + 2], packet[ihl + 3]]);

            TorFilterVerdict::AllowTcp {
                src_ip,
                dst_ip,
                src_port,
                dst_port,
                is_onion: is_synthetic_dest,
            }
        }

        // UDP Protocol (17)
        17 => {
            if packet.len() < ihl + 4 {
                return TorFilterVerdict::DropUnsupported {
                    reason: "Malformed UDP packet",
                };
            }
            let dst_port = u16::from_be_bytes([packet[ihl + 2], packet[ihl + 3]]);

            if dst_port == 443 {
                // QUIC mitigation: craft ICMP Port Unreachable packet so client falls back immediately to TCP
                if let Some(icmp_packet) = craft_icmpv4_port_unreachable(packet) {
                    return TorFilterVerdict::RejectQuicWithIcmpUnreachable { icmp_packet };
                }
            }

            TorFilterVerdict::DropUnsupported {
                reason: "UDP is unsupported by Tor (fail-closed)",
            }
        }

        // ICMP (1), IGMP (2), or others
        _ => TorFilterVerdict::DropUnsupported {
            reason: "Non-TCP protocol is unsupported by Tor (fail-closed)",
        },
    }
}

fn filter_ipv6_tor_packet(packet: &[u8], app_is_tor_isolated: bool) -> TorFilterVerdict {
    if packet.len() < 40 {
        return TorFilterVerdict::Bypass;
    }

    let next_header = packet[6];
    let mut src_octets = [0u8; 16];
    src_octets.copy_from_slice(&packet[8..24]);
    let src_ip = IpAddr::V6(src_octets.into());

    let mut dst_octets = [0u8; 16];
    dst_octets.copy_from_slice(&packet[24..40]);
    let dst_ip = IpAddr::V6(dst_octets.into());

    let is_synthetic_dest = SyntheticOnionDns::is_synthetic_ip(&dst_ip);
    let is_tor_traffic = app_is_tor_isolated || is_synthetic_dest;

    if !is_tor_traffic {
        return TorFilterVerdict::Bypass;
    }

    if next_header == 6 {
        // TCP
        if packet.len() < 44 {
            return TorFilterVerdict::DropUnsupported {
                reason: "Malformed IPv6 TCP packet",
            };
        }
        let src_port = u16::from_be_bytes([packet[40], packet[41]]);
        let dst_port = u16::from_be_bytes([packet[42], packet[43]]);

        TorFilterVerdict::AllowTcp {
            src_ip,
            dst_ip,
            src_port,
            dst_port,
            is_onion: is_synthetic_dest,
        }
    } else {
        TorFilterVerdict::DropUnsupported {
            reason: "Non-TCP protocol is unsupported by Tor on IPv6 (fail-closed)",
        }
    }
}

/// Crafts an RFC 792 ICMPv4 Destination Unreachable (Code 3: Port Unreachable) packet.
///
/// Contains inverted IP header + 8 bytes of ICMP header + original IP header + first 8 bytes of UDP.
pub fn craft_icmpv4_port_unreachable(original: &[u8]) -> Option<Vec<u8>> {
    if original.len() < 28 {
        return None; // Need at least IPv4 header (20) + 8 bytes of UDP
    }

    let ihl = ((original[0] & 0x0F) * 4) as usize;
    if original.len() < ihl + 8 {
        return None;
    }

    let quoted_len = ihl + 8;
    let quoted_bytes = &original[..quoted_len];

    let icmp_payload_len = 4 + quoted_len; // 4 unused bytes + quoted original header & data
    let icmp_len = 4 + icmp_payload_len; // Type(1) + Code(1) + Checksum(2) + payload
    let total_len = 20 + icmp_len;

    let mut out = vec![0u8; total_len];

    // 1. IPv4 Header (20 bytes)
    out[0] = 0x45; // Version 4, IHL 5
    out[1] = 0x00; // DSCP / ECN
    out[2..4].copy_from_slice(&(total_len as u16).to_be_bytes());
    out[4..6].copy_from_slice(&0u16.to_be_bytes()); // ID
    out[6..8].copy_from_slice(&0u16.to_be_bytes()); // Flags / Frag
    out[8] = 64; // TTL
    out[9] = 1; // Protocol: ICMP (1)
    // Invert source and destination IP
    out[12..16].copy_from_slice(&original[16..20]); // Source IP = original Dst
    out[16..20].copy_from_slice(&original[12..16]); // Destination IP = original Src

    // IPv4 header checksum
    let ip_cksum = internet_checksum(&out[0..20]);
    out[10..12].copy_from_slice(&ip_cksum.to_be_bytes());

    // 2. ICMP Header
    let icmp_start = 20;
    out[icmp_start] = 3; // Type 3: Destination Unreachable
    out[icmp_start + 1] = 3; // Code 3: Port Unreachable
    out[icmp_start + 2] = 0; // Checksum placeholder
    out[icmp_start + 3] = 0;
    // 4 unused bytes (zeros)
    out[icmp_start + 4..icmp_start + 8].copy_from_slice(&[0u8; 4]);

    // 3. Quoted data
    out[icmp_start + 8..total_len].copy_from_slice(quoted_bytes);

    // 4. ICMP Checksum
    let icmp_cksum = internet_checksum(&out[icmp_start..total_len]);
    out[icmp_start + 2..icmp_start + 4].copy_from_slice(&icmp_cksum.to_be_bytes());

    Some(out)
}

fn internet_checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        let word = u16::from_be_bytes([data[i], data[i + 1]]) as u32;
        sum += word;
        i += 2;
    }
    if i < data.len() {
        let word = u16::from_be_bytes([data[i], 0]) as u32;
        sum += word;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !sum as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_ipv4_packet(proto: u8, dst_ip: [u8; 4], dst_port: u16) -> Vec<u8> {
        let mut pkt = vec![0u8; 28];
        pkt[0] = 0x45;
        pkt[9] = proto;
        pkt[12..16].copy_from_slice(&[10, 7, 0, 2]); // src
        pkt[16..20].copy_from_slice(&dst_ip); // dst
        pkt[20..22].copy_from_slice(&12345u16.to_be_bytes()); // src port
        pkt[22..24].copy_from_slice(&dst_port.to_be_bytes()); // dst port
        pkt
    }

    #[test]
    fn test_bypass_non_tor_traffic() {
        let pkt = dummy_ipv4_packet(6, [8, 8, 8, 8], 80);
        let verdict = filter_tor_packet(&pkt, false);
        assert_eq!(verdict, TorFilterVerdict::Bypass);
    }

    #[test]
    fn test_allow_tcp_to_synthetic_onion() {
        let pkt = dummy_ipv4_packet(6, [198, 18, 0, 5], 80);
        let verdict = filter_tor_packet(&pkt, false);
        match verdict {
            TorFilterVerdict::AllowTcp {
                dst_ip,
                is_onion,
                dst_port,
                ..
            } => {
                assert!(is_onion);
                assert_eq!(dst_port, 80);
                assert_eq!(dst_ip, "198.18.0.5".parse::<IpAddr>().unwrap());
            }
            _ => panic!("expected AllowTcp"),
        }
    }

    #[test]
    fn test_quic_mitigation_on_port_443() {
        let pkt = dummy_ipv4_packet(17, [198, 18, 0, 5], 443);
        let verdict = filter_tor_packet(&pkt, false);
        match verdict {
            TorFilterVerdict::RejectQuicWithIcmpUnreachable { icmp_packet } => {
                assert_eq!(icmp_packet[9], 1); // ICMP protocol
                assert_eq!(icmp_packet[20], 3); // Type 3 (Unreachable)
                assert_eq!(icmp_packet[21], 3); // Code 3 (Port)
            }
            _ => panic!("expected RejectQuicWithIcmpUnreachable"),
        }
    }

    fn dummy_ipv6_tcp(dst: [u8; 16], dst_port: u16) -> Vec<u8> {
        let mut pkt = vec![0u8; 60];
        pkt[0] = 0x60;
        pkt[4..6].copy_from_slice(&20u16.to_be_bytes());
        pkt[6] = 6;
        pkt[7] = 64;
        pkt[8..24].copy_from_slice(&[0xfd, 0, 0x10, 0x7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
        pkt[24..40].copy_from_slice(&dst);
        pkt[40..42].copy_from_slice(&12345u16.to_be_bytes());
        pkt[42..44].copy_from_slice(&dst_port.to_be_bytes());
        pkt[52] = 0x50;
        pkt
    }

    #[test]
    fn tcp_to_ula_maps_back_to_the_onion_name() {
        use std::time::Instant;

        use super::super::onion_dns::OnionLookup;

        let mut dns = SyntheticOnionDns::new(8);
        let OnionLookup::SyntheticV6(v6) = dns.lookup("name.onion", 28, true, Instant::now())
        else {
            panic!("onion AAAA");
        };
        let verdict = filter_tor_packet(&dummy_ipv6_tcp(v6.octets(), 80), false);
        match verdict {
            TorFilterVerdict::AllowTcp {
                dst_ip, is_onion, ..
            } => {
                assert!(is_onion);
                let host = arti_connect_host(&dns, dst_ip).expect("onion name");
                assert_eq!(host, "name.onion");
                assert!(host.parse::<IpAddr>().is_err());
                assert_ne!(host, dst_ip.to_string());
            }
            other => panic!("expected AllowTcp, got {other:?}"),
        }
        let unmapped = "fc00:7072::99".parse().unwrap();
        assert!(arti_connect_host(&dns, unmapped).is_none());
    }

    #[test]
    fn test_drop_unsupported_udp_and_icmp() {
        // UDP port 8000 on Tor app
        let udp_pkt = dummy_ipv4_packet(17, [198, 18, 0, 5], 8000);
        let verdict = filter_tor_packet(&udp_pkt, true);
        assert!(matches!(verdict, TorFilterVerdict::DropUnsupported { .. }));

        // ICMP on Tor app
        let icmp_pkt = dummy_ipv4_packet(1, [198, 18, 0, 5], 0);
        let verdict = filter_tor_packet(&icmp_pkt, true);
        assert!(matches!(verdict, TorFilterVerdict::DropUnsupported { .. }));
    }
}
