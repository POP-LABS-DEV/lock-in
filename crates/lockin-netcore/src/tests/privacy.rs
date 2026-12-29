use lockin_proto::network::v1::{
    BypassKind, DesiredSwitch, EgressIntent, FlowOutcome, LocalDirect, NetworkConfig, NetworkMode,
    NetworkRuntimeState, ObservedEgress, OperationPhase, ProfileSelection, RouteUsability,
    WireGuardProfile, profile_selection,
};

use super::support::{
    a_query, allow_unresolved, b64, handshake, import, ipv4_tcp, ipv4_udp, open, public_of,
    server_for, tls_hello, wg_text,
};
use crate::error::Error;
use crate::{Egress, PacketDecision, Session};

const CLIENT: [u8; 32] = [4; 32];
const SERVER: [u8; 32] = [5; 32];
const NOW: i64 = 5_000;
const DNS_ONLY_REASON: &str = "SNI and per-app blocking are not available";

fn require_vpn(session: &mut Session) {
    let mut protections = *session.protections();
    protections.require_vpn = true;
    session.set_protections(protections);
}

fn at(session: &mut Session, packet: &[u8], now: i64) -> PacketDecision {
    let mut scratch = [0_u8; 2048];
    session
        .on_packet(1, "app", packet, now, &mut scratch)
        .unwrap()
}

fn locked_tunnel(allowed_ips: &str) -> Session {
    locked_with(allowed_ips, false)
}

fn locked_with(allowed_ips: &str, v6_address: bool) -> Session {
    let mut session = open(false);
    allow_unresolved(&mut session);
    require_vpn(&mut session);
    let mut text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 25)]).replace(
        "AllowedIPs = 0.0.0.0/0",
        &format!("AllowedIPs = {allowed_ips}"),
    );
    if v6_address {
        text = text.replace(
            "Address = 10.0.0.2/32",
            "Address = 10.0.0.2/32, fd00:107::2/128",
        );
    }
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake(
        &mut session,
        &mut server,
        "198.51.100.9:51820".parse().unwrap(),
        NOW,
    );
    session
}

fn ipv6_udp(dst: [u8; 16], dport: u16, payload: &[u8]) -> Vec<u8> {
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

#[test]
fn require_vpn_refuses_straight_out_and_still_injects_local_dns() {
    let packet = ipv4_udp([1, 1, 1, 1], 443, b"out");
    let mut open_session = open(false);
    allow_unresolved(&mut open_session);
    let straight = at(&mut open_session, &packet, 1);
    assert!(matches!(straight.egress, Egress::Straight { .. }));

    let mut session = open(false);
    allow_unresolved(&mut session);
    require_vpn(&mut session);
    let decision = at(&mut session, &packet, 1);
    assert_eq!(decision.egress, Egress::Drop);
    assert_eq!(decision.bypass, BypassKind::VpnDown);

    session.block_name("blocked.example");
    let query = ipv4_udp([8, 8, 8, 8], 53, &a_query("blocked.example"));
    let decision = at(&mut session, &query, 1);
    assert!(matches!(decision.egress, Egress::Inject { .. }));
}

#[test]
fn require_vpn_does_not_send_allowed_dns_straight_out() {
    let mut session = open(false);
    require_vpn(&mut session);
    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["https://dns.example/dns-query".to_owned()];
    session.set_policy(policy);
    let query = ipv4_udp([9, 9, 9, 9], 53, &a_query("ok.example"));
    let decision = at(&mut session, &query, 1);
    assert!(!matches!(decision.egress, Egress::Straight { .. }));
    assert_eq!(decision.egress, Egress::Drop);

    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 25)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake(
        &mut session,
        &mut server,
        "198.51.100.9:51820".parse().unwrap(),
        NOW,
    );
    let decision = at(&mut session, &query, NOW);
    assert_eq!(decision.egress, Egress::ForwardDns);

    let tcp_dns = ipv4_tcp([9, 9, 9, 9], 53, &a_query("ok.example"));
    assert_eq!(at(&mut session, &tcp_dns, NOW).egress, Egress::Drop);
}

