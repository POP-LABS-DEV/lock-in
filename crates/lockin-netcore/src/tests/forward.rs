use lockin_proto::commitment::v1::NetworkProtections;
use lockin_proto::network::v1::{
    ConnectProfile, DesiredSwitch, EgressIntent, LocalDirect, NetworkCommand, NetworkCommandStatus,
    NetworkConfig, NetworkRuntimeState, ObservedEgress, OperationPhase, ProfileSelection,
    RouteUsability, SetNetworking, WireGuardProfile, network_command, profile_selection,
};

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use super::support::{a_query, allow_unresolved, device_key, ipv4_tcp, ipv4_udp, open};
use crate::coord::encode_net_desire;
use crate::forward::admit;
use crate::{
    CapturePlatform, CaptureStart, Coordinator, DnsVerdict, Egress, Forwarded, Forwarder,
    HopProtocol, HopStart, LOCAL_DIRECT_DOH, Outbound, PlatformFact, SavedDesire, Session,
    SessionConfig, decode_net_desire, full_vpn_policy,
};

fn direct_state() -> NetworkRuntimeState {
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

fn failed_privacy() -> NetworkRuntimeState {
    NetworkRuntimeState {
        egress: i32::from(ObservedEgress::PrivacyHop),
        operation_phase: i32::from(OperationPhase::Reconnecting),
        route_usability: i32::from(RouteUsability::Failed),
        intent: Some(NetworkConfig {
            networking: i32::from(DesiredSwitch::Enabled),
            egress: i32::from(EgressIntent::Block),
            selected_profile: Some(ProfileSelection {
                target: Some(profile_selection::Target::Wireguard(WireGuardProfile {
                    tunnel_id: "wg-1".to_owned(),
                })),
            }),
            ..NetworkConfig::default()
        }),
        ..NetworkRuntimeState::default()
    }
}

fn decide(state: &NetworkRuntimeState, packet: &[u8]) -> Egress {
    let mut session = open(false);
    allow_unresolved(&mut session);
    session.note_runtime(state);
    let mut scratch = [0_u8; 2048];
    session
        .on_packet(1, "app", packet, 1, &mut scratch)
        .unwrap()
        .egress
}

#[test]
fn local_direct_with_no_forwarder_uses_the_shipped_resolver() {
    let mut session = open(false);
    session.note_runtime(&direct_state());
    let query = ipv4_udp([8, 8, 8, 8], 53, &a_query("ok.example"));
    let mut scratch = [0_u8; 2048];
    let decision = session
        .on_packet(1, "app", &query, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.egress, Egress::DirectDns);
    let (spec, bytes) = session.take_dns_forward().expect("shipped resolver");
    assert_eq!(spec, "doh 94.140.14.14 dns.adguard-dns.com /dns-query");
    assert_eq!(bytes, a_query("ok.example"));
}

#[test]
fn local_direct_forwards_udp_and_a_failed_privacy_route_does_not() {
    let packet = ipv4_udp([93, 184, 216, 34], 80, b"ok");
    assert!(matches!(
        decide(&direct_state(), &packet),
        Egress::Relay { .. }
    ));

    let failed = decide(&failed_privacy(), &packet);
    assert_eq!(failed, Egress::Drop);
    assert!(!matches!(failed, Egress::Relay { .. }));

    let mut lied = failed_privacy();
    lied.egress = i32::from(ObservedEgress::LocalDirect);
    assert_eq!(decide(&lied, &packet), Egress::Drop);

    let mut connecting = direct_state();
    connecting.operation_phase = i32::from(OperationPhase::Connecting);
    assert_eq!(decide(&connecting, &packet), Egress::Drop);
}

#[test]
fn require_vpn_local_direct_tcp_is_relay() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    let mut protections = *session.protections();
    protections.require_vpn = true;
    session.set_protections(protections);
    session.note_runtime(&direct_state());
    let packet = ipv4_tcp([93, 184, 216, 34], 80, b"ok");
    let mut scratch = [0_u8; 2048];
    let decision = session
        .on_packet(1, "app", &packet, 1, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, Egress::Relay { .. }));
}

#[test]
fn fresh_local_enable_admits_and_pins_the_resolver() {
    let udp = ipv4_udp([93, 184, 216, 34], 80, b"ok");
    let tcp = ipv4_tcp([93, 184, 216, 34], 80, b"ok");

    let mut coord = Coordinator::new(1, UpCapture, QuietHop);
    let enabled = coord.command(set_enabled("enable", 0), 1, 1);
    assert_eq!(command_status(&enabled), NetworkCommandStatus::Applied);
    assert_eq!(intent_of(coord.state()), EgressIntent::LocalDirect);
    assert_eq!(observed_of(coord.state()), ObservedEgress::LocalDirect);
    assert!(admit(coord.state()));

    let mut session = shipped_session();
    assert_eq!(session.forwarders().len(), 1);
    assert_eq!(session.forwarders()[0], LOCAL_DIRECT_DOH);
    let mut dns_out = [0_u8; 512];
    let verdict = session
        .resolve(&a_query("ok.example"), 1, &mut dns_out)
        .unwrap();
    assert!(matches!(verdict, DnsVerdict::Forward));
    session.note_runtime(coord.state());
    assert!(matches!(offer(&mut session, &udp), Egress::Relay { .. }));
    assert!(matches!(offer(&mut session, &tcp), Egress::Relay { .. }));
    let query = ipv4_udp([8, 8, 8, 8], 53, &a_query("ok.example"));
    assert_eq!(offer(&mut session, &query), Egress::DirectDns);
    let (spec, bytes) = session.take_dns_forward().expect("pinned forwarder");
    assert_eq!(spec, "doh 94.140.14.14 dns.adguard-dns.com /dns-query");
    assert!(spec.starts_with("doh "));
    assert!(!spec.contains('?'));
    assert!(!spec.contains("8.8.8.8"));
    assert!(!spec.contains("1.1.1.1"));
    assert_eq!(bytes, a_query("ok.example"));

    let mut waiting = Coordinator::new(1, WaitCapture, QuietHop);
    let pending = waiting.command(set_enabled("enable", 0), 1, 1);
    assert_eq!(command_status(&pending), NetworkCommandStatus::Pending);
    assert_eq!(intent_of(waiting.state()), EgressIntent::LocalDirect);
    assert_ne!(observed_of(waiting.state()), ObservedEgress::LocalDirect);
    assert!(!admit(waiting.state()));
    let generation = waiting.state().resource_generation;
    let came_up = waiting.on_platform(PlatformFact::CaptureUp { generation }, 2, 2);
    assert_eq!(command_status(&came_up), NetworkCommandStatus::Applied);
    assert_eq!(intent_of(waiting.state()), EgressIntent::LocalDirect);
    assert_eq!(observed_of(waiting.state()), ObservedEgress::LocalDirect);
    assert!(admit(waiting.state()));
}

