use std::net::{IpAddr, SocketAddr};

use lockin_proto::network::v1::{
    BypassKind, FlowOutcome, NetworkMode, QuicHandling, UnresolvedAction,
};

use super::support::{
    a_query, a_response, allow_unresolved, assert_copy, handshake, import, ipv4_tcp, ipv4_udp,
    open, public_of, selector, server_for, tls_hello, udp_quic, wg_text,
};
use crate::{DnsVerdict, Egress, PacketDecision, PollSend};

const CLIENT: [u8; 32] = [4; 32];
const SERVER: [u8; 32] = [5; 32];
const OTHER: [u8; 32] = [6; 32];

#[test]
fn filter_decision_for_a_fixed_packet_is_copy() {
    assert_copy::<PacketDecision>();
    let mut session = open(false);
    allow_unresolved(&mut session);
    let packet = ipv4_udp([9, 9, 9, 9], 853, b"abc");
    let mut scratch = [0_u8; 256];
    let decision = session
        .on_packet(11, "com.example", &packet, 5, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    assert_eq!(decision.uid, 11);
    assert!(matches!(decision.egress, Egress::Straight { len: 31 }));
    assert_eq!(&scratch[..3], &packet[..3]);
    let flow = session.network_flow().unwrap();
    assert_eq!(flow.uid, 11);
    assert_eq!(flow.app_id, "com.example");
}

#[test]
fn blocked_dns_is_local_and_does_not_fill_the_address_map() {
    let mut session = open(false);
    session.block_name("Blocked.Example");
    let mut out = [0_u8; 512];
    let query = a_query("blocked.example");
    let verdict = session.resolve(&query, 0, &mut out).unwrap();
    let DnsVerdict::Sink { len } = verdict else {
        panic!("expected sink, got {verdict:?}");
    };
    assert!(
        out[..len]
            .windows(4)
            .any(|bytes| bytes == [203, 0, 113, 10])
    );
    assert!(
        session
            .resolved_name(IpAddr::from([203, 0, 113, 10]), 0)
            .is_none()
    );

    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().sinkhole_address.clear();
    session.set_policy(policy);
    let verdict = session.resolve(&query, 0, &mut out).unwrap();
    assert!(matches!(verdict, DnsVerdict::NxDomain { .. }));
    assert_eq!(out[3] & 0x0f, 3);
}

#[test]
fn allowed_dns_uses_policy_forwarders_then_tunnel_dns() {
    let mut session = open(false);
    let mut out = [0_u8; 512];
    let verdict = session
        .resolve(&a_query("ok.example"), 0, &mut out)
        .unwrap();
    assert!(matches!(verdict, DnsVerdict::ServFail { .. }));

    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["https://dns.example/dns-query".to_owned()];
    session.set_policy(policy);
    let verdict = session
        .resolve(&a_query("ok.example"), 0, &mut out)
        .unwrap();
    assert!(matches!(verdict, DnsVerdict::Forward));
    assert_eq!(session.forwarders(), ["https://dns.example/dns-query"]);

    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders.clear();
    session.set_policy(policy);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 0)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    assert_eq!(session.forwarders(), ["1.1.1.1"]);
    assert!(matches!(
        session
            .resolve(&a_query("ok.example"), 0, &mut out)
            .unwrap(),
        DnsVerdict::Forward
    ));
}

#[test]
fn upstream_answers_cap_ttl_strip_ech_and_skip_blocked_names() {
    let mut session = open(false);
    let mut out = [0_u8; 512];
    let answer = a_response("allowed.example", [9, 9, 9, 9], 3600);
    let len = session.take_upstream_dns(&answer, 1_000, &mut out).unwrap();
    assert!(
        out[..len]
            .windows(4)
            .any(|bytes| bytes == 30_u32.to_be_bytes())
    );
    assert_eq!(
        session.resolved_name(IpAddr::from([9, 9, 9, 9]), 1_000 + 29_000),
        Some("allowed.example")
    );
    assert!(
        session
            .resolved_name(IpAddr::from([9, 9, 9, 9]), 1_000 + 30_000)
            .is_none()
    );

    session.block_name("blocked.example");
    let mut policy = session.policy().clone();
    policy.strip_ech = true;
    session.set_policy(policy);
    let blocked = a_response("blocked.example", [8, 8, 8, 8], 60);
    session
        .take_upstream_dns(&blocked, 1_000, &mut out)
        .unwrap();
    assert!(
        session
            .resolved_name(IpAddr::from([8, 8, 8, 8]), 1_000)
            .is_none()
    );

    let https = https_answer(b"ech-secret-marker", b"alpn-keep");
    let len = session.take_upstream_dns(&https, 1_000, &mut out).unwrap();
    let text = &out[..len];
    assert!(!text.windows(17).any(|bytes| bytes == b"ech-secret-marker"));
    assert!(text.windows(9).any(|bytes| bytes == b"alpn-keep"));
}

#[test]
fn unresolved_rule_inspects_sni_and_honors_exceptions() {
    let mut session = open(false);
    session.block_name("blocked.example");
    let mut scratch = [0_u8; 2048];
    let raw = ipv4_tcp([1, 2, 3, 4], 443, &[]);
    let decision = session.on_packet(1, "app", &raw, 1, &mut scratch).unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);
    assert_eq!(session.last_bypass().unwrap().kind(), BypassKind::NoSni);

    let blocked = ipv4_tcp([1, 2, 3, 4], 443, &tls_hello("blocked.example"));
    let decision = session
        .on_packet(1, "app", &blocked, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    assert!(
        session
            .resolved_name(IpAddr::from([1, 2, 3, 4]), 1)
            .is_none()
    );

    let allowed = ipv4_tcp([1, 2, 3, 5], 443, &tls_hello("ok.example"));
    let decision = session
        .on_packet(1, "app", &allowed, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    assert_eq!(
        session.resolved_name(IpAddr::from([1, 2, 3, 5]), 1),
        Some("ok.example")
    );

    let mut policy = session.policy().clone();
    policy.unresolved = i32::from(UnresolvedAction::Block);
    policy.exceptions = vec![selector("tailscaled")];
    session.set_policy(policy);
    let other = ipv4_udp([9, 9, 9, 1], 100, b"x");
    let decision = session
        .on_packet(1, "browser", &other, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::UnresolvedDestination);
    let decision = session
        .on_packet(1, "tailscaled", &other, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);

    allow_unresolved(&mut session);
    let decision = session
        .on_packet(1, "browser", &other, 1, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, Egress::Straight { .. }));
}