#[test]
fn required_vpn_local_direct_dns_uses_protected_forwarding() {
    let mut session = open(false);
    require_vpn(&mut session);
    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["1.1.1.1".to_owned()];
    session.set_policy(policy);
    session.note_runtime(&admitted_local());

    let query = ipv4_udp([9, 9, 9, 9], 53, &a_query("ok.example"));
    let decision = at(&mut session, &query, 1);
    assert_eq!(decision.egress, Egress::DirectDns);
    assert!(session.take_dns_forward().is_some());
}

#[test]
fn local_direct_relays_tcp_while_a_remembered_handshake_is_down() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 25)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();

    let tcp = ipv4_tcp([142, 250, 177, 238], 443, &[]);
    let held = at(&mut session, &tcp, 1);
    assert_eq!(held.egress, Egress::Drop);
    assert_eq!(held.bypass, BypassKind::VpnDown);

    session.note_runtime(&admitted_local());
    let relayed = at(&mut session, &tcp, 1);
    assert!(matches!(relayed.egress, Egress::Relay { .. }));
    assert_eq!(relayed.bypass, BypassKind::Unspecified);

    session.block_name("blocked.example");
    let blocked_dns = ipv4_udp([8, 8, 8, 8], 53, &a_query("blocked.example"));
    assert!(matches!(
        at(&mut session, &blocked_dns, 1).egress,
        Egress::Inject { .. }
    ));
    let allowed_dns = ipv4_udp([8, 8, 8, 8], 53, &a_query("googlevideo.com"));
    assert_eq!(at(&mut session, &allowed_dns, 1).egress, Egress::DirectDns);

    let blocked_sni = ipv4_tcp([142, 250, 177, 238], 443, &tls_hello("blocked.example"));
    let decision = at(&mut session, &blocked_sni, 1);
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    assert_eq!(decision.egress, Egress::Drop);
}

#[test]
fn require_vpn_drops_unparsed_dns_to_8_8_8_8() {
    let packet = ipv4_udp([8, 8, 8, 8], 53, b"not-a-query");
    let mut open_session = open(false);
    let mut scratch = [0_u8; 256];
    assert_eq!(
        open_session.on_packet(1, "app", &packet, 1, &mut scratch),
        Err(Error::BadDns)
    );

    let mut session = open(false);
    require_vpn(&mut session);
    let decision = at(&mut session, &packet, 1);
    assert_eq!(decision.egress, Egress::Drop);
    assert_eq!(decision.bypass, BypassKind::VpnDown);
}

#[test]
fn require_vpn_drops_ipv6_unless_the_tunnel_routes_it() {
    let dst = [
        0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
    ];
    let packet = ipv6_udp(dst, 9, b"v6");

    let mut open_session = open(false);
    allow_unresolved(&mut open_session);
    assert!(matches!(
        at(&mut open_session, &packet, 1).egress,
        Egress::Straight { .. }
    ));

    let mut session = open(false);
    allow_unresolved(&mut session);
    require_vpn(&mut session);
    assert_eq!(at(&mut session, &packet, 1).egress, Egress::Drop);
    session.block_name("blocked.example");
    let query = ipv6_udp(dst, 53, &a_query("blocked.example"));
    assert!(matches!(
        at(&mut session, &query, 1).egress,
        Egress::Inject { .. }
    ));

    let mut v4_only = locked_tunnel("0.0.0.0/0");
    assert_eq!(at(&mut v4_only, &packet, NOW).egress, Egress::Drop);
    let v4 = ipv4_udp([203, 0, 113, 9], 9, b"v4");
    assert!(matches!(
        at(&mut v4_only, &v4, NOW).egress,
        Egress::Upstream { .. }
    ));

    let mut route_only = locked_tunnel("0.0.0.0/0, ::/0");
    assert_eq!(at(&mut route_only, &packet, NOW).egress, Egress::Drop);
    let mut address_only = locked_with("0.0.0.0/0", true);
    assert_eq!(at(&mut address_only, &packet, NOW).egress, Egress::Drop);
    let mut v6 = locked_with("0.0.0.0/0, ::/0", true);
    assert!(matches!(
        at(&mut v6, &packet, NOW).egress,
        Egress::Upstream { .. }
    ));
}