#[test]
fn fresh_local_block_failed_hop_and_desire_replay_stay_closed() {
    let udp = ipv4_udp([93, 184, 216, 34], 80, b"ok");
    let tcp = ipv4_tcp([93, 184, 216, 34], 80, b"ok");

    let mut blocked = Coordinator::new(1, UpCapture, QuietHop);
    blocked.replay_saved(
        &SavedDesire {
            networking: DesiredSwitch::Unspecified,
            egress: EgressIntent::Block,
            ..SavedDesire::default()
        },
        "block",
        1,
        1,
    );
    let seen = blocked.state().state_revision;
    let opened = blocked.command(set_enabled("enable", seen), 2, 2);
    assert_eq!(command_status(&opened), NetworkCommandStatus::Applied);
    assert_eq!(intent_of(blocked.state()), EgressIntent::Block);
    assert_eq!(observed_of(blocked.state()), ObservedEgress::Block);
    assert!(!admit(blocked.state()));
    let mut blocked_session = shipped_session();
    blocked_session.note_runtime(blocked.state());
    assert_eq!(offer(&mut blocked_session, &udp), Egress::Drop);

    let mut failed = Coordinator::new(1, UpCapture, FailHop);
    let up = failed.command(set_enabled("enable", 0), 1, 1);
    assert_eq!(command_status(&up), NetworkCommandStatus::Applied);
    let seen = failed.state().state_revision;
    let hop = failed.command(connect_wg(seen), 2, 2);
    assert_eq!(command_status(&hop), NetworkCommandStatus::Failed);
    assert_ne!(intent_of(failed.state()), EgressIntent::LocalDirect);
    assert_ne!(observed_of(failed.state()), ObservedEgress::LocalDirect);
    assert!(!admit(failed.state()));
    let mut failed_session = shipped_session();
    failed_session.note_runtime(failed.state());
    assert_eq!(offer(&mut failed_session, &udp), Egress::Drop);

    let mut connecting = Coordinator::new(1, UpCapture, QuietHop);
    let local = connecting.command(set_enabled("enable", 0), 1, 1);
    assert_eq!(command_status(&local), NetworkCommandStatus::Applied);
    let seen = connecting.state().state_revision;
    let started = connecting.command(connect_wg(seen), 2, 2);
    assert_eq!(command_status(&started), NetworkCommandStatus::Pending);
    assert_eq!(
        OperationPhase::try_from(connecting.state().operation_phase).unwrap(),
        OperationPhase::Connecting
    );
    assert_ne!(observed_of(connecting.state()), ObservedEgress::LocalDirect);
    assert!(!admit(connecting.state()));
    let mut connecting_session = shipped_session();
    connecting_session.note_runtime(connecting.state());
    assert_eq!(offer(&mut connecting_session, &tcp), Egress::Drop);

    let saved = SavedDesire {
        networking: DesiredSwitch::Enabled,
        egress: EgressIntent::LocalDirect,
        ..SavedDesire::default()
    };
    let back = decode_net_desire(&encode_net_desire(&saved));
    assert_eq!(back.egress, EgressIntent::LocalDirect);
    assert_eq!(back.networking, DesiredSwitch::Enabled);
    let mut restored = Coordinator::new(1, UpCapture, QuietHop);
    restored.replay_saved(&back, "restore", 1, 1);
    assert_eq!(intent_of(restored.state()), EgressIntent::LocalDirect);
    assert_eq!(observed_of(restored.state()), ObservedEgress::LocalDirect);
    assert!(admit(restored.state()));

    let missing = decode_net_desire("");
    assert_eq!(missing.networking, DesiredSwitch::Unspecified);
    assert_eq!(missing.egress, EgressIntent::Unspecified);
    let mut absent = Coordinator::new(1, UpCapture, QuietHop);
    absent.replay_saved(&missing, "missing", 1, 1);
    assert_ne!(
        DesiredSwitch::try_from(absent.state().intent.as_ref().unwrap().networking).unwrap(),
        DesiredSwitch::Enabled
    );
    assert_ne!(observed_of(absent.state()), ObservedEgress::LocalDirect);
    assert!(!admit(absent.state()));
    assert_eq!(absent.state().resource_generation, 0);

    let parked = decode_net_desire(&encode_net_desire(&SavedDesire {
        networking: DesiredSwitch::Disabled,
        egress: EgressIntent::LocalDirect,
        ..SavedDesire::default()
    }));
    assert_eq!(parked.egress, EgressIntent::LocalDirect);
    let mut down = Coordinator::new(1, UpCapture, QuietHop);
    down.replay_saved(&parked, "down", 1, 1);
    assert_eq!(
        DesiredSwitch::try_from(down.state().intent.as_ref().unwrap().networking).unwrap(),
        DesiredSwitch::Disabled
    );
    assert_ne!(observed_of(down.state()), ObservedEgress::LocalDirect);
    assert!(!admit(down.state()));
    assert_eq!(down.state().resource_generation, 0);
}

#[test]
fn local_direct_relays_ipv6_tcp_udp_and_drops_icmp_and_solicitations() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    session.note_runtime(&direct_state());
    let v6 = ipv6_udp_packet(
        [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2],
        9,
        b"",
    );
    let icmp = {
        let mut packet = vec![0_u8; 28];
        packet[0] = 0x45;
        packet[2..4].copy_from_slice(&28_u16.to_be_bytes());
        packet[8] = 64;
        packet[9] = 1;
        packet[12..16].copy_from_slice(&[10, 7, 0, 2]);
        packet[16..20].copy_from_slice(&[93, 184, 216, 34]);
        packet
    };
    assert!(matches!(offer(&mut session, &v6), Egress::Relay { .. }));
    let mut v6_tcp = v6.clone();
    v6_tcp[6] = 6;
    v6_tcp.resize(60, 0);
    v6_tcp[4..6].copy_from_slice(&20_u16.to_be_bytes());
    v6_tcp[52] = 0x50;
    assert!(matches!(offer(&mut session, &v6_tcp), Egress::Relay { .. }));
    assert_eq!(offer(&mut session, &icmp), Egress::Drop);
    assert_eq!(offer(&mut session, &icmpv6_solicitation(135)), Egress::Drop);
    assert_eq!(offer(&mut session, &icmpv6_solicitation(133)), Egress::Drop);
    assert!(!matches!(offer(&mut session, &v6), Egress::Straight { .. }));
    assert!(!matches!(offer(&mut session, &icmp), Egress::Relay { .. }));

    let mut protections = *session.protections();
    protections.require_vpn = true;
    session.set_protections(protections);
    assert!(matches!(offer(&mut session, &v6), Egress::Relay { .. }));
}

fn command_status(
    result: &lockin_proto::network::v1::NetworkCommandResult,
) -> NetworkCommandStatus {
    NetworkCommandStatus::try_from(result.status).unwrap_or(NetworkCommandStatus::Unspecified)
}

fn intent_of(state: &NetworkRuntimeState) -> EgressIntent {
    EgressIntent::try_from(state.intent.as_ref().expect("intent").egress)
        .unwrap_or(EgressIntent::Unspecified)
}

fn observed_of(state: &NetworkRuntimeState) -> ObservedEgress {
    ObservedEgress::try_from(state.egress).unwrap_or(ObservedEgress::Unspecified)
}

fn set_enabled(id: &str, seen: u64) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::SetNetworking(SetNetworking {
            networking: i32::from(DesiredSwitch::Enabled),
            dns: i32::from(DesiredSwitch::Disabled),
        })),
    }
}

fn connect_wg(seen: u64) -> NetworkCommand {
    NetworkCommand {
        request_id: "hop".to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::ConnectProfile(ConnectProfile {
            profile: Some(ProfileSelection {
                target: Some(profile_selection::Target::Wireguard(WireGuardProfile {
                    tunnel_id: "wg-1".to_owned(),
                })),
            }),
        })),
    }
}

