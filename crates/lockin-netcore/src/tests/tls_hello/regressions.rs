use lockin_proto::network::v1::{
    DesiredSwitch, EgressIntent, NetworkConfig, NetworkRuntimeState, ObservedEgress,
    OperationPhase, RouteUsability, UnresolvedAction,
};

use super::{
    BypassKind, Egress, FlowOutcome, NOW, PollSend, TlsParseOutcome, assert_inject_rst,
    client_hello, ech_without_sni, ipv4_udp, live, open, peel, remember, send, tcp, tls_hello,
};
use crate::tests::support::a_query;

pub(super) const IP: [u8; 4] = [142, 250, 1, 2];
pub(super) const MESSAGES: &str = "instantmessaging-pa-jms-us.googleapis.com";
pub(super) const YOUTUBE: &str = "youtubei.googleapis.com";

pub(super) fn direct() -> NetworkRuntimeState {
    NetworkRuntimeState {
        egress: i32::from(ObservedEgress::LocalDirect),
        operation_phase: i32::from(OperationPhase::LocalReady),
        intent: Some(NetworkConfig {
            networking: i32::from(DesiredSwitch::Enabled),
            egress: i32::from(EgressIntent::LocalDirect),
            ..NetworkConfig::default()
        }),
        ..NetworkRuntimeState::default()
    }
}

fn split(name: &str, at: usize) -> (Vec<u8>, Vec<u8>) {
    let record = client_hello(name, 1_800, false);
    (
        tcp(IP, 443, 40_000, 1_001, 0x18, &record[..at]),
        tcp(
            IP,
            443,
            40_000,
            1_001 + u32::try_from(at).unwrap(),
            0x18,
            &record[at..],
        ),
    )
}

#[test]
fn direct_holds_even_a_split_header_and_relays_the_exact_stream_once() {
    for at in [1, 5, 7, 900] {
        let mut session = open(false);
        session.note_runtime(&direct());
        let mut scratch = [0; 4096];
        let (first, second) = split(MESSAGES, at);
        for packet in [&first, &first] {
            assert_eq!(
                send(&mut session, packet, &mut scratch).0.egress,
                Egress::Drop
            );
            assert_eq!(session.held_hello_count(), 1);
        }
        let Egress::Relay { len } = send(&mut session, &second, &mut scratch).0.egress else {
            panic!("Direct lost the split hello at {at}");
        };
        assert_eq!(&scratch[40..len], &client_hello(MESSAGES, 1800, false));
        assert_eq!(&scratch[24..28], &1_001u32.to_be_bytes());
        assert_eq!(session.held_hello_count(), 0);
        assert_eq!(session.blocked_request_count(), 0);
        assert_eq!(session.poll(NOW, &mut scratch).unwrap(), PollSend::Idle);
    }
}

#[test]
fn direct_never_relays_a_split_blocked_or_nameless_hello() {
    let mut session = open(false);
    session.note_runtime(&direct());
    session.block_name(YOUTUBE);
    remember(&mut session, MESSAGES, IP);
    let mut scratch = [0; 4096];
    for (hello, kind) in [
        (tls_hello(YOUTUBE), BypassKind::Unspecified),
        (ech_without_sni(), BypassKind::Ech),
    ] {
        let first = tcp(IP, 443, 40_000, 1001, 0x18, &hello[..20]);
        let second = tcp(IP, 443, 40_000, 1021, 0x18, &hello[20..]);
        assert_eq!(
            send(&mut session, &first, &mut scratch).0.egress,
            Egress::Drop
        );
        let denied = send(&mut session, &second, &mut scratch);
        assert_inject_rst(&denied, &second);
        assert_eq!(denied.0.bypass, kind);
        assert_eq!(session.held_hello_count(), 0);
    }
    let log = session.blocked_requests();
    assert!(log.entries.iter().any(|row| row.host == YOUTUBE
        && row.reason == "Manual block"
        && row.is_tls_handshake_0x16
        && row.tls_handshake_type == Some(1)));
    assert!(
        log.entries
            .iter()
            .any(|row| row.host.is_empty() && row.bypass_kind() == BypassKind::Ech)
    );
}

#[test]
fn conflicting_retransmissions_and_gaps_never_leave_direct() {
    let mut session = open(false);
    session.note_runtime(&direct());
    let mut scratch = [0; 4096];
    let (first, mut second) = split(MESSAGES, 900);
    let mut changed = first.clone();
    changed[100] ^= 1;
    second[27] += 1;
    for packet in [changed, second] {
        assert_eq!(
            send(&mut session, &first, &mut scratch).0.egress,
            Egress::Drop
        );
        let denied = send(&mut session, &packet, &mut scratch);
        assert_inject_rst(&denied, &packet);
        assert_eq!(denied.0.bypass, BypassKind::ClientHelloTimeout);
        assert_eq!(session.held_hello_count(), 0);
    }
}