#[test]
fn ipv6_over_tunnel_mtu_is_packet_too_big() {
    let dst = [
        0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
    ];
    let mut v6 = locked_with("0.0.0.0/0, ::/0", true);
    let mtu = usize::from(v6.effective_mtu());
    let fits = ipv6_udp(dst, 9, b"v6");
    assert!(fits.len() <= mtu);
    assert!(matches!(
        at(&mut v6, &fits, NOW).egress,
        Egress::Upstream { .. }
    ));

    let packet = ipv6_udp(dst, 9, &vec![0_u8; mtu]);
    assert!(packet.len() > mtu);
    let mut scratch = vec![0_u8; packet.len() + 64];
    let decision = v6.on_packet(1, "app", &packet, NOW, &mut scratch).unwrap();
    let Egress::Inject { len } = decision.egress else {
        panic!(
            "oversized v6 should be Packet Too Big, got {:?}",
            decision.egress
        );
    };
    assert_eq!(scratch[0] >> 4, 6);
    assert_eq!(scratch[6], 58);
    assert_eq!(scratch[40], 2);
    let reported = u32::from_be_bytes(scratch[44..48].try_into().unwrap());
    assert_eq!(reported, u32::from(v6.effective_mtu()));
    assert_eq!(&scratch[24..40], &packet[8..24]);
    assert!(len <= 1280);

    let mut v4_only = locked_tunnel("0.0.0.0/0");
    assert_eq!(at(&mut v4_only, &packet, NOW).egress, Egress::Drop);
}

#[test]
fn aaaa_on_v4_tunnel_is_nodata_and_v6_tunnel_forwards() {
    let mut query = a_query("ok.example");
    let end = query.len();
    query[end - 4] = 0;
    query[end - 3] = 28;
    let packet = ipv4_udp([9, 9, 9, 9], 53, &query);

    let mut v4 = locked_tunnel("0.0.0.0/0");
    let mut policy = v4.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["https://dns.example/dns-query".to_owned()];
    v4.set_policy(policy);
    assert!(matches!(
        at(&mut v4, &packet, NOW).egress,
        Egress::Inject { .. }
    ));
    let a = ipv4_udp([9, 9, 9, 9], 53, &a_query("ok.example"));
    assert_eq!(at(&mut v4, &a, NOW).egress, Egress::ForwardDns);

    let mut v6 = locked_with("0.0.0.0/0, ::/0", true);
    let mut policy = v6.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["https://dns.example/dns-query".to_owned()];
    v6.set_policy(policy);
    assert_eq!(at(&mut v6, &packet, NOW).egress, Egress::ForwardDns);
}

#[test]
fn openvpn_ipv6_push_routes_and_ipv4_push_stays_nodata() {
    let mut query = a_query("ok.example");
    let end = query.len();
    query[end - 4] = 0;
    query[end - 3] = 28;
    let packet = ipv4_udp([9, 9, 9, 9], 53, &query);

    let mut v4 = openvpn_push("PUSH_REPLY,ifconfig 10.8.0.2 255.255.255.0");
    assert!(matches!(
        at(&mut v4, &packet, NOW).egress,
        Egress::Inject { .. }
    ));

    let mut address_only = openvpn_push("PUSH_REPLY,ifconfig-ipv6 fd00:107::2 fd00:107::1");
    assert!(matches!(
        at(&mut address_only, &packet, NOW).egress,
        Egress::Inject { .. }
    ));

    let mut v6 =
        openvpn_push("PUSH_REPLY,ifconfig 10.8.0.2 255.255.255.0,ifconfig-ipv6 fd00:107::2/64");
    assert_eq!(at(&mut v6, &packet, NOW).egress, Egress::DirectDns);
}

fn openvpn_push(reply: &str) -> Session {
    let mut session = open(false);
    allow_unresolved(&mut session);
    require_vpn(&mut session);
    session
        .import_openvpn(
            "ovpn",
            "OpenVPN",
            "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n",
            1,
        )
        .unwrap();
    session.reload_active("ovpn", 1).unwrap();
    session.openvpn_runtime_mut().note_push_reply(reply);
    let mut policy = session.policy().clone();
    policy.resolver.as_mut().unwrap().forwarders = vec!["1.1.1.1".to_owned()];
    session.set_policy(policy);
    session.note_runtime(&admitted_local());
    session
}