fn shipped_session() -> Session {
    Session::open(SessionConfig {
        device_public_key: device_key(),
        protections: NetworkProtections::default(),
        policy: full_vpn_policy(),
    })
}

fn offer(session: &mut Session, packet: &[u8]) -> Egress {
    let mut scratch = [0_u8; 2048];
    session
        .on_packet(1, "app", packet, 1, &mut scratch)
        .unwrap()
        .egress
}

struct UpCapture;

impl CapturePlatform for UpCapture {
    fn establish(&mut self, _generation: u64) -> CaptureStart {
        CaptureStart::Up
    }

    fn teardown(&mut self, _generation: u64) {}
}

struct WaitCapture;

impl CapturePlatform for WaitCapture {
    fn establish(&mut self, _generation: u64) -> CaptureStart {
        CaptureStart::Establishing
    }

    fn teardown(&mut self, _generation: u64) {}
}

struct QuietHop;

impl HopProtocol for QuietHop {
    fn connect(&mut self, _generation: u64, _tunnel_id: &str, _hop: u64) -> HopStart {
        HopStart::Delayed
    }

    fn disconnect(&mut self, _generation: u64) {}
}

struct FailHop;

impl HopProtocol for FailHop {
    fn connect(&mut self, _generation: u64, _tunnel_id: &str, _hop: u64) -> HopStart {
        HopStart::Failed
    }

    fn disconnect(&mut self, _generation: u64) {}
}

#[test]
fn a_blocked_name_does_not_become_an_upstream_query() {
    let mut session = open(false);
    session.block_name("blocked.example");
    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["1.1.1.1".to_owned()];
    session.set_policy(policy);
    session.note_runtime(&direct_state());

    let query = ipv4_udp([8, 8, 8, 8], 53, &a_query("blocked.example"));
    let mut scratch = [0_u8; 2048];
    let decision = session
        .on_packet(1, "app", &query, 1, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, Egress::Inject { .. }));
    assert!(session.take_dns_forward().is_none());

    let allowed = ipv4_udp([8, 8, 8, 8], 53, &a_query("ok.example"));
    let decision = session
        .on_packet(1, "app", &allowed, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.egress, Egress::DirectDns);
    let (spec, _) = session.take_dns_forward().expect("pinned resolver");
    assert_eq!(spec, "doh 1.1.1.1 cloudflare-dns.com /dns-query");
    assert!(!spec.contains("8.8.8.8"));

    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["https://dns.example/dns-query".to_owned()];
    session.set_policy(policy);
    let loose = ipv4_udp([8, 8, 8, 8], 53, &a_query("ok.example"));
    let decision = session
        .on_packet(1, "app", &loose, 1, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, Egress::Inject { .. }));
    assert!(session.take_dns_forward().is_none());
}

#[test]
fn local_direct_ipv6_udp_is_forwarded_when_enabled() {
    let src = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);
    let dst = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 2);
    let packet = ipv6_udp_packet(dst.octets(), 80, b"v6");
    let mut packet = packet;
    packet[8..24].copy_from_slice(&src.octets());
    let mut forwarder = Forwarder::default();
    let sent = forwarder.offer_at(1, &packet, 0);
    let outbound = lone(&sent);
    assert!(!outbound.tcp);
    assert_eq!(outbound.bytes, b"v6");
    assert_eq!(outbound.dest, SocketAddr::from((dst, 80)));

    let reply = forwarder.reply_at(1, outbound.flow, b"back", 0);
    let [answered] = reply.as_slice() else {
        panic!("expected one v6 reply, got {}", reply.len());
    };
    assert_eq!(answered[0] >> 4, 6);
    assert_eq!(answered[6], 17);
    assert_eq!(&answered[8..24], &dst.octets());
    assert_eq!(&answered[24..40], &src.octets());
    assert_eq!(u16::from_be_bytes([answered[40], answered[41]]), 80);
    assert_eq!(u16::from_be_bytes([answered[42], answered[43]]), 40_000);
    assert_eq!(&answered[48..52], b"back");

    forwarder.set_ipv6_enabled(false);
    let dropped = forwarder.offer_at(1, &packet, 0);
    assert_eq!(dropped.sends.len(), 0);
    assert_eq!(dropped.tun.len(), 0);
    let ns = icmpv6_solicitation(135);
    let rs = icmpv6_solicitation(133);
    forwarder.set_ipv6_enabled(true);
    assert_eq!(forwarder.offer_at(1, &ns, 0).sends.len(), 0);
    assert_eq!(forwarder.offer_at(1, &rs, 0).tun.len(), 0);
}

#[test]
fn local_direct_oversized_ipv6_is_packet_too_big() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    session.note_runtime(&direct_state());
    let mtu = usize::from(session.effective_mtu());
    let packet = ipv6_udp_packet(
        [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2],
        9,
        &vec![0_u8; mtu],
    );
    assert!(packet.len() > mtu);
    let mut scratch = vec![0_u8; packet.len() + 64];
    let decision = session
        .on_packet(1, "app", &packet, 1, &mut scratch)
        .unwrap();
    let Egress::Inject { len } = decision.egress else {
        panic!(
            "oversized local-direct v6 should be Packet Too Big, got {:?}",
            decision.egress
        );
    };
    assert_eq!(scratch[0] >> 4, 6);
    assert_eq!(scratch[6], 58);
    assert_eq!(scratch[40], 2);
    let reported = u32::from_be_bytes(scratch[44..48].try_into().unwrap());
    assert_eq!(reported, u32::from(session.effective_mtu()));
    assert!(len <= 1280);
}

#[test]
fn an_older_generation_close_leaves_the_newer_sockets() {
    let packet = ipv4_udp([93, 184, 216, 34], 80, b"ok");
    let mut forwarder = Forwarder::default();
    let first = forwarder.offer_at(1, &packet, 0);
    assert!(
        first.sends.iter().any(|send| send.bytes == b"ok"),
        "udp payload was not handed to the forwarder"
    );
    forwarder.offer_at(2, &packet, 0);
    let kept = forwarder.socket_count(2);
    assert!(kept > 0);
    forwarder.close(1);
    assert_eq!(forwarder.socket_count(1), 0);
    assert_eq!(forwarder.socket_count(2), kept);
    forwarder.close(2);
    assert_eq!(forwarder.socket_count(2), 0);
}

#[test]
fn same_destination_udp_clients_keep_their_payloads() {
    let dest = [93, 184, 216, 34];
    let mut forwarder = Forwarder::default();
    let first = forwarder.offer_at(1, &udp(40_000, dest, 80, b"one"), 0);
    let second = forwarder.offer_at(1, &udp(40_001, dest, 80, b"two"), 0);
    let first_send = lone(&first);
    let second_send = lone(&second);
    let server = SocketAddr::from((Ipv4Addr::new(dest[0], dest[1], dest[2], dest[3]), 80));
    assert_ne!(first_send.flow, second_send.flow);
    assert_eq!(first_send.bytes, b"one");
    assert_eq!(second_send.bytes, b"two");
    assert!(!first_send.tcp);
    assert!(!second_send.tcp);
    assert_eq!(first_send.dest, server);
    assert_eq!(second_send.dest, server);

    let to_first = forwarder.reply_at(1, first_send.flow, b"ra", 0);
    let to_second = forwarder.reply_at(1, second_send.flow, b"rb", 0);
    assert_eq!(udp_reply(&to_first), (80, 40_000, b"ra".to_vec()));
    assert_eq!(udp_reply(&to_second), (80, 40_001, b"rb".to_vec()));

    let again = forwarder.offer_at(1, &udp(40_000, dest, 80, b"three"), 0);
    let drained = lone(&again);
    assert_eq!(drained.flow, first_send.flow);
    assert_eq!(drained.bytes, b"three");
    assert_ne!(drained.bytes, b"two");
}

