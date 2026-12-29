use lockin_proto::network::v1::{
    DesiredSwitch, EgressIntent, LocalDirect, NetworkConfig, NetworkRuntimeState, ObservedEgress,
    OperationPhase, ProfileSelection, RouteUsability, profile_selection,
};

use super::support::{a_query, allow_unresolved, import, ipv4_udp, open, public_of, wg_text};
use crate::{Egress, PacketDecision, Session};

const CLIENT: [u8; 32] = [4; 32];
const SERVER: [u8; 32] = [5; 32];

fn at(session: &mut Session, packet: &[u8]) -> PacketDecision {
    let mut scratch = [0_u8; 2048];
    session
        .on_packet(1, "app", packet, 1, &mut scratch)
        .unwrap()
}

fn admitted_local() -> NetworkRuntimeState {
    NetworkRuntimeState {
        egress: i32::from(ObservedEgress::LocalDirect),
        operation_phase: i32::from(OperationPhase::LocalReady),
        route_usability: i32::from(RouteUsability::Unknown),
        intent: Some(NetworkConfig {
            networking: i32::from(DesiredSwitch::Enabled),
            egress: i32::from(EgressIntent::LocalDirect),
            selected_profile: Some(ProfileSelection {
                target: Some(profile_selection::Target::LocalDirect(LocalDirect {})),
            }),
            ..NetworkConfig::default()
        }),
        ..NetworkRuntimeState::default()
    }
}

fn ipv6_udp_packet(dst: [u8; 16], dport: u16, payload: &[u8]) -> Vec<u8> {
    let udp_len = 8 + payload.len();
    let mut packet = vec![0_u8; 40 + udp_len];
    packet[0] = 0x60;
    packet[4..6].copy_from_slice(&u16::try_from(udp_len).unwrap().to_be_bytes());
    packet[6] = 17;
    packet[7] = 64;
    packet[8..24].copy_from_slice(&[0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    packet[24..40].copy_from_slice(&dst);
    packet[40..42].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[42..44].copy_from_slice(&dport.to_be_bytes());
    packet[44..46].copy_from_slice(&u16::try_from(udp_len).unwrap().to_be_bytes());
    packet[48..].copy_from_slice(payload);
    packet
}

fn ipv6_tcp_packet(udp: &[u8]) -> Vec<u8> {
    let mut tcp = udp.to_vec();
    tcp[6] = 6;
    tcp.resize(60, 0);
    tcp[4..6].copy_from_slice(&20_u16.to_be_bytes());
    tcp[52] = 0x50;
    tcp
}

/// `ICMPv6` Neighbor Solicitation (135). Copied small so this file does not
/// reach into the forward-test builder.
fn icmpv6_neighbor_solicitation() -> Vec<u8> {
    let mut packet = vec![0_u8; 48];
    packet[0] = 0x60;
    packet[4..6].copy_from_slice(&8_u16.to_be_bytes());
    packet[6] = 58;
    packet[7] = 255;
    packet[40] = 135;
    packet
}

fn aaaa_query(name: &str) -> Vec<u8> {
    let mut query = a_query(name);
    let end = query.len();
    query[end - 4] = 0;
    query[end - 3] = 28;
    query
}

#[test]
fn remembered_handshake_still_relays_ipv6_on_admitted_direct() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 25)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    assert!(session.live.is_some(), "remembered wireguard session");

    session.note_runtime(&admitted_local());
    assert!(session.live.is_some(), "admitted direct keeps the session");

    let udp = ipv6_udp_packet(
        [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2],
        9,
        b"",
    );
    assert!(matches!(
        at(&mut session, &udp).egress,
        Egress::Relay { .. }
    ));
    let tcp = ipv6_tcp_packet(&udp);
    assert!(matches!(
        at(&mut session, &tcp).egress,
        Egress::Relay { .. }
    ));

    let aaaa = ipv4_udp([9, 9, 9, 9], 53, &aaaa_query("ok.example"));
    let dns = at(&mut session, &aaaa);
    assert!(!matches!(dns.egress, Egress::Inject { .. }));
    assert_eq!(dns.egress, Egress::DirectDns);

    let a = ipv4_udp([8, 8, 8, 8], 53, &a_query("googlevideo.com"));
    assert_eq!(at(&mut session, &a).egress, Egress::DirectDns);

    assert_eq!(
        at(&mut session, &icmpv6_neighbor_solicitation()).egress,
        Egress::Drop
    );
}