#[test]
fn icmp_and_router_solicitation_drop_without_a_blocked_request() {
    let mut session = open(false);
    let mut protections = *session.protections();
    protections.require_vpn = true;
    session.set_protections(protections);
    let mut scratch = [0_u8; 256];

    let solicitation = router_solicitation();
    let decision = session
        .on_packet(0, "", &solicitation, 1, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, Egress::Drop));
    assert_eq!(decision.bypass, BypassKind::Unspecified);
    assert_eq!(session.blocked_request_count(), 0);
    assert!(session.last_bypass().is_none());

    let again = session
        .on_packet(0, "", &solicitation, 2, &mut scratch)
        .unwrap();
    assert!(matches!(again.egress, Egress::Drop));
    assert_eq!(session.blocked_request_count(), 0);

    let mut echo = vec![0_u8; 28];
    echo[0] = 0x45;
    echo[2..4].copy_from_slice(&28_u16.to_be_bytes());
    echo[8] = 64;
    echo[9] = 1;
    echo[16..20].copy_from_slice(&[8, 8, 8, 8]);
    echo[20] = 8;
    let echo = session.on_packet(0, "", &echo, 3, &mut scratch).unwrap();
    assert!(matches!(echo.egress, Egress::Drop));
    assert_eq!(session.blocked_request_count(), 0);

    let raw = ipv4_tcp([1, 2, 3, 4], 443, &[]);
    let named = session.on_packet(1, "app", &raw, 4, &mut scratch).unwrap();
    assert_eq!(named.bypass, BypassKind::NoSni);
    assert_eq!(session.blocked_request_count(), 1);
}

#[test]
fn an_echo_request_is_sealed_once_the_handshake_is_up() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 25)]);
    import(&mut session, "a", &text, 0, None);
    session.activate("a", 0, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    let from: SocketAddr = "198.51.100.9:51820".parse().unwrap();
    handshake(&mut session, &mut server, from, 5_000);
    let mut echo = vec![0_u8; 28];
    echo[0] = 0x45;
    echo[2..4].copy_from_slice(&28_u16.to_be_bytes());
    echo[8] = 64;
    echo[9] = 1;
    echo[16..20].copy_from_slice(&[140, 82, 114, 3]);
    echo[20] = 8;
    let mut scratch = [0_u8; 2048];
    let decision = session
        .on_packet(1, "ping", &echo, 6_000, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, Egress::Upstream { .. }));
    echo[20] = 3;
    let other = session
        .on_packet(1, "ping", &echo, 6_001, &mut scratch)
        .unwrap();
    assert!(matches!(other.egress, Egress::Upstream { .. }));
    let solicitation = router_solicitation();
    let dropped = session
        .on_packet(0, "", &solicitation, 6_002, &mut scratch)
        .unwrap();
    assert!(matches!(dropped.egress, Egress::Drop));
    assert_eq!(session.blocked_request_count(), 0);
}

fn router_solicitation() -> Vec<u8> {
    let mut packet = vec![0_u8; 48];
    packet[0] = 0x60;
    packet[4..6].copy_from_slice(&8_u16.to_be_bytes());
    packet[6] = 58;
    packet[7] = 255;
    packet[24] = 0xff;
    packet[25] = 0x02;
    packet[39] = 2;
    packet[40] = 133;
    packet
}