#[test]
fn same_destination_tcp_connections_keep_their_bytes() {
    let dest = [93, 184, 216, 34];
    let mut forwarder = Forwarder::default();
    let mut alpha = TcpClient::new(40_000, 1_000);
    let mut beta = TcpClient::new(40_001, 1_000);
    alpha.syn(&mut forwarder, dest, 80);
    beta.syn(&mut forwarder, dest, 80);
    assert_eq!(forwarder.socket_count(1), 2);
    alpha.ack(&mut forwarder, dest, 80);
    beta.ack(&mut forwarder, dest, 80);
    let alpha_data = alpha.send(&mut forwarder, dest, 80, b"alpha");
    let beta_data = beta.send(&mut forwarder, dest, 80, b"beta");
    assert_ne!(alpha_data.0, beta_data.0);
    assert_eq!(alpha_data.1, b"alpha");
    assert_eq!(beta_data.1, b"beta");
    let again = alpha.send(&mut forwarder, dest, 80, b"gamma");
    assert_eq!(again.0, alpha_data.0);
    assert_eq!(again.1, b"gamma");
    assert_ne!(again.1, b"beta");
}

#[test]
fn closed_flows_let_the_next_batch_send() {
    let max = crate::forward::MAX_FLOWS;
    let max_u16 = u16::try_from(max).unwrap();
    let mut forwarder = Forwarder::default();
    let mut first = Vec::new();
    for sport in 10_000..(10_000 + max_u16) {
        first.push(open_tcp(&mut forwarder, sport));
    }
    assert_eq!(forwarder.socket_count(1), max);
    for client in &mut first {
        client.rst(&mut forwarder, DEST, 80);
    }
    assert_eq!(forwarder.socket_count(1), 0);

    for sport in 20_000..(20_000 + max_u16) {
        let mut client = open_tcp(&mut forwarder, sport);
        let (_flow, bytes) = client.send(&mut forwarder, DEST, 80, b"go");
        assert_eq!(bytes, b"go");
    }
    assert_eq!(forwarder.socket_count(1), max);
}

#[test]
fn flow_above_capacity_sends_only_after_one_closes() {
    let max = crate::forward::MAX_FLOWS;
    let max_u16 = u16::try_from(max).unwrap();
    let mut forwarder = Forwarder::default();
    let mut live = Vec::new();
    for sport in 10_000..(10_000 + max_u16) {
        live.push(open_tcp(&mut forwarder, sport));
    }
    assert_eq!(forwarder.socket_count(1), max);
    let kept = live[1].send(&mut forwarder, DEST, 80, b"kept");

    let blocked = TcpClient::new(30_000, 5_000);
    let refused = forwarder.offer_at(1, &blocked.segment(DEST, 80, SYN, &[]), 0);
    assert_eq!(refused.sends.len(), 0);
    assert_eq!(forwarder.socket_count(1), max);
    let rst = tcp_seen(
        refused
            .tun
            .first()
            .expect("a full table resets the new connection"),
    )
    .expect("tcp reset");
    assert_eq!(rst.flags & RST, RST);
    assert_eq!(rst.src_port, 80);
    assert_eq!(rst.dst_port, 30_000);

    let still = live[1].send(&mut forwarder, DEST, 80, b"still");
    assert_eq!(still.0, kept.0);
    assert_eq!(still.1, b"still");

    live[0].rst(&mut forwarder, DEST, 80);
    assert_eq!(forwarder.socket_count(1), max - 1);

    let mut replacement = TcpClient::new(10_000, 5_000);
    replacement.syn(&mut forwarder, DEST, 80);
    replacement.ack(&mut forwarder, DEST, 80);
    assert_eq!(forwarder.socket_count(1), max);
    let (flow, bytes) = replacement.send(&mut forwarder, DEST, 80, b"next");
    assert_eq!(bytes, b"next");
    assert_ne!(flow, kept.0);
    let after = live[1].send(&mut forwarder, DEST, 80, b"after");
    assert_eq!(after.0, kept.0);
    assert_eq!(after.1, b"after");
}

#[test]
fn ipv6_syn_is_answered_before_anything_is_dialed() {
    let mut forwarder = Forwarder::default();
    let mut client = Tcp6Client::new(44_000, 7_000);
    client.syn(&mut forwarder, DEST6, 443);
}

#[test]
fn ipv6_full_table_resets_the_new_connection() {
    let max = crate::forward::MAX_FLOWS;
    let max_u16 = u16::try_from(max).unwrap();
    let mut forwarder = Forwarder::default();
    for sport in 10_000..(10_000 + max_u16) {
        open_tcp(&mut forwarder, sport);
    }
    assert_eq!(forwarder.socket_count(1), max);
    let blocked = Tcp6Client::new(45_000, 9_000);
    let packet = blocked.segment(DEST6, 443, SYN, &[]);
    let refused = forwarder.offer_at(1, &packet, 0);
    assert_eq!(refused.sends.len(), 0);
    assert_eq!(forwarder.socket_count(1), max);
    let rst = refused
        .tun
        .first()
        .expect("a full table resets the new ipv6 connection");
    let seen = tcp_seen_v6(rst).expect("ipv6 tcp reset");
    assert_eq!(seen.flags & RST, RST);
    assert_eq!(seen.src_port, 443);
    assert_eq!(seen.dst_port, 45_000);
    assert_eq!(seen.ack, 9_001);
    assert_eq!(&rst[8..24], &DEST6);
    assert_eq!(&rst[24..40], &CLIENT6);
    assert!(ipv6_tcp_checksum_ok(rst), "ipv6 reset checksum");
}

#[test]
fn reset_flow_resets_the_app_socket() {
    let mut forwarder = Forwarder::default();
    let mut client = open_tcp(&mut forwarder, 42_000);
    let (flow, _) = client.send(&mut forwarder, DEST, 80, b"GET /");
    assert_eq!(forwarder.socket_count(1), 1);
    let tun = forwarder.reset_flow(1, flow, 20);
    let rst = tun
        .iter()
        .find_map(|packet| tcp_seen(packet).filter(|seen| seen.flags & RST != 0))
        .expect("dial failure resets the app socket");
    assert_eq!(rst.src_port, 80);
    assert_eq!(rst.dst_port, 42_000);
    assert_eq!(forwarder.socket_count(1), 0);
}