#[test]
fn require_vpn_drops_dot_doh_and_unencrypted_stun_but_tunnels_encrypted_stun() {
    let mut session = locked_tunnel("0.0.0.0/0");
    let dot = ipv4_udp([203, 0, 113, 7], 853, b"dot");
    assert_eq!(at(&mut session, &dot, NOW).egress, Egress::Drop);
    let dot_tcp = ipv4_tcp([203, 0, 113, 7], 853, b"dot");
    assert_eq!(at(&mut session, &dot_tcp, NOW).egress, Egress::Drop);

    let doh = ipv4_tcp([1, 1, 1, 1], 443, &tls_hello("dns.example"));
    assert_eq!(at(&mut session, &doh, NOW).egress, Egress::Drop);

    // Inside a live encrypted tunnel, STUN/TURN cannot leak the user's real IP.
    let stun = ipv4_udp([203, 0, 113, 8], 3478, b"stun");
    assert!(matches!(
        at(&mut session, &stun, NOW).egress,
        Egress::Upstream { .. }
    ));
    let stun_alt = ipv4_udp([203, 0, 113, 8], 19302, b"stun");
    assert!(matches!(
        at(&mut session, &stun_alt, NOW).egress,
        Egress::Upstream { .. }
    ));

    // Without an encrypted tunnel (local-direct or tunnel down), STUN stays dropped.
    let mut local = open(false);
    allow_unresolved(&mut local);
    require_vpn(&mut local);
    local.note_runtime(&admitted_local());
    assert_eq!(at(&mut local, &stun, NOW).egress, Egress::Drop);
    assert_eq!(at(&mut local, &stun_alt, NOW).egress, Egress::Drop);

    let ordinary = ipv4_udp([203, 0, 113, 9], 9, b"ok");
    assert!(matches!(
        at(&mut session, &ordinary, NOW).egress,
        Egress::Upstream { .. }
    ));

    session.block_name("blocked.example");
    let blocked = ipv4_tcp([8, 8, 8, 8], 443, &tls_hello("blocked.example"));
    let decision = at(&mut session, &blocked, NOW);
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    assert_eq!(decision.bypass, BypassKind::Unspecified);
}

#[test]
fn lock_private_dns_keeps_the_dns_only_reason() {
    let mut session = open(false);
    let mut policy = session.policy().clone();
    policy.mode = i32::from(NetworkMode::DnsOnly);
    session.set_policy(policy);
    let mut protections = *session.protections();
    protections.require_vpn = true;
    protections.lock_private_dns = true;
    session.set_protections(protections);

    let packet = ipv4_udp([203, 0, 113, 8], 9, b"out");
    let decision = at(&mut session, &packet, 1);
    assert_eq!(decision.egress, Egress::Drop);
    assert_eq!(session.health(1).degraded_reason, DNS_ONLY_REASON);
}