#[test]
fn quic_initial_sni_and_drop() {
    let mut session = open(false);
    session.block_name("blocked.example");
    let mut scratch = [0_u8; 2048];
    let blocked = udp_quic("blocked.example", [203, 0, 113, 50]);
    let decision = session
        .on_packet(1, "app", &blocked, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    assert!(
        session
            .resolved_name(IpAddr::from([203, 0, 113, 50]), 1)
            .is_none()
    );

    let allowed = udp_quic("ok.example", [203, 0, 113, 51]);
    let decision = session
        .on_packet(1, "app", &allowed, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    assert_eq!(
        session.resolved_name(IpAddr::from([203, 0, 113, 51]), 1),
        Some("ok.example")
    );

    let garbage = ipv4_udp([203, 0, 113, 52], 443, &[0, 1, 2, 3, 4]);
    let decision = session
        .on_packet(1, "app", &garbage, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);

    let mut policy = session.policy().clone();
    policy.quic = i32::from(QuicHandling::Drop);
    session.set_policy(policy);
    let decision = session
        .on_packet(1, "app", &allowed, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    assert_eq!(decision.bypass, BypassKind::Unspecified);
}

#[test]
fn per_app_block_is_full_vpn_only() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    session.block_uid(10);
    let packet = ipv4_udp([1, 2, 3, 9], 9, b"z");
    let mut scratch = [0_u8; 128];
    let blocked = session
        .on_packet(10, "a", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(blocked.outcome, FlowOutcome::Blocked);
    let allowed = session
        .on_packet(11, "b", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(allowed.outcome, FlowOutcome::Allowed);

    let mut policy = session.policy().clone();
    policy.mode = i32::from(NetworkMode::DnsOnly);
    session.set_policy(policy);
    let decision = session
        .on_packet(10, "a", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    let health = session.health(1);
    assert_eq!(health.running_mode(), NetworkMode::DnsOnly);
    assert_eq!(
        health.degraded_reason,
        "SNI and per-app blocking are not available"
    );
    assert!(!health.upstream_connected);
}

#[test]
fn kill_switch_drops_egress_and_still_answers_dns() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 25)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    session.block_name("blocked.example");
    let mut scratch = [0_u8; 2048];
    let data = ipv4_udp([1, 1, 1, 1], 9, b"out");
    let decision = session.on_packet(1, "app", &data, 1, &mut scratch).unwrap();
    assert_eq!(decision.bypass, BypassKind::VpnDown);
    assert_eq!(decision.egress, Egress::Drop);
    assert_eq!(
        session.health(1).degraded_reason,
        "upstream has no completed handshake"
    );

    let query = ipv4_udp([8, 8, 8, 8], 53, &a_query("blocked.example"));
    let decision = session
        .on_packet(1, "app", &query, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    let Egress::Inject { len } = decision.egress else {
        panic!("dns should be answered locally");
    };
    assert!(
        scratch[..len]
            .windows(4)
            .any(|bytes| bytes == [203, 0, 113, 10])
    );
}

#[test]
fn tunnel_dns_is_forwarded_and_its_answer_resolves_the_next_flow() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 0)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    handshake(&mut session, &mut server, from, 5_000);
    let mut scratch = [0_u8; 2048];

    let query = ipv4_udp([1, 1, 1, 1], 53, &a_query("ok.example"));
    let decision = session
        .on_packet(1, "app", &query, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    assert_eq!(decision.egress, Egress::ForwardDns);
    let (spec, _) = session.take_dns_forward().expect("forward");
    assert_eq!(spec, "udp 1.1.1.1");

    let syn = ipv4_tcp([93, 184, 216, 34], 443, &[]);
    let decision = session
        .on_packet(1, "app", &syn, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);

    let answer = a_response("ok.example", [93, 184, 216, 34], 300);
    let read = session.receive_dns(&answer, 5_000, &mut scratch).unwrap();
    assert!(read.is_some());

    let decision = session
        .on_packet(1, "app", &syn, 5_000, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, Egress::Upstream { .. }));

    let later = ipv4_tcp([93, 184, 216, 34], 80, &[]);
    let decision = session
        .on_packet(1, "app", &later, 65_000, &mut scratch)
        .unwrap();
    assert!(
        matches!(decision.egress, Egress::Upstream { .. }),
        "the answer TTL, not the 30 s policy cap, keeps the address known"
    );
}

#[test]
fn inspect_policy_tunnels_voip_udp_inside_live_wireguard_without_weakening_web_or_blocks() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 0)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    let mut scratch = [0_u8; 2048];

    // Before handshake completes, VoIP UDP is still fail-closed (VpnDown).
    let stun = ipv4_udp([157, 240, 22, 53], 3478, b"stun-bind");
    let rtp = ipv4_udp([157, 240, 22, 54], 50_000, b"srtp-audio");
    let down = session
        .on_packet(1, "com.whatsapp", &stun, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(down.egress, Egress::Drop);
    assert_eq!(down.bypass, BypassKind::VpnDown);

    // Bring WireGuard up.
    let mut server = server_for(CLIENT, SERVER);
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    handshake(&mut session, &mut server, from, 5_000);

    // Unresolved STUN (3478) and ephemeral SRTP UDP are encapsulated in WireGuard.
    let decision = session
        .on_packet(1, "com.whatsapp", &stun, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    assert!(matches!(decision.egress, Egress::Upstream { .. }));

    let decision = session
        .on_packet(1, "com.whatsapp", &rtp, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    assert!(matches!(decision.egress, Egress::Upstream { .. }));

    // Unresolved QUIC (UDP/443), DoQ (UDP/853), and TCP/443 without SNI stay blocked.
    let raw_quic = ipv4_udp([203, 0, 113, 52], 443, &[0, 1, 2, 3, 4]);
    let decision = session
        .on_packet(1, "com.whatsapp", &raw_quic, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);
    assert_eq!(decision.egress, Egress::Drop);

    let raw_doq = ipv4_udp([1, 1, 1, 1], 853, b"doq");
    let decision = session
        .on_packet(1, "com.whatsapp", &raw_doq, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);
    assert_eq!(decision.egress, Egress::Drop);

    let raw_tcp = ipv4_tcp([203, 0, 113, 52], 443, &[]);
    let decision = session
        .on_packet(1, "com.whatsapp", &raw_tcp, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);
    assert_eq!(decision.egress, Egress::Drop);

    // Blocked UIDs still cannot send VoIP UDP.
    session.block_uid(2);
    let blocked = session
        .on_packet(2, "com.blocked", &stun, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(blocked.outcome, FlowOutcome::Blocked);
    assert_eq!(blocked.egress, Egress::Drop);

    // Explicit UnresolvedAction::Block still blocks unresolved UDP.
    let mut policy = session.policy().clone();
    policy.unresolved = i32::from(UnresolvedAction::Block);
    session.set_policy(policy);
    let decision = session
        .on_packet(1, "com.whatsapp", &rtp, 5_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::UnresolvedDestination);
    assert_eq!(decision.egress, Egress::Drop);
}

#[test]
fn handshake_roam_stats_keepalive_and_peer_rotation() {
    let mut session = open(false);
    let text = wg_text(
        CLIENT,
        &[
            (public_of(SERVER), "192.0.2.1:51820", 25),
            (public_of(OTHER), "192.0.2.2:51820", 25),
        ],
    );
    import(&mut session, "a", &text, 0, None);
    session.block_name("stay.example");
    session.activate("a", 0, None).unwrap();
    assert!(session.name_blocked("stay.example"));
    assert_eq!(session.next_wakeup_unix_ms(0), Some(0));
    let mut scratch = [0_u8; 2048];
    assert!(matches!(
        session.poll(0, &mut scratch).unwrap(),
        PollSend::Datagram { .. }
    ));
    assert!(matches!(
        session.poll(0, &mut scratch).unwrap(),
        PollSend::Idle
    ));
    assert_eq!(session.next_wakeup_unix_ms(0), Some(5_000));

    let mut server = server_for(CLIENT, SERVER);
    let from: SocketAddr = "198.51.100.9:51820".parse().unwrap();
    handshake(&mut session, &mut server, from, 5_000);
    let health = session.health(5_000);
    assert!(health.upstream_connected);
    assert_eq!(health.running_mode(), NetworkMode::FullVpn);
    assert_eq!(health.degraded_reason, "");
    assert_eq!(health.last_handshake_unix_ms, 5_000);
    assert_eq!(session.peer_stats()[0].endpoint, "198.51.100.9:51820");
    assert_eq!(session.peer_stats()[0].last_handshake_unix_ms, 5_000);
    assert_eq!(session.next_wakeup_unix_ms(5_000), Some(30_000));

    allow_unresolved(&mut session);
    assert!(session.name_blocked("stay.example"));
    let packet = ipv4_udp([9, 9, 9, 9], 9, &[1, 2, 3, 4]);
    let before = session.peer_stats()[0].tx_bytes;
    let decision = session
        .on_packet(4, "app", &packet, 6_000, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, Egress::Upstream { .. }));
    assert!(session.peer_stats()[0].tx_bytes >= before + u64::try_from(packet.len()).unwrap());
    assert!(matches!(
        session.poll(31_000, &mut scratch).unwrap(),
        PollSend::Datagram { .. }
    ));

    session.poll(5_000 + 180_001, &mut scratch).unwrap();
    assert_eq!(session.active_peer_index(), Some(1));
    assert!(!session.health(5_000 + 180_001).upstream_connected);
    let remembered = a_response("kept.example", [7, 7, 7, 7], 30);
    let mut dns = [0_u8; 512];
    session
        .take_upstream_dns(&remembered, 1_000, &mut dns)
        .unwrap();
    session.activate("a", 2_000, None).unwrap();
    assert_eq!(
        session.resolved_name(IpAddr::from([7, 7, 7, 7]), 2_000),
        Some("kept.example")
    );
    assert!(session.name_blocked("stay.example"));
}

fn https_answer(ech: &[u8], alpn: &[u8]) -> Vec<u8> {
    let mut msg = a_query("example.com");
    msg[2] = 0x81;
    msg[3] = 0x80;
    msg[7] = 1;
    msg.extend_from_slice(&[0xc0, 0x0c]);
    msg.extend_from_slice(&65_u16.to_be_bytes());
    msg.extend_from_slice(&1_u16.to_be_bytes());
    msg.extend_from_slice(&3_600_u32.to_be_bytes());
    let mut rdata = Vec::new();
    rdata.extend_from_slice(&1_u16.to_be_bytes());
    rdata.push(0);
    rdata.extend_from_slice(&5_u16.to_be_bytes());
    rdata.extend_from_slice(&u16::try_from(ech.len()).unwrap().to_be_bytes());
    rdata.extend_from_slice(ech);
    rdata.extend_from_slice(&1_u16.to_be_bytes());
    rdata.extend_from_slice(&u16::try_from(alpn.len()).unwrap().to_be_bytes());
    rdata.extend_from_slice(alpn);
    msg.extend_from_slice(&u16::try_from(rdata.len()).unwrap().to_be_bytes());
    msg.extend_from_slice(&rdata);
    msg
}

#[test]
fn a_sunk_uid_answers_every_dns_name_and_another_uid_does_not() {
    let mut session = open(false);
    session.set_dns_sink_uids(&[42]);
    let mut scratch = [0_u8; 2048];
    let query = ipv4_udp([8, 8, 8, 8], 53, &a_query("anywhere.example"));
    let sunk = session
        .on_packet(42, "com.example.cromite", &query, 1, &mut scratch)
        .unwrap();
    assert_eq!(sunk.outcome, FlowOutcome::Blocked);
    let Egress::Inject { len } = sunk.egress else {
        panic!("sunk uid should be answered locally");
    };
    assert!(
        scratch[..len]
            .windows(4)
            .any(|bytes| bytes == [203, 0, 113, 10])
    );
    assert_eq!(session.last_dns(), Some((42, "anywhere.example")));
    let logged = session.blocked_requests();
    assert_eq!(logged.entries.len(), 1);
    assert_eq!(logged.entries[0].reason, "Unsupported browser");
    assert_eq!(logged.entries[0].host, "anywhere.example");

    let other = session
        .on_packet(7, "com.notes", &query, 1, &mut scratch)
        .unwrap();
    assert_eq!(other.outcome, FlowOutcome::Allowed);
    assert_eq!(session.last_dns(), Some((7, "anywhere.example")));
}

#[test]
fn namida_companion_hosts_forward_when_dns_is_unattributed_and_other_apps_stay_blocked() {
    let mut session = open(false);
    // Match the whole-site rule expanded by lockin-ffi: playback is blocked
    // by its media host, not by a different site's cached address.
    session.replace_rule_names(
        &[
            "youtube.com".to_owned(),
            "googlevideo.com".to_owned(),
            "ads.example".to_owned(),
        ],
        &[],
    );
    session.set_app_host_allow(
        "com.msob7y.namida",
        &["youtube.com".to_owned(), "googlevideo.com".to_owned()],
    );
    session.set_dns_sink_uids(&[10_357, 1051]);
    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["https://dns.example/dns-query".to_owned()];
    session.set_policy(policy);

    let mut scratch = [0_u8; 2048];
    let youtube = ipv4_udp([8, 8, 8, 8], 53, &a_query("www.youtube.com"));
    let namida = session
        .on_packet(10_357, "com.msob7y.namida", &youtube, 1, &mut scratch)
        .unwrap();
    assert_ne!(namida.outcome, FlowOutcome::Blocked);

    // Full VPN forwards companion-covered DNS even for other apps so shared OS
    // DNS caches (Android netd) are never poisoned with the sinkhole IP for Namida;
    // TCP and QUIC connections from those other apps stay blocked below.
    let chrome = session
        .on_packet(200, "com.android.chrome", &youtube, 1, &mut scratch)
        .unwrap();
    assert_ne!(chrome.outcome, FlowOutcome::Blocked);

    let unattributed = session
        .on_packet(1051, "", &youtube, 2, &mut scratch)
        .unwrap();
    assert_ne!(unattributed.outcome, FlowOutcome::Blocked);

    let ads = ipv4_udp([8, 8, 8, 8], 53, &a_query("ads.example"));
    let ads_decision = session.on_packet(1051, "", &ads, 2, &mut scratch).unwrap();
    assert_eq!(ads_decision.outcome, FlowOutcome::Blocked);

    let mut reply = [0_u8; 2048];
    let written = session
        .receive_dns(
            &a_response("www.youtube.com", [142, 250, 1, 2], 30),
            2,
            &mut reply,
        )
        .unwrap();
    assert!(written.is_some());
    assert_eq!(
        session.resolved_name(IpAddr::from([142, 250, 1, 2]), 2),
        Some("www.youtube.com")
    );

    // DNS sink uids are also packet-blocked. The lookup already ran; the connection is not.
    session.set_dns_sink_uids(&[]);
    let tcp = ipv4_tcp([142, 250, 1, 2], 443, b"");
    let chrome_tcp = session
        .on_packet(200, "com.android.chrome", &tcp, 3, &mut scratch)
        .unwrap();
    assert_eq!(chrome_tcp.outcome, FlowOutcome::Blocked);
    assert_ne!(chrome_tcp.bypass, BypassKind::NoSni);

    let namida_tcp = session
        .on_packet(10_357, "com.msob7y.namida", &tcp, 3, &mut scratch)
        .unwrap();
    assert_eq!(namida_tcp.outcome, FlowOutcome::Allowed);

    // Playback is QUIC to the address the system resolver learned. Namida passes.
    // Chrome and a packet with no app id stay blocked, so the open DNS answer is not a bypass.
    let playback = super::support::udp_quic("rr1.googlevideo.com", [142, 250, 1, 2]);
    let namida_quic = session
        .on_packet(10_357, "com.msob7y.namida", &playback, 3, &mut scratch)
        .unwrap();
    assert_eq!(namida_quic.outcome, FlowOutcome::Allowed);
    let chrome_quic = session
        .on_packet(200, "com.android.chrome", &playback, 3, &mut scratch)
        .unwrap();
    assert_eq!(chrome_quic.outcome, FlowOutcome::Blocked);
    let unnamed_quic = session
        .on_packet(1051, "", &playback, 3, &mut scratch)
        .unwrap();
    assert_eq!(unnamed_quic.outcome, FlowOutcome::Blocked);

    session.block_name("youtube.com");
    let manual = session
        .on_packet(10_357, "com.msob7y.namida", &youtube, 4, &mut scratch)
        .unwrap();
    assert_eq!(manual.outcome, FlowOutcome::Blocked);
    let manual_chrome = session
        .on_packet(200, "com.android.chrome", &youtube, 4, &mut scratch)
        .unwrap();
    assert_eq!(manual_chrome.outcome, FlowOutcome::Blocked);
}

#[test]
fn dns_only_mode_blocks_non_companion_dns_with_zero_ttl() {
    let mut session = open(false);
    session.replace_rule_names(&["youtube.com".to_owned(), "ads.example".to_owned()], &[]);
    session.set_app_host_allow("com.msob7y.namida", &["youtube.com".to_owned()]);
    let mut policy = session.policy().clone();
    policy.mode = i32::from(NetworkMode::DnsOnly);
    policy.resolver.as_mut().unwrap().forwarders = vec!["https://dns.example/dns-query".to_owned()];
    session.set_policy(policy);

    let mut scratch = [0_u8; 2048];
    let youtube = ipv4_udp([8, 8, 8, 8], 53, &a_query("www.youtube.com"));

    // Namida and unattributed system resolver still forward in DNS-only mode.
    let namida = session
        .on_packet(10_357, "com.msob7y.namida", &youtube, 1, &mut scratch)
        .unwrap();
    assert_ne!(namida.outcome, FlowOutcome::Blocked);

    // Chrome is sinkholed in DNS-only mode, with TTL 0 so netd will not cache
    // the sinkhole IP and poison Namida.
    let chrome = session
        .on_packet(200, "com.android.chrome", &youtube, 2, &mut scratch)
        .unwrap();
    assert_eq!(chrome.outcome, FlowOutcome::Blocked);
    let Egress::Inject { len } = chrome.egress else {
        panic!("expected local DNS reply in DNS-only mode");
    };
    let dns_reply = &scratch[28..len];
    let ttl_offset = dns_reply.len() - 10;
    let ttl = u32::from_be_bytes(dns_reply[ttl_offset..ttl_offset + 4].try_into().unwrap());
    assert_eq!(ttl, 0, "companion-covered sinkhole answer must use TTL 0");

    // Non-companion blocked hosts keep their normal sinkhole TTL.
    let ads = ipv4_udp([8, 8, 8, 8], 53, &a_query("ads.example"));
    let chrome_ads = session
        .on_packet(200, "com.android.chrome", &ads, 3, &mut scratch)
        .unwrap();
    assert_eq!(chrome_ads.outcome, FlowOutcome::Blocked);
    let Egress::Inject { len } = chrome_ads.egress else {
        panic!("expected local DNS reply for ads.example");
    };
    let ads_reply = &scratch[28..len];
    let ads_ttl_offset = ads_reply.len() - 10;
    let ads_ttl = u32::from_be_bytes(
        ads_reply[ads_ttl_offset..ads_ttl_offset + 4]
            .try_into()
            .unwrap(),
    );
    assert_eq!(ads_ttl, 30);
}

#[test]
fn own_uid_dns_forwarder_bypasses_privacy_and_unresolved_gates_while_other_uids_stay_blocked() {
    let mut session = open(false);
    session.set_own_uid(10_250);
    let mut protections = *session.protections();
    protections.require_vpn = true;
    session.set_protections(protections);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 25)]);
    import(&mut session, "a", &text, 100, None);
    session.activate("a", 100, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake(
        &mut session,
        &mut server,
        "192.0.2.1:51820".parse().unwrap(),
        100,
    );

    let mut policy = session.policy().clone();
    policy.resolver = Some(lockin_proto::network::v1::ResolverPolicy {
        sinkhole_address: "203.0.113.10".to_owned(),
        max_ttl_seconds: 30,
        forwarders: vec!["https://dns.adguard-dns.com/dns-query".to_owned()],
    });
    session.set_policy(policy);

    let mut scratch = [0_u8; 2048];
    // Lock-In's own UID connecting to pinned DoH primary, secondary, or cross-provider failover
    // (1.1.1.1:443) must be allowed even without a prior DNS lookup or SNI, and even under
    // require_vpn privacy enforcement (which blocks public DoH IPs like 1.1.1.1 for other apps).
    for dst in [[94, 140, 14, 14], [94, 140, 15, 15], [1, 1, 1, 1]] {
        let mut syn = ipv4_tcp(dst, 443, &[]);
        syn[33] = 0x02; // TCP SYN
        let own = session
            .on_packet(
                10_250,
                "chrisalexanderpop.lockin.app",
                &syn,
                200,
                &mut scratch,
            )
            .unwrap();
        assert_eq!(
            own.outcome,
            FlowOutcome::Allowed,
            "own UID DoH to {dst:?}:443 must pass"
        );

        // A third-party UID connecting to 1.1.1.1:443 or 94.140.14.14:443 must still be blocked!
        let other = session
            .on_packet(10_999, "com.other.app", &syn, 200, &mut scratch)
            .unwrap();
        assert_ne!(
            other.outcome,
            FlowOutcome::Allowed,
            "third-party UID DoH to {dst:?}:443 must remain blocked"
        );
    }

    // DoT (port 853) is also exempt for own UID when DoT pin is active, and blocked for others.
    let mut dot_policy = session.policy().clone();
    dot_policy.resolver.as_mut().unwrap().forwarders = vec!["tls://dns.adguard-dns.com".to_owned()];
    session.set_policy(dot_policy);
    let mut dot_syn = ipv4_tcp([94, 140, 14, 14], 853, &[]);
    dot_syn[33] = 0x02;
    let own_dot = session
        .on_packet(
            10_250,
            "chrisalexanderpop.lockin.app",
            &dot_syn,
            200,
            &mut scratch,
        )
        .unwrap();
    assert_eq!(own_dot.outcome, FlowOutcome::Allowed);
    let other_dot = session
        .on_packet(10_999, "com.other.app", &dot_syn, 200, &mut scratch)
        .unwrap();
    assert_ne!(other_dot.outcome, FlowOutcome::Allowed);
}

#[test]
fn established_tcp_flow_survives_short_dns_ttl_while_new_syn_and_policy_change_recheck() {
    let mut session = open(false);
    // Remember example.com -> 93.184.216.34 with a 10-second TTL.
    let answer = a_response("example.com", [93, 184, 216, 34], 10);
    let mut out = [0_u8; 512];
    session.take_upstream_dns(&answer, 1_000, &mut out).unwrap();

    let mut scratch = [0_u8; 2048];
    // 1. Initial SYN at t=2_000 is allowed (DNS cache valid) and records the flow.
    let mut syn = ipv4_tcp([93, 184, 216, 34], 443, &[]);
    syn[33] = 0x02; // SYN
    let first = session
        .on_packet(42, "com.browser", &syn, 2_000, &mut scratch)
        .unwrap();
    assert_eq!(first.outcome, FlowOutcome::Allowed);

    // 2. After DNS TTL expires (t=20_000 > 11_000), established ACK/data on the SAME 5-tuple
    // still passes instead of being dropped mid-stream as BypassKind::NoSni.
    let mut ack_data = ipv4_tcp([93, 184, 216, 34], 443, b"encrypted-tls-record");
    ack_data[33] = 0x18; // PSH|ACK
    let mid_stream = session
        .on_packet(42, "com.browser", &ack_data, 20_000, &mut scratch)
        .unwrap();
    assert_eq!(mid_stream.outcome, FlowOutcome::Allowed);

    // 3. A NEW TCP SYN on a fresh source port after TTL expiry is still inspected / blocked.
    let mut fresh_syn = ipv4_tcp([93, 184, 216, 34], 443, &[]);
    fresh_syn[20..22].copy_from_slice(&40_001_u16.to_be_bytes());
    fresh_syn[33] = 0x02; // SYN
    let new_conn = session
        .on_packet(42, "com.browser", &fresh_syn, 20_000, &mut scratch)
        .unwrap();
    assert_eq!(new_conn.outcome, FlowOutcome::BypassBlocked);
    assert_eq!(new_conn.bypass, BypassKind::NoSni);

    // 4. A policy update invalidates previously allowed flows immediately.
    let policy = session.policy().clone();
    session.set_policy(policy);
    let after_policy = session
        .on_packet(42, "com.browser", &ack_data, 21_000, &mut scratch)
        .unwrap();
    assert_eq!(after_policy.outcome, FlowOutcome::BypassBlocked);
}

#[test]
fn cname_tunnel_dns_remembers_question_name_with_floor_and_rejects_blocked_target() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 25)]);
    import(&mut session, "a", &text, 1_000, None);
    session.activate("a", 1_000, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    // Complete full two-way WireGuard handshake including client's confirming keepalive
    // so server.encapsulate() can encrypt server->client data packets immediately.
    let mut hs_scratch = [0_u8; 2048];
    let PollSend::Datagram { len, .. } = session.poll(1_000, &mut hs_scratch).unwrap() else {
        panic!("expected handshake initiation");
    };
    let init = hs_scratch[..len].to_vec();
    let mut srv_buf = [0_u8; 2048];
    let resp = match server.decapsulate(None, &init, &mut srv_buf) {
        boringtun::noise::TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("server did not answer handshake: {other:?}"),
    };
    if let crate::UpstreamRead::ToPeer { len, .. } = session
        .receive_upstream(from, &resp, 1_000, &mut hs_scratch)
        .unwrap()
    {
        let _ = server.decapsulate(None, &hs_scratch[..len], &mut srv_buf);
    }

    // Build a DNS response: www.shop.example -> CNAME -> cdn.edge.example -> A 198.51.100.77 (TTL 5s)
    let cname_a = cname_then_a_response(
        "www.shop.example",
        "cdn.edge.example",
        [198, 51, 100, 77],
        5,
    );
    let mut out = [0_u8; 512];
    let len = session
        .take_upstream_dns(&cname_a, 1_000, &mut out)
        .unwrap();
    assert!(len > 0);
    // Question name is remembered even when the A record owner is the CNAME target.
    assert_eq!(
        session.resolved_name(IpAddr::from([198, 51, 100, 77]), 2_000),
        Some("www.shop.example")
    );

    // Now block the CNAME target and verify the A record is NOT remembered for either name.
    session.block_name("bad-cdn.example");
    let blocked_cname = cname_then_a_response(
        "innocent.example",
        "bad-cdn.example",
        [198, 51, 100, 88],
        60,
    );
    let mut scratch = [0_u8; 2048];
    // Feed through tunnel DNS rewrite path by simulating a WireGuard-encrypted DNS reply.
    let udp_reply = ipv4_udp([10, 0, 0, 2], 40_000, &blocked_cname);
    let mut reply_from_dns = udp_reply;
    reply_from_dns[12..16].copy_from_slice(&[1, 1, 1, 1]);
    reply_from_dns[20..22].copy_from_slice(&53_u16.to_be_bytes());
    reply_from_dns[22..24].copy_from_slice(&40_000_u16.to_be_bytes());
    let mut sealed = [0_u8; 2048];
    let sealed_len = match server.encapsulate(&reply_from_dns, &mut sealed) {
        boringtun::noise::TunnResult::WriteToNetwork(bytes) => bytes.len(),
        other => panic!("encapsulate failed: {other:?}"),
    };
    let read = session
        .receive_upstream(from, &sealed[..sealed_len], 2_000, &mut scratch)
        .unwrap();
    assert!(matches!(read, crate::UpstreamRead::ToTun { .. }));
    assert!(
        session
            .resolved_name(IpAddr::from([198, 51, 100, 88]), 2_000)
            .is_none(),
        "blocked CNAME target must prevent remembering the resolved IP"
    );
}