#[test]
fn finished_connections_and_failed_dials_do_not_fill_the_table() {
    let mut forwarder = Forwarder::default();
    let burst = crate::forward::MAX_FLOWS + 40;
    for n in 0..burst {
        let sport = 10_000 + u16::try_from(n).unwrap();
        let mut client = TcpClient::new(sport, 1_000);
        client.syn(&mut forwarder, DEST, 80);
        client.ack(&mut forwarder, DEST, 80);
        let now = i64::try_from(n).unwrap();
        let (flow, bytes) = client.send(&mut forwarder, DEST, 80, b"x");
        assert_eq!(bytes, b"x");
        if n % 2 == 0 {
            let replied = forwarder.reply_at(1, flow, b"y", now);
            assert_no_reset(&replied);
            note_peer(&mut client, &replied);
            let acked = forwarder.offer_at(1, &client.segment(DEST, 80, ACK, &[]), now);
            assert_no_reset(&acked.tun);
            client.fin(&mut forwarder, DEST, 80, now);
            let closed = forwarder.reply_at(1, flow, b"", now);
            note_peer(&mut client, &closed);
            let _ = forwarder.offer_at(1, &client.segment(DEST, 80, ACK, &[]), now);
        } else {
            let rst = forwarder.reset_flow(1, flow, now);
            assert!(
                rst.iter()
                    .any(|packet| tcp_seen(packet).is_some_and(|seen| seen.flags & RST != 0)),
                "a failed dial resets the app"
            );
        }
        assert_eq!(
            forwarder.socket_count(1),
            0,
            "seat still held after connection {n}: {:?}",
            forwarder.tcp_state_names(1)
        );
        assert_eq!(forwarder.socket_set_len(1), 0, "lingering socket after {n}");
    }

    let mut held = TcpClient::new(40_000, 9_000);
    held.syn(&mut forwarder, DEST, 80);
    held.ack(&mut forwarder, DEST, 80);
    let (flow, _) = held.send(&mut forwarder, DEST, 80, b"up");
    let now = 60_000;
    held.fin(&mut forwarder, DEST, 80, now);
    assert_eq!(
        forwarder.socket_count(1),
        1,
        "half-close must keep the seat"
    );
    let down = forwarder.reply_at(1, flow, b"still-going", now + 1);
    assert_no_reset(&down);
    let mut received = Vec::new();
    take_payload(&mut held, &mut down.clone(), &mut received);
    assert_eq!(received, b"still-going");
    assert_eq!(forwarder.socket_count(1), 1);
    forwarder.advance(1, now + 1 + crate::forward::HALF_CLOSE_IDLE_MS - 1);
    assert_eq!(forwarder.socket_count(1), 1, "idle cap must not fire early");
    let expired = forwarder.advance_tun(1, now + 1 + crate::forward::HALF_CLOSE_IDLE_MS);
    assert!(
        expired
            .iter()
            .any(|packet| tcp_seen(packet).is_some_and(|seen| seen.flags & RST != 0)),
        "a stuck half-close resets the app"
    );
    assert_eq!(forwarder.socket_count(1), 0);
    assert_eq!(forwarder.socket_set_len(1), 0);

    let mut again = TcpClient::new(40_100, 3_000);
    again.syn(&mut forwarder, DEST, 80);
    again.ack(&mut forwarder, DEST, 80);
    let (flow, bytes) = again.send(&mut forwarder, DEST, 80, b"ok");
    assert_eq!(bytes, b"ok");
    let _ = forwarder.reset_flow(1, flow, now + 20_000);
    assert_eq!(forwarder.socket_count(1), 0);
    assert_eq!(forwarder.socket_set_len(1), 0);
}

#[test]
fn an_unfinished_handshake_releases_even_when_syn_retries_continue() {
    let mut forwarder = Forwarder::default();
    let client = TcpClient::new(40_200, 4_000);
    let syn = client.segment(DEST, 80, SYN, &[]);
    let opened = forwarder.offer_at(1, &syn, 1_000);
    assert!(
        opened
            .tun
            .iter()
            .any(|packet| tcp_seen(packet).is_some_and(|seen| seen.flags & SYN != 0)),
        "handshake starts with a syn-ack"
    );
    assert_eq!(forwarder.socket_count(1), 1);

    let retried = forwarder.offer_at(1, &syn, 5_000);
    assert_eq!(forwarder.socket_count(1), 1, "a syn retry keeps the seat");
    assert_no_reset(&retried.tun);

    forwarder.advance(1, 1_000 + crate::forward::HANDSHAKE_IDLE_MS - 1);
    assert_eq!(
        forwarder.socket_count(1),
        1,
        "handshake cap must not fire early"
    );

    let expired = forwarder.advance_tun(1, 1_000 + crate::forward::HANDSHAKE_IDLE_MS);
    assert!(
        expired
            .iter()
            .any(|packet| tcp_seen(packet).is_some_and(|seen| seen.flags & RST != 0)),
        "a stuck handshake resets the app"
    );
    assert_eq!(forwarder.socket_count(1), 0);
    assert_eq!(forwarder.socket_set_len(1), 0);

    let mut next = TcpClient::new(40_201, 5_000);
    next.syn(&mut forwarder, DEST, 80);
    next.ack(&mut forwarder, DEST, 80);
    let (_flow, bytes) = next.send(&mut forwarder, DEST, 80, b"ok");
    assert_eq!(bytes, b"ok");
}

#[test]
fn an_established_seat_survives_the_handshake_cap() {
    let mut forwarder = Forwarder::default();
    let mut client = open_tcp(&mut forwarder, 40_300);
    let (flow, bytes) = client.send(&mut forwarder, DEST, 80, b"up");
    assert_eq!(bytes, b"up");
    forwarder.advance(1, crate::forward::HANDSHAKE_IDLE_MS + 1_000);
    assert_eq!(forwarder.socket_count(1), 1);
    let (again, more) = client.send(&mut forwarder, DEST, 80, b"still");
    assert_eq!(again, flow);
    assert_eq!(more, b"still");
}

#[test]
fn a_failed_udp_dial_frees_the_seat() {
    let mut forwarder = Forwarder::default();
    let first = forwarder.offer_at(1, &udp(40_000, DEST, 443, b"one"), 0);
    let flow = lone(&first).flow;
    assert_eq!(forwarder.socket_count(1), 1);
    let tun = forwarder.reset_flow(1, flow, 10);
    assert!(tun.is_empty(), "udp has no reset packet");
    assert_eq!(forwarder.socket_count(1), 0);
    assert_eq!(forwarder.socket_set_len(1), 0);

    let next = forwarder.offer_at(1, &udp(40_001, DEST, 443, b"two"), 20);
    let send = lone(&next);
    assert_eq!(send.bytes, b"two");
    assert!(!send.tcp);
    assert_ne!(send.flow, flow);
}

fn note_peer(client: &mut TcpClient, packets: &[Vec<u8>]) {
    for packet in packets {
        let Some(seen) = tcp_seen(packet) else {
            continue;
        };
        let ip_hdr = usize::from(packet[0] & 0x0f) * 4;
        let tcp_hdr = usize::from(packet[ip_hdr + 12] >> 4) * 4;
        let data_len = u32::try_from(packet.len().saturating_sub(ip_hdr + tcp_hdr)).unwrap_or(0);
        let fin = u32::from((seen.flags & FIN) != 0);
        if data_len > 0 || fin != 0 {
            client.ack = seen.seq.wrapping_add(data_len).wrapping_add(fin);
        }
    }
}