#[test]
fn a_route_interruption_is_not_a_site_or_missing_name_verdict() {
    let mut session = open(false);
    let mut runtime = direct();
    session.note_runtime(&runtime);
    let mut scratch = [0; 4096];
    let (first, second) = split(MESSAGES, 900);
    let _ = send(&mut session, &first, &mut scratch);
    runtime.route_usability = i32::from(RouteUsability::Failed);
    session.note_runtime(&runtime);
    for part in [&second, &first] {
        let decision = send(&mut session, part, &mut scratch).0;
        assert_eq!(decision.egress, Egress::Drop);
        assert_eq!(decision.bypass, BypassKind::VpnDown);
        assert_eq!(session.held_hello_count(), 0);
    }
    session.note_runtime(&direct());
    assert_eq!(
        send(&mut session, &first, &mut scratch).0.egress,
        Egress::Drop
    );
    assert!(matches!(
        send(&mut session, &second, &mut scratch).0.egress,
        Egress::Relay { .. }
    ));
    assert!(
        session
            .blocked_requests()
            .entries
            .iter()
            .all(|row| row.host.is_empty())
    );
}

#[test]
fn a_live_route_can_reassemble_after_syn_state_was_lost() {
    let (mut session, mut server) = live();
    remember(&mut session, MESSAGES, IP);
    let mut scratch = [0; 4096];
    let (first, second) = split(MESSAGES, 5);
    let held = send(&mut session, &first, &mut scratch);
    assert_eq!(held.0.egress, Egress::Drop);
    assert_eq!(session.held_hello_count(), 1);
    let flushed = send(&mut session, &second, &mut scratch);
    assert_eq!(peel(&mut server, &flushed.1), first);
    let PollSend::Datagram { len, .. } = session.poll(NOW, &mut scratch).unwrap() else {
        panic!("lost hello tail");
    };
    assert_eq!(peel(&mut server, &scratch[..len]), second);
    assert_eq!(session.blocked_request_count(), 0);
}

#[test]
fn split_tls_honors_unresolved_block_and_the_domain_allowlist() {
    let mut session = open(false);
    session.note_runtime(&direct());
    let mut policy = session.policy().clone();
    policy.unresolved = i32::from(UnresolvedAction::Block);
    session.set_policy(policy);
    let mut scratch = [0; 4096];
    let (first, second) = split(MESSAGES, 900);
    let _ = send(&mut session, &first, &mut scratch);
    let denied = send(&mut session, &second, &mut scratch);
    assert_eq!(denied.0.bypass, BypassKind::UnresolvedDestination);
    assert_inject_rst(&denied, &second);
    remember(&mut session, MESSAGES, IP);
    session.set_domain_allow_mode(true);
    session.allow_name(MESSAGES);
    let (first, second) = split(YOUTUBE, 900);
    let _ = send(&mut session, &first, &mut scratch);
    let denied = send(&mut session, &second, &mut scratch);
    assert_eq!(denied.0.outcome, FlowOutcome::Blocked);
    assert_inject_rst(&denied, &second);
    assert!(
        session
            .blocked_requests()
            .entries
            .iter()
            .any(|row| row.host == YOUTUBE && row.parse_outcome() == TlsParseOutcome::Found)
    );
}

#[test]
fn configured_sink_is_local_even_when_the_app_or_route_is_blocked() {
    let mut session = open(false);
    session.note_runtime(&direct());
    session.set_sinkhole("192.0.2.23");
    session.block_name("instagram.com");
    let mut scratch = [0; 4096];
    let query = ipv4_udp([8, 8, 8, 8], 53, &a_query("instagram.com"));
    assert_eq!(
        send(&mut session, &query, &mut scratch).0.outcome,
        FlowOutcome::Blocked
    );
    let snapshot = session.blocked_requests();
    assert_eq!(snapshot.entries.len(), 1);
    let sink = [192, 0, 2, 23];
    let syn = tcp(sink, 443, 40_000, 1000, 0x02, &[]);
    for failed in [false, true] {
        if failed {
            session.block_uid(1);
            session.note_runtime(&NetworkRuntimeState::default());
        }
        assert_inject_rst(&send(&mut session, &syn, &mut scratch), &syn);
        for port in [53, 80, 443] {
            let packet = ipv4_udp(sink, port, b"data");
            assert_eq!(
                send(&mut session, &packet, &mut scratch).0.egress,
                Egress::Drop
            );
        }
        assert_eq!(session.blocked_requests(), snapshot);
        assert!(session.last_bypass().is_none());
        if !failed {
            let other = tcp([203, 0, 113, 10], 443, 40_000, 1000, 0x02, &[]);
            assert!(matches!(
                send(&mut session, &other, &mut scratch).0.egress,
                Egress::Relay { .. }
            ));
        }
    }
}