#[test]
fn private_dns_on_keeps_the_selected_route() {
    let udp = ipv4_udp([203, 0, 113, 9], 9, b"ok");
    let tcp = ipv4_tcp([203, 0, 113, 9], 80, b"ok");

    let mut local = open(false);
    allow_unresolved(&mut local);
    require_vpn(&mut local);
    local.note_runtime(&admitted_local());
    local.note_private_dns(true, NOW);
    assert_eq!(local.health(NOW).running_mode(), NetworkMode::FullVpn);
    assert_eq!(local.health(NOW).degraded_reason, "");
    assert_eq!(local.private_dns_tampers().len(), 1);
    assert!(matches!(
        at(&mut local, &udp, NOW).egress,
        Egress::Relay { .. }
    ));
    assert!(matches!(
        at(&mut local, &tcp, NOW).egress,
        Egress::Relay { .. }
    ));

    let mut dns_local = open(false);
    allow_unresolved(&mut dns_local);
    require_vpn(&mut dns_local);
    dns_only(&mut dns_local);
    dns_local.note_runtime(&admitted_local());
    assert_eq!(dns_local.health(NOW).running_mode(), NetworkMode::DnsOnly);
    assert!(matches!(
        at(&mut dns_local, &udp, NOW).egress,
        Egress::Relay { .. }
    ));
    assert!(matches!(
        at(&mut dns_local, &tcp, NOW).egress,
        Egress::Relay { .. }
    ));

    let mut tunneled = locked_tunnel("0.0.0.0/0");
    tunneled.note_private_dns(true, NOW);
    assert_eq!(tunneled.health(NOW).running_mode(), NetworkMode::FullVpn);
    assert_eq!(tunneled.health(NOW).degraded_reason, "");
    let sealed = at(&mut tunneled, &udp, NOW);
    assert!(matches!(sealed.egress, Egress::Upstream { .. }));
    assert!(!matches!(
        sealed.egress,
        Egress::Straight { .. } | Egress::Drop | Egress::Relay { .. }
    ));

    let mut dns_tunnel = locked_tunnel("0.0.0.0/0");
    dns_only(&mut dns_tunnel);
    assert_eq!(dns_tunnel.health(NOW).running_mode(), NetworkMode::DnsOnly);
    let dns_sealed = at(&mut dns_tunnel, &udp, NOW);
    assert!(matches!(dns_sealed.egress, Egress::Upstream { .. }));
    assert!(!matches!(
        dns_sealed.egress,
        Egress::Straight { .. } | Egress::Drop | Egress::Relay { .. }
    ));

    let mut failed = open(false);
    allow_unresolved(&mut failed);
    require_vpn(&mut failed);
    failed.note_runtime(&failed_private_route());
    failed.note_private_dns(true, NOW);
    assert_eq!(failed.health(NOW).running_mode(), NetworkMode::FullVpn);
    let dropped = at(&mut failed, &udp, NOW);
    assert_eq!(dropped.egress, Egress::Drop);
    assert!(!matches!(
        dropped.egress,
        Egress::Relay { .. } | Egress::Straight { .. }
    ));

    let mut dns_failed = open(false);
    allow_unresolved(&mut dns_failed);
    require_vpn(&mut dns_failed);
    dns_only(&mut dns_failed);
    dns_failed.note_runtime(&failed_private_route());
    let dns_dropped = at(&mut dns_failed, &udp, NOW);
    assert_eq!(dns_dropped.egress, Egress::Drop);
    assert!(!matches!(
        dns_dropped.egress,
        Egress::Relay { .. } | Egress::Straight { .. }
    ));
}

fn dns_only(session: &mut Session) {
    let mut policy = session.policy().clone();
    policy.mode = i32::from(NetworkMode::DnsOnly);
    session.set_policy(policy);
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

fn failed_private_route() -> NetworkRuntimeState {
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

#[test]
fn delete_forgets_the_tunnel_key_and_the_id_imports_again() {
    let mut session = open(false);
    let secret = [9_u8; 32];
    let text = wg_text(secret, &[(public_of([2; 32]), "192.0.2.1:51820", 0)]);
    import(&mut session, "a", &text, 1, None);
    assert!(session.list().iter().any(|tunnel| {
        tunnel
            .wireguard
            .as_ref()
            .is_some_and(|config| config.private_key == secret)
    }));
    session.delete("a", 2, None).unwrap();
    assert_eq!(session.list().len(), 0);
    let encoded = b64(&secret);
    assert!(!format!("{:?}", session.list()).contains(&encoded));
    let err = session.delete("a", 3, None).unwrap_err();
    let rendered = format!("{err} {err:?}");
    assert!(!rendered.contains(&encoded));
    import(&mut session, "a", &text, 4, None);
    assert_eq!(session.list().len(), 1);
    assert!(session.list().iter().any(|tunnel| {
        tunnel
            .wireguard
            .as_ref()
            .is_some_and(|config| config.private_key == secret)
    }));
}

#[test]
fn two_blocked_queries_do_not_leave_both_names_readable() {
    // privacy.rs keeps no name history. health and last_bypass hold no query names.
    let mut session = open(false);
    session.block_name("alpha-lock.example");
    session.block_name("beta-lock.example");
    let first = ipv4_udp([8, 8, 8, 8], 53, &a_query("alpha-lock.example"));
    at(&mut session, &first, 1);
    let second = ipv4_udp([1, 1, 1, 1], 53, &a_query("beta-lock.example"));
    at(&mut session, &second, 2);

    let health = format!("{:?}", session.health(2));
    let bypass = format!("{:?}", session.last_bypass());
    assert!(!health.contains("alpha-lock.example"));
    assert!(!bypass.contains("alpha-lock.example"));
    assert!(!(health.contains("alpha-lock.example") && health.contains("beta-lock.example")));
    assert!(!(bypass.contains("alpha-lock.example") && bypass.contains("beta-lock.example")));
}