#[test]
fn tcp_reply_buffers_large_bursts_and_propagates_remote_eof() {
    let mut forwarder = Forwarder::default();
    let mut client = open_tcp(&mut forwarder, 41_000);
    let (flow, _) = client.send(&mut forwarder, DEST, 80, b"GET / HTTP/1.1\r\n\r\n");

    // Push 96 KiB (> 64 KiB smoltcp buffer) so pending_tx must buffer the remainder.
    let payload: Vec<u8> = (0..98_304_usize)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();
    let mut received = Vec::new();
    let mut packets = forwarder.reply_at(1, flow, &payload, 10);
    let mut now = 10;
    for _ in 0..32 {
        for pkt in packets.drain(..) {
            assert!(
                pkt.len() <= 1280,
                "tun packet {} exceeded 1280 MTU",
                pkt.len()
            );
            if let Some(seen) = tcp_seen(&pkt) {
                let ip_hdr = usize::from(pkt[0] & 0x0f) * 4;
                let tcp_hdr = usize::from(pkt[ip_hdr + 12] >> 4) * 4;
                let data = &pkt[ip_hdr + tcp_hdr..];
                if !data.is_empty() {
                    received.extend_from_slice(data);
                    client.ack = seen.seq.wrapping_add(u32::try_from(data.len()).unwrap());
                }
            }
        }
        if received.len() >= payload.len() {
            break;
        }
        now += 10;
        let ack_out = forwarder.offer_at(1, &client.segment(DEST, 80, ACK, &[]), now);
        packets.extend(ack_out.tun);
        packets.extend(forwarder.advance_tun(1, now));
    }
    assert_eq!(received.len(), payload.len());
    assert_eq!(received, payload);

    // Empty reply signals remote EOF and emits a TCP FIN to the app.
    let eof_packets = forwarder.reply_at(1, flow, b"", now + 10);
    assert!(
        eof_packets
            .iter()
            .filter_map(|p| tcp_seen(p))
            .any(|seen| (seen.flags & FIN) != 0),
        "expected FIN on remote EOF"
    );
}

#[test]
fn tcp_reply_waits_instead_of_resetting_when_the_app_is_slow() {
    let mut forwarder = Forwarder::default();
    let mut client = open_tcp(&mut forwarder, 41_100);
    let (flow, _) = client.send(&mut forwarder, DEST, 80, b"GET / HTTP/1.1\r\n\r\n");

    let payload: Vec<u8> = (0..400_000_usize)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();
    let mut rest = payload.as_slice();
    let first = forwarder.reply_paced(1, flow, rest, 10);
    assert_eq!(first.accepted, crate::forward::MAX_PENDING_TX);
    assert!(first.accepted < payload.len());
    assert_no_reset(&first.tun);
    rest = &rest[first.accepted..];
    let mut received = Vec::new();
    let mut packets = first.tun;
    let mut now = 10;
    for _ in 0..80 {
        take_payload(&mut client, &mut packets, &mut received);
        if rest.is_empty() && received.len() >= payload.len() {
            break;
        }
        now += 10;
        let ack_out = forwarder.offer_at(1, &client.segment(DEST, 80, ACK, &[]), now);
        packets.extend(ack_out.tun);
        packets.extend(forwarder.advance_tun(1, now));
        if !rest.is_empty() {
            let paced = forwarder.reply_paced(1, flow, rest, now);
            assert!(paced.accepted <= crate::forward::MAX_PENDING_TX);
            assert_no_reset(&paced.tun);
            rest = &rest[paced.accepted..];
            packets.extend(paced.tun);
        }
    }
    take_payload(&mut client, &mut packets, &mut received);
    assert!(rest.is_empty(), "unsent tail {}", rest.len());
    assert_eq!(received, payload);
}

fn assert_no_reset(packets: &[Vec<u8>]) {
    for packet in packets {
        if let Some(seen) = tcp_seen(packet) {
            assert_eq!(seen.flags & RST, 0, "slow app must not be reset");
        }
    }
}

fn take_payload(client: &mut TcpClient, packets: &mut Vec<Vec<u8>>, received: &mut Vec<u8>) {
    for pkt in packets.drain(..) {
        assert!(
            pkt.len() <= 1280,
            "tun packet {} exceeded 1280 MTU",
            pkt.len()
        );
        let Some(seen) = tcp_seen(&pkt) else {
            continue;
        };
        assert_eq!(seen.flags & RST, 0, "slow app must not be reset");
        let ip_hdr = usize::from(pkt[0] & 0x0f) * 4;
        let tcp_hdr = usize::from(pkt[ip_hdr + 12] >> 4) * 4;
        let data = &pkt[ip_hdr + tcp_hdr..];
        if !data.is_empty() {
            received.extend_from_slice(data);
            client.ack = seen.seq.wrapping_add(u32::try_from(data.len()).unwrap());
        }
    }
}

#[test]
fn dns_tokens_correlate_duplicate_ids_and_large_bursts() {
    let mut session = shipped_session();
    session.note_runtime(&direct_state());
    let mut scratch = [0_u8; 2048];
    let mut issued = Vec::new();
    // 50 concurrent queries all sharing DNS transaction ID 0x1234 (> old 32 cap!).
    for idx in 0..50_u16 {
        let mut q = a_query(&format!("host{idx}.example"));
        q[0] = 0x12;
        q[1] = 0x34;
        let pkt = udp(42_000 + idx, [10, 7, 0, 1], 53, &q);
        let decision = session
            .on_packet(1, "app", &pkt, 1_000, &mut scratch)
            .unwrap();
        assert_eq!(decision.egress, Egress::DirectDns);
        let (token, _spec, query) = session.take_dns_forward_with_token().expect("dns job");
        assert_ne!(token, 0);
        issued.push((token, 42_000 + idx, query));
    }
    // Reply in reverse order; every single query must still match its exact client sport.
    for (token, sport, query) in issued.into_iter().rev() {
        let mut resp = query.clone();
        resp[2] = 0x81;
        resp[3] = 0x80;
        let len = session
            .receive_dns_with_token(token, &resp, 1_050, &mut scratch)
            .unwrap()
            .expect("matched pending dns");
        let reply = &scratch[..len];
        let dst_port = u16::from_be_bytes([reply[22], reply[23]]);
        assert_eq!(dst_port, sport);
    }
}

/// Same 30s as `UDP_IDLE_MS` in the forwarder.
const UDP_IDLE_MS: i64 = 30_000;

#[test]
fn an_idle_udp_flow_leaves_and_the_slot_takes_a_new_flow() {
    let mut forwarder = Forwarder::default();
    let packet = udp(40_000, DEST, 80, b"one");
    let first = forwarder.offer_at(1, &packet, 0);
    let flow = lone(&first).flow;
    assert_eq!(lone(&first).dest.port(), 80);
    assert_eq!(forwarder.socket_count(1), 1);
    assert_eq!(forwarder.socket_set_len(1), 1);

    forwarder.advance(1, UDP_IDLE_MS - 1);
    assert_eq!(forwarder.socket_count(1), 1);
    assert_eq!(forwarder.socket_set_len(1), 1);

    forwarder.advance(1, UDP_IDLE_MS);
    assert_eq!(forwarder.socket_count(1), 0);
    assert_eq!(forwarder.socket_set_len(1), 0);

    let next = forwarder.offer_at(1, &udp(40_001, DEST, 80, b"two"), UDP_IDLE_MS);
    let send = lone(&next);
    assert_eq!(send.bytes, b"two");
    assert!(!send.tcp);
    assert_eq!(send.dest.port(), 80);
    assert_ne!(send.flow, flow);
    assert_eq!(forwarder.socket_count(1), 1);
    assert_eq!(forwarder.socket_set_len(1), 1);
}