#[test]
fn profile_dns_uses_udp_inside_a_live_tunnel() {
    let mut session = open(false);
    // Surfshark-style profile with an unpinned provider DNS IP (162.252.172.57).
    let text = format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.14.0.2/16\nDNS = 162.252.172.57\n\n[Peer]\nPublicKey = {}\nEndpoint = 192.0.2.1:51820\nAllowedIPs = 0.0.0.0/0\n",
        super::support::b64(&CLIENT),
        super::support::b64(&public_of(SERVER)),
    );
    import(&mut session, "surfshark", &text, 1_000, None);
    session.activate("surfshark", 1_000, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    // Complete full two-way WireGuard handshake including client's confirming keepalive
    // so server.encapsulate() can encrypt server->client data packets immediately.
    let mut hs_scratch = [0_u8; 2048];
    let PollSend::Datagram { len, .. } = session.poll(1_000, &mut hs_scratch).unwrap() else {
        panic!("expected handshake initiation");
    };
    let init = hs_scratch[..len].to_vec();
    let mut srv_buf = [0_u8; 2048];
    let resp = match server.decapsulate(None, &init, &mut srv_buf) {
        boringtun::noise::TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("server did not answer handshake: {other:?}"),
    };
    if let crate::UpstreamRead::ToPeer { len, .. } = session
        .receive_upstream(from, &resp, 1_000, &mut hs_scratch)
        .unwrap()
    {
        let _ = server.decapsulate(None, &hs_scratch[..len], &mut srv_buf);
    }

    let mut scratch = [0_u8; 2048];
    let query = ipv4_udp([162, 252, 172, 57], 53, &a_query("example.com"));
    let decision = session
        .on_packet(42, "com.browser", &query, 2_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    assert_eq!(
        decision.egress,
        Egress::ForwardDns,
        "profile DNS should be forwarded inside the tunnel, got {:?}",
        decision.egress
    );
    let (forwarder, _query_bytes) = session.take_dns_forward().expect("pending dns forward");
    assert_eq!(
        forwarder, "udp 162.252.172.57",
        "Surfshark DNS must stay on UDP/53 inside the tunnel, got {forwarder}"
    );

    session.set_own_uid(10_250);
    let own = ipv4_udp([162, 252, 172, 57], 53, &a_query("example.com"));
    let sealed = session
        .on_packet(
            10_250,
            "chrisalexanderpop.lockin.app",
            &own,
            2_000,
            &mut scratch,
        )
        .unwrap();
    assert_eq!(sealed.outcome, FlowOutcome::Allowed);
    assert!(
        matches!(sealed.egress, Egress::Upstream { .. }),
        "Lock-In's own query to the profile resolver must be sealed, got {:?}",
        sealed.egress
    );
    assert_eq!(
        session.dns_probe_spec(2_000).as_deref(),
        Some("udp 162.252.172.57")
    );
}

#[test]
fn established_quic_flow_survives_short_dns_ttl_while_new_long_header_and_policy_change_recheck() {
    let mut session = open(false);
    let answer = a_response("rr1.googlevideo.com", [142, 250, 139, 91], 10);
    let mut out = [0_u8; 512];
    session.take_upstream_dns(&answer, 1_000, &mut out).unwrap();

    let mut scratch = [0_u8; 2048];
    // 1. Initial QUIC packet on (src_port=40000 -> dst_port=443) is allowed while DNS is cached.
    let initial = super::support::udp_quic("rr1.googlevideo.com", [142, 250, 139, 91]);
    let first = session
        .on_packet(
            42,
            "com.google.android.youtube",
            &initial,
            2_000,
            &mut scratch,
        )
        .unwrap();
    assert_eq!(first.outcome, FlowOutcome::Allowed);

    // 2. After DNS TTL expires (t=20_000 > 11_000), 1-RTT short-header data (bit 7 = 0)
    // on the SAME 5-tuple stays allowed instead of dropping mid-video as NoSni.
    let short_hdr = ipv4_udp([142, 250, 139, 91], 443, &[0x43, 0x01, 0x02, 0x03, 0x04]);
    let mid_stream = session
        .on_packet(
            42,
            "com.google.android.youtube",
            &short_hdr,
            20_000,
            &mut scratch,
        )
        .unwrap();
    assert_eq!(mid_stream.outcome, FlowOutcome::Allowed);

    // 3. A NEW QUIC flow (different source port) without SNI is still blocked as NoSni.
    let mut fresh_short = ipv4_udp([142, 250, 139, 91], 443, &[0x43, 0x01, 0x02, 0x03, 0x04]);
    fresh_short[20..22].copy_from_slice(&40_001_u16.to_be_bytes());
    let new_flow = session
        .on_packet(
            42,
            "com.google.android.youtube",
            &fresh_short,
            20_000,
            &mut scratch,
        )
        .unwrap();
    assert_eq!(new_flow.outcome, FlowOutcome::BypassBlocked);
    assert_eq!(new_flow.bypass, BypassKind::NoSni);

    // 4. A policy update invalidates the active QUIC flow immediately.
    let policy = session.policy().clone();
    session.set_policy(policy);
    let after_policy = session
        .on_packet(
            42,
            "com.google.android.youtube",
            &short_hdr,
            21_000,
            &mut scratch,
        )
        .unwrap();
    assert_eq!(after_policy.outcome, FlowOutcome::BypassBlocked);
}

fn cname_then_a_response(qname: &str, cname: &str, ip: [u8; 4], ttl: u32) -> Vec<u8> {
    let mut msg = a_query(qname);
    msg[2] = 0x81;
    msg[3] = 0x80;
    msg[7] = 2; // ANCOUNT = 2
    // RR1: qname -> CNAME cname
    msg.extend_from_slice(&[0xc0, 0x0c, 0x00, 0x05, 0x00, 0x01]);
    msg.extend_from_slice(&ttl.to_be_bytes());
    let mut cname_wire = Vec::new();
    for label in cname.split('.') {
        cname_wire.push(u8::try_from(label.len()).unwrap());
        cname_wire.extend_from_slice(label.as_bytes());
    }
    cname_wire.push(0);
    msg.extend_from_slice(&u16::try_from(cname_wire.len()).unwrap().to_be_bytes());
    let cname_offset = msg.len();
    msg.extend_from_slice(&cname_wire);
    // RR2: cname -> A ip (using pointer to cname_wire)
    let ptr = 0xc000_u16 | u16::try_from(cname_offset).unwrap();
    msg.extend_from_slice(&ptr.to_be_bytes());
    msg.extend_from_slice(&[0x00, 0x01, 0x00, 0x01]);
    msg.extend_from_slice(&ttl.to_be_bytes());
    msg.extend_from_slice(&4_u16.to_be_bytes());
    msg.extend_from_slice(&ip);
    msg
}

#[test]
fn ipv6_packet_on_ipv4_only_wireguard_does_not_emit_route_failed() {
    let mut session = open(false);
    let text = format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.14.0.2/16\nDNS = 162.252.172.57, 162.252.172.58\n\n[Peer]\nPublicKey = {}\nEndpoint = 192.0.2.1:51820\nAllowedIPs = 0.0.0.0/0\n",
        super::support::b64(&CLIENT),
        super::support::b64(&public_of(SERVER)),
    );
    import(&mut session, "wg-v4", &text, 1_000, None);
    session.activate("wg-v4", 1_000, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut hs_scratch = [0_u8; 2048];
    let PollSend::Datagram { len, .. } = session.poll(1_000, &mut hs_scratch).unwrap() else {
        panic!("expected handshake initiation");
    };
    let init = hs_scratch[..len].to_vec();
    let mut srv_buf = [0_u8; 2048];
    let resp = match server.decapsulate(None, &init, &mut srv_buf) {
        boringtun::noise::TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("server did not answer handshake: {other:?}"),
    };
    if let crate::UpstreamRead::ToPeer { len, .. } = session
        .receive_upstream(from, &resp, 1_000, &mut hs_scratch)
        .unwrap()
    {
        let _ = server.decapsulate(None, &hs_scratch[..len], &mut srv_buf);
    }
    let _ = session.take_facts(1_000);

    // Build minimal valid 40-byte IPv6 TCP packet to 2001:db8::1:443 (outside 0.0.0.0/0).
    let mut ipv6 = vec![0_u8; 60];
    ipv6[0] = 0x60;
    ipv6[4..6].copy_from_slice(&20_u16.to_be_bytes());
    ipv6[6] = 6; // TCP
    ipv6[7] = 64;
    ipv6[8..24].copy_from_slice(&[0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);
    ipv6[24..40].copy_from_slice(&[0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    ipv6[40..42].copy_from_slice(&40000_u16.to_be_bytes());
    ipv6[42..44].copy_from_slice(&443_u16.to_be_bytes());
    let mut scratch = [0_u8; 2048];
    let decision = session
        .on_packet(42, "com.browser", &ipv6, 2_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.egress, Egress::Drop);
    let facts = session.take_facts(2_000);
    assert!(
        !facts.iter().any(|f| f == "route_failed"),
        "uncovered IPv6 packet must not emit route_failed, got {facts:?}"
    );
    assert_eq!(
        session.dns_probe_spec(2_000).as_deref(),
        Some("udp 162.252.172.57 162.252.172.58")
    );
}

#[test]
fn browser_vpn_proxy_is_dropped_only_when_the_setting_is_on() {
    let mut session = open(false);
    let mut scratch = [0_u8; 2048];
    let hello = ipv4_tcp([1, 2, 3, 4], 443, &tls_hello("us-hou.prod.surfshark.com"));

    let allowed = session
        .on_packet(1, "zen-bin", &hello, 1, &mut scratch)
        .unwrap();
    assert_eq!(allowed.outcome, FlowOutcome::Allowed);

    let mut protections = *session.protections();
    protections.block_browser_vpn_extensions = true;
    session.set_protections(protections);

    let blocked = session
        .on_packet(1, "zen-bin", &hello, 2, &mut scratch)
        .unwrap();
    assert_eq!(blocked.outcome, FlowOutcome::Blocked);
    assert_eq!(blocked.bypass, BypassKind::BrowserVpn);

    let other_app = session
        .on_packet(2, "curl", &hello, 3, &mut scratch)
        .unwrap();
    assert_eq!(other_app.outcome, FlowOutcome::Allowed);

    let lockin_socket = session
        .on_packet(3, "lockind", &hello, 4, &mut scratch)
        .unwrap();
    assert_eq!(lockin_socket.outcome, FlowOutcome::Allowed);

    let ordinary = ipv4_tcp([1, 2, 3, 5], 443, &tls_hello("example.com"));
    let site = session
        .on_packet(1, "zen-bin", &ordinary, 5, &mut scratch)
        .unwrap();
    assert_eq!(site.outcome, FlowOutcome::Allowed);
}