#[test]
fn direct_stack_consumes_the_reassembled_hello_larger_than_mtu() {
    let mut session = open(false);
    session.note_runtime(&direct());
    let mut relay = crate::forward::Forwarder::default();
    let mut scratch = [0; 4096];
    let mut syn = tcp(IP, 443, 40_000, 1_000, 0x02, &[]);
    syn[34..36].copy_from_slice(&u16::MAX.to_be_bytes());
    let reply = relay.offer_at(1, &syn, 0);
    let ack = u32::from_be_bytes(reply.tun[0][24..28].try_into().unwrap()).wrapping_add(1);
    let (first, second) = split(MESSAGES, 900);
    for mut packet in [tcp(IP, 443, 40_000, 1_001, 0x10, &[]), first, second] {
        packet[28..32].copy_from_slice(&ack.to_be_bytes());
        packet[34..36].copy_from_slice(&u16::MAX.to_be_bytes());
        match send(&mut session, &packet, &mut scratch).0.egress {
            Egress::Drop => assert_eq!(session.held_hello_count(), 1),
            Egress::Relay { len } => {
                let output = relay.offer_at(1, &scratch[..len], 0);
                if len > 40 {
                    assert_eq!(output.sends.len(), 1);
                    assert_eq!(output.sends[0].bytes, client_hello(MESSAGES, 1800, false));
                    return;
                }
                assert_eq!(output.sends.len(), 0);
            }
            other => panic!("unexpected Direct egress: {other:?}"),
        }
    }
    panic!("missing reassembled Direct hello");
}

#[test]
fn ipv6_direct_reassembly_and_local_refusal_have_valid_lengths_and_checksums() {
    use smoltcp::wire::{Ipv6Packet, TcpPacket};
    let wrap = |v4: &[u8]| {
        let mut packet = vec![0; 40];
        packet[0] = 0x60;
        packet[4..6].copy_from_slice(&u16::try_from(v4.len() - 20).unwrap().to_be_bytes());
        packet[6] = 6;
        packet[7] = 64;
        packet[8] = 0xfd;
        packet[23] = 2;
        packet[24..28].copy_from_slice(&[0x20, 1, 0x0d, 0xb8]);
        packet[39] = 1;
        packet.extend_from_slice(&v4[20..]);
        packet
    };
    let check = |bytes: &[u8]| {
        let ip = Ipv6Packet::new_checked(bytes).unwrap();
        assert_eq!(usize::from(ip.payload_len()) + 40, bytes.len());
        let segment = TcpPacket::new_checked(ip.payload()).unwrap();
        assert!(segment.verify_checksum(&ip.src_addr().into(), &ip.dst_addr().into()));
    };
    let mut session = open(false);
    session.note_runtime(&direct());
    let mut scratch = [0; 4096];
    let (first, second) = split(MESSAGES, 900);
    assert_eq!(
        send(&mut session, &wrap(&first), &mut scratch).0.egress,
        Egress::Drop
    );
    let Egress::Relay { len } = send(&mut session, &wrap(&second), &mut scratch).0.egress else {
        panic!("lost IPv6 split hello");
    };
    check(&scratch[..len]);
    assert_eq!(&scratch[60..len], &client_hello(MESSAGES, 1800, false));
    session.set_sinkhole("2001:db8::1");
    let syn = wrap(&tcp(IP, 443, 40_000, 1_000, 0x02, &[]));
    let refusal = send(&mut session, &syn, &mut scratch);
    assert_eq!(refusal.0.egress, Egress::Inject { len: 60 });
    check(&refusal.1);
    assert_eq!(refusal.1[53], 0x14);
    assert_eq!(&refusal.1[48..52], &1_001u32.to_be_bytes());
    assert_eq!(session.blocked_request_count(), 0);
}

#[test]
fn a_live_tunnel_never_seals_sink_packets_or_stale_hello_tails() {
    let (mut session, _) = live();
    let mut scratch = [0; 4096];
    let (first, second) = split(MESSAGES, 900);
    assert_eq!(
        send(&mut session, &first, &mut scratch).0.egress,
        Egress::Drop
    );
    assert!(matches!(
        send(&mut session, &second, &mut scratch).0.egress,
        Egress::Upstream { .. }
    ));
    session.set_sinkhole("142.250.1.2");
    assert_eq!(session.poll(NOW, &mut scratch).unwrap(), PollSend::Idle);
    assert_inject_rst(&send(&mut session, &second, &mut scratch), &second);
    let mut udp = ipv4_udp(IP, 443, b"test");
    for offset in [0, 1] {
        udp[7] = offset;
        assert_eq!(
            send(&mut session, &udp, &mut scratch).0.egress,
            Egress::Drop
        );
    }
    assert_eq!(session.blocked_request_count(), 0);
}