#[test]
fn udp_traffic_at_the_later_time_refreshes_the_idle_deadline() {
    let mut forwarder = Forwarder::default();
    let first = forwarder.offer_at(1, &udp(40_000, DEST, 80, b"one"), 0);
    let flow = lone(&first).flow;

    let later = forwarder.offer_at(1, &udp(40_000, DEST, 80, b"two"), UDP_IDLE_MS);
    let send = lone(&later);
    assert_eq!(send.flow, flow);
    assert_eq!(send.bytes, b"two");
    assert_eq!(forwarder.socket_count(1), 1);

    let tun = forwarder.reply_at(1, flow, b"ra", UDP_IDLE_MS);
    assert_eq!(udp_reply(&tun), (80, 40_000, b"ra".to_vec()));
    assert_eq!(forwarder.socket_count(1), 1);

    forwarder.advance(1, UDP_IDLE_MS + UDP_IDLE_MS - 1);
    assert_eq!(forwarder.socket_count(1), 1);
    assert_eq!(forwarder.socket_set_len(1), 1);

    forwarder.advance(1, UDP_IDLE_MS + UDP_IDLE_MS);
    assert_eq!(forwarder.socket_count(1), 0);
    assert_eq!(forwarder.socket_set_len(1), 0);
}

#[test]
fn a_pump_count_does_not_expire_a_udp_flow_the_caller_says_is_fresh() {
    let mut forwarder = Forwarder::default();
    let now = 1_000;
    let packet = udp(40_000, DEST, 80, b"a");
    let flow = lone(&forwarder.offer_at(1, &packet, now)).flow;
    let mut latest = flow;
    for _ in 0..UDP_IDLE_MS {
        latest = lone(&forwarder.offer_at(1, &packet, now)).flow;
    }
    assert_eq!(latest, flow);
    assert_eq!(forwarder.socket_count(1), 1);
    assert_eq!(forwarder.socket_set_len(1), 1);
    forwarder.advance(1, now + UDP_IDLE_MS - 1);
    assert_eq!(forwarder.socket_count(1), 1);
    assert_eq!(forwarder.socket_set_len(1), 1);
}

fn lone(forwarded: &Forwarded) -> &Outbound {
    match forwarded.sends.as_slice() {
        [send] => send,
        other => panic!("expected one send, got {other:?}"),
    }
}

fn udp(sport: u16, dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
    let mut packet = ipv4(17, CLIENT, dst, 8 + payload.len());
    let udp = &mut packet[20..];
    udp[0..2].copy_from_slice(&sport.to_be_bytes());
    udp[2..4].copy_from_slice(&dport.to_be_bytes());
    udp[4..6].copy_from_slice(&u16::try_from(8 + payload.len()).unwrap().to_be_bytes());
    udp[8..].copy_from_slice(payload);
    packet
}

fn udp_reply(packets: &[Vec<u8>]) -> (u16, u16, Vec<u8>) {
    let [packet] = packets else {
        panic!("expected one udp reply, got {}", packets.len());
    };
    assert_eq!(packet[12..16], [93, 184, 216, 34]);
    assert_eq!(packet[16..20], CLIENT);
    let header = usize::from(packet[0] & 0x0f) * 4;
    let udp = &packet[header..];
    let src = u16::from_be_bytes([udp[0], udp[1]]);
    let dst = u16::from_be_bytes([udp[2], udp[3]]);
    let len = usize::from(u16::from_be_bytes([udp[4], udp[5]]));
    (src, dst, udp[8..len].to_vec())
}

const CLIENT: [u8; 4] = [10, 0, 0, 2];
const DEST: [u8; 4] = [93, 184, 216, 34];
const SYN: u8 = 0x02;
const ACK: u8 = 0x10;
const FIN: u8 = 0x01;
const PSH: u8 = 0x08;
const RST: u8 = 0x04;

fn open_tcp(forwarder: &mut Forwarder, sport: u16) -> TcpClient {
    let mut client = TcpClient::new(sport, 1_000);
    client.syn(forwarder, DEST, 80);
    client.ack(forwarder, DEST, 80);
    client
}

struct TcpClient {
    sport: u16,
    seq: u32,
    ack: u32,
}

struct TcpSeen {
    src_port: u16,
    dst_port: u16,
    seq: u32,
    ack: u32,
    flags: u8,
}

impl TcpClient {
    fn new(sport: u16, seq: u32) -> Self {
        Self { sport, seq, ack: 0 }
    }

    fn syn(&mut self, forwarder: &mut Forwarder, dest: [u8; 4], dport: u16) {
        let offered = forwarder.offer_at(1, &self.segment(dest, dport, SYN, &[]), 0);
        let synack = offered
            .tun
            .iter()
            .find_map(|packet| tcp_seen(packet).filter(|seen| seen.flags & SYN != 0))
            .unwrap_or_else(|| panic!("missing syn-ack, tun {}", offered.tun.len()));
        assert_eq!(synack.src_port, dport);
        assert_eq!(synack.dst_port, self.sport);
        assert_eq!(synack.ack, self.seq.wrapping_add(1));
        assert_eq!(offered.sends.len(), 0);
        self.seq = self.seq.wrapping_add(1);
        self.ack = synack.seq.wrapping_add(1);
    }

    fn ack(&mut self, forwarder: &mut Forwarder, dest: [u8; 4], dport: u16) {
        let offered = forwarder.offer_at(1, &self.segment(dest, dport, ACK, &[]), 0);
        assert_eq!(offered.sends.len(), 0);
    }

    fn rst(&mut self, forwarder: &mut Forwarder, dest: [u8; 4], dport: u16) {
        forwarder.offer_at(1, &self.segment(dest, dport, RST | ACK, &[]), 0);
    }

    fn fin(&mut self, forwarder: &mut Forwarder, dest: [u8; 4], dport: u16, now: i64) {
        let offered = forwarder.offer_at(1, &self.segment(dest, dport, FIN | ACK, &[]), now);
        assert_no_reset(&offered.tun);
        self.seq = self.seq.wrapping_add(1);
    }

    fn send(
        &mut self,
        forwarder: &mut Forwarder,
        dest: [u8; 4],
        dport: u16,
        payload: &[u8],
    ) -> (u64, Vec<u8>) {
        let offered = forwarder.offer_at(1, &self.segment(dest, dport, ACK | PSH, payload), 0);
        self.seq = self.seq.wrapping_add(u32::try_from(payload.len()).unwrap());
        let send = lone(&offered);
        assert!(send.tcp);
        assert_eq!(
            send.dest,
            SocketAddr::from((Ipv4Addr::new(dest[0], dest[1], dest[2], dest[3]), dport))
        );
        (send.flow, send.bytes.clone())
    }

    fn segment(&self, dest: [u8; 4], dport: u16, flags: u8, payload: &[u8]) -> Vec<u8> {
        let mut packet = ipv4(6, CLIENT, dest, 20 + payload.len());
        let tcp = &mut packet[20..];
        tcp[0..2].copy_from_slice(&self.sport.to_be_bytes());
        tcp[2..4].copy_from_slice(&dport.to_be_bytes());
        tcp[4..8].copy_from_slice(&self.seq.to_be_bytes());
        tcp[8..12].copy_from_slice(&self.ack.to_be_bytes());
        tcp[12] = 0x50;
        tcp[13] = flags;
        tcp[14..16].copy_from_slice(&65535_u16.to_be_bytes());
        tcp[20..].copy_from_slice(payload);
        packet
    }
}

