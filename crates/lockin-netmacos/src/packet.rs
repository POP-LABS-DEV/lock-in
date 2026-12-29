//! Packet helpers that do not need root or a live utun.

use lockin_netcore::{Egress, PacketDecision, Session};

/// Coarse classification used by unit tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketNote {
    Dns,
    Tls,
    Other,
}

/// Looks at IPv4 UDP/53, TCP/853, and TCP/443 without opening a tunnel.
#[must_use]
pub fn classify_dns_or_tls(packet: &[u8]) -> PacketNote {
    if packet.len() < 20 {
        return PacketNote::Other;
    }
    let version = packet[0] >> 4;
    if version != 4 {
        return PacketNote::Other;
    }
    let ihl = usize::from(packet[0] & 0x0f) * 4;
    if ihl < 20 || packet.len() < ihl + 4 {
        return PacketNote::Other;
    }
    let proto = packet[9];
    let dest_port = u16::from_be_bytes([packet[ihl + 2], packet[ihl + 3]]);
    match (proto, dest_port) {
        (17 | 6, 53) => PacketNote::Dns,
        (6, 853) => PacketNote::Tls,
        (6, 443) => PacketNote::Tls,
        _ => PacketNote::Other,
    }
}

/// Feeds one packet into `lockin-netcore` and returns the decision.
///
/// # Errors
/// Propagates [`lockin_netcore::Error`] from [`Session::on_packet`].
pub fn handle_session_packet(
    session: &mut Session,
    uid: u32,
    app_id: &str,
    packet: &[u8],
    now_unix_ms: i64,
    scratch: &mut [u8],
) -> lockin_netcore::Result<PacketDecision> {
    session.on_packet(uid, app_id, packet, now_unix_ms, scratch)
}

/// True when the session asked to write bytes back to the tunnel.
#[must_use]
pub fn writes_tun(decision: &PacketDecision) -> bool {
    matches!(
        decision.egress,
        Egress::Inject { .. } | Egress::Straight { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_netcore::{Session, SessionConfig, full_vpn_policy};
    use lockin_proto::commitment::v1::NetworkProtections;

    fn ipv4_udp(dst_port: u16) -> Vec<u8> {
        let mut pkt = vec![0u8; 28];
        pkt[0] = 0x45;
        pkt[9] = 17;
        pkt[16..20].copy_from_slice(&[10, 7, 0, 1]);
        pkt[20] = 0x30;
        pkt[21] = 0x39;
        pkt[22..24].copy_from_slice(&dst_port.to_be_bytes());
        pkt
    }

    #[test]
    fn classifies_dns_without_root() {
        assert_eq!(classify_dns_or_tls(&ipv4_udp(53)), PacketNote::Dns);
        assert_eq!(classify_dns_or_tls(&ipv4_udp(443)), PacketNote::Other);
        assert_eq!(classify_dns_or_tls(&[0u8; 4]), PacketNote::Other);
    }

    #[test]
    fn session_handles_a_dns_query_without_root() {
        let mut session = Session::open(SessionConfig {
            device_public_key: [0u8; 32],
            protections: NetworkProtections::default(),
            policy: full_vpn_policy(),
        });
        let mut scratch = vec![0u8; 2048];
        // Minimal DNS query for example.com over UDP/53 to 10.7.0.1.
        let mut pkt = ipv4_udp(53);
        pkt.extend_from_slice(&[
            0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, b'e',
            b'x', b'a', b'm', b'p', b'l', b'e', 0x03, b'c', b'o', b'm', 0x00, 0x00, 0x01, 0x00,
            0x01,
        ]);
        let len = pkt.len() as u16;
        pkt[2..4].copy_from_slice(&len.to_be_bytes());
        let decision = handle_session_packet(
            &mut session,
            501,
            "com.apple.Safari",
            &pkt,
            1_700_000_000_000,
            &mut scratch,
        );
        assert!(decision.is_ok(), "{decision:?}");
        if let Ok(dec) = decision {
            let _ = writes_tun(&dec);
        }
    }
}