const CLIENT6: [u8; 16] = [0xfd, 0x00, 0x01, 0x07, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];
const DEST6: [u8; 16] = [0x26, 0x07, 0xf8, 0xb0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];

struct Tcp6Client {
    sport: u16,
    seq: u32,
    ack: u32,
}

impl Tcp6Client {
    fn new(sport: u16, seq: u32) -> Self {
        Self { sport, seq, ack: 0 }
    }

    fn syn(&mut self, forwarder: &mut Forwarder, dest: [u8; 16], dport: u16) {
        let packet = self.segment(dest, dport, SYN, &[]);
        let offered = forwarder.offer_at(1, &packet, 0);
        let synack_at = offered
            .tun
            .iter()
            .position(|packet| tcp_seen_v6(packet).is_some_and(|seen| seen.flags & SYN != 0));
        let Some(synack_at) = synack_at else {
            let preview = offered.tun.first().map(|packet| {
                let end = packet.len().min(48);
                packet[..end].to_vec()
            });
            panic!(
                "missing ipv6 syn-ack, tun {} first {preview:02x?}",
                offered.tun.len()
            );
        };
        let synack = &offered.tun[synack_at];
        let seen = tcp_seen_v6(synack).expect("ipv6 syn-ack");
        assert_eq!(
            &synack[8..24],
            &dest,
            "syn-ack source is the address the app called"
        );
        assert_eq!(&synack[24..40], &CLIENT6);
        assert_eq!(seen.src_port, dport);
        assert_eq!(seen.dst_port, self.sport);
        assert_eq!(seen.ack, self.seq.wrapping_add(1));
        assert!(ipv6_tcp_checksum_ok(synack), "ipv6 syn-ack checksum");
        assert_eq!(offered.sends.len(), 0);
        self.seq = self.seq.wrapping_add(1);
        self.ack = seen.seq.wrapping_add(1);
    }

    /// A SYN the way Android and Linux send one: MSS, SACK, timestamps, window scale.
    fn segment(&self, dest: [u8; 16], dport: u16, flags: u8, payload: &[u8]) -> Vec<u8> {
        let mut options = [0_u8; 20];
        options[0] = 2;
        options[1] = 4;
        options[2..4].copy_from_slice(&1220_u16.to_be_bytes());
        options[4] = 4;
        options[5] = 2;
        options[6] = 8;
        options[7] = 10;
        options[8..12].copy_from_slice(&1_u32.to_be_bytes());
        options[16] = 3;
        options[17] = 3;
        options[18] = 7;
        options[19] = 1;
        let tcp_len = 20 + options.len() + payload.len();
        let mut packet = vec![0_u8; 40 + tcp_len];
        packet[0] = 0x60;
        packet[4..6].copy_from_slice(&u16::try_from(tcp_len).unwrap().to_be_bytes());
        packet[6] = 6;
        packet[7] = 64;
        packet[8..24].copy_from_slice(&CLIENT6);
        packet[24..40].copy_from_slice(&dest);
        let tcp = &mut packet[40..];
        tcp[0..2].copy_from_slice(&self.sport.to_be_bytes());
        tcp[2..4].copy_from_slice(&dport.to_be_bytes());
        tcp[4..8].copy_from_slice(&self.seq.to_be_bytes());
        tcp[8..12].copy_from_slice(&self.ack.to_be_bytes());
        tcp[12] = 0xA0;
        tcp[13] = flags;
        tcp[14..16].copy_from_slice(&65535_u16.to_be_bytes());
        tcp[20..40].copy_from_slice(&options);
        tcp[40..].copy_from_slice(payload);
        packet
    }
}

fn tcp_seen_v6(packet: &[u8]) -> Option<TcpSeen> {
    if packet.len() < 60 || packet[0] >> 4 != 6 || packet[6] != 6 {
        return None;
    }
    let payload_len = usize::from(u16::from_be_bytes([packet[4], packet[5]]));
    if payload_len < 20 || packet.len() < 40 + payload_len {
        return None;
    }
    let tcp = &packet[40..40 + payload_len];
    let offset = usize::from(tcp[12] >> 4) * 4;
    if offset < 20 || tcp.len() < offset {
        return None;
    }
    Some(TcpSeen {
        src_port: u16::from_be_bytes([tcp[0], tcp[1]]),
        dst_port: u16::from_be_bytes([tcp[2], tcp[3]]),
        seq: u32::from_be_bytes([tcp[4], tcp[5], tcp[6], tcp[7]]),
        ack: u32::from_be_bytes([tcp[8], tcp[9], tcp[10], tcp[11]]),
        flags: tcp[13],
    })
}

fn ipv6_tcp_checksum_ok(packet: &[u8]) -> bool {
    if packet.len() < 60 || packet[0] >> 4 != 6 || packet[6] != 6 {
        return false;
    }
    let payload_len = usize::from(u16::from_be_bytes([packet[4], packet[5]]));
    if payload_len < 20 || packet.len() < 40 + payload_len {
        return false;
    }
    let mut acc = 0_u32;
    let mut index = 8;
    while index + 1 < 40 {
        acc += u32::from(u16::from_be_bytes([packet[index], packet[index + 1]]));
        index += 2;
    }
    let length = u32::try_from(payload_len).unwrap_or(0);
    acc += length >> 16;
    acc += length & 0xffff;
    acc += 6;
    let segment = &packet[40..40 + payload_len];
    index = 0;
    while index + 1 < segment.len() {
        acc += u32::from(u16::from_be_bytes([segment[index], segment[index + 1]]));
        index += 2;
    }
    if index < segment.len() {
        acc += u32::from(segment[index]) << 8;
    }
    while acc > 0xffff {
        acc = (acc & 0xffff) + (acc >> 16);
    }
    acc == 0xffff
}

fn tcp_seen(packet: &[u8]) -> Option<TcpSeen> {
    if packet.len() < 40 || packet[0] >> 4 != 4 || packet[9] != 6 {
        return None;
    }
    let header = usize::from(packet[0] & 0x0f) * 4;
    if packet.len() < header + 20 {
        return None;
    }
    let tcp = &packet[header..];
    let offset = usize::from(tcp[12] >> 4) * 4;
    if offset < 20 || tcp.len() < offset {
        return None;
    }
    Some(TcpSeen {
        src_port: u16::from_be_bytes([tcp[0], tcp[1]]),
        dst_port: u16::from_be_bytes([tcp[2], tcp[3]]),
        seq: u32::from_be_bytes([tcp[4], tcp[5], tcp[6], tcp[7]]),
        ack: u32::from_be_bytes([tcp[8], tcp[9], tcp[10], tcp[11]]),
        flags: tcp[13],
    })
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

fn icmpv6_solicitation(kind: u8) -> Vec<u8> {
    let mut packet = vec![0_u8; 48];
    packet[0] = 0x60;
    packet[4..6].copy_from_slice(&8_u16.to_be_bytes());
    packet[6] = 58;
    packet[7] = 255;
    packet[40] = kind;
    packet
}

fn ipv4(proto: u8, src: [u8; 4], dst: [u8; 4], rest: usize) -> Vec<u8> {
    let total = 20 + rest;
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = proto;
    packet[12..16].copy_from_slice(&src);
    packet[16..20].copy_from_slice(&dst);
    packet
}
