use std::net::{IpAddr, SocketAddr};
use std::thread;
use std::time::Duration;

use boringtun::noise::{Tunn, TunnResult};
use lockin_proto::network::v1::{
    DesiredSwitch, ObservedEgress, ProfileHoldKind, ResolverHealth, RouteUsability,
};

use super::support::{b64, handshake, import, open, public_of, server_for};
use crate::coord::{
    CapturePlatform, CaptureStart, Coordinator, HopProtocol, HopStart, SavedDesire,
};
use crate::session::EndpointTrigger;
use crate::{PollSend, Session, UpstreamRead};

const CLIENT: [u8; 32] = [4; 32];
const SERVER: [u8; 32] = [5; 32];
const NOW: i64 = 10_000;

#[test]
fn timer_packet_leaves_route_facts_unchanged() {
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut session = open(false);
    let text = wg(CLIENT, public_of(SERVER), "0.0.0.0/0", 1);
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake(&mut session, &mut server, from, NOW);
    assert_eq!(session.take_facts(NOW), vec!["handshake".to_owned()]);
    let connected = session.health(NOW).upstream_connected;
    let handshake_at = session.health(NOW).last_handshake_unix_ms;
    assert!(connected);
    assert_eq!(handshake_at, NOW);

    let mut scratch = [0_u8; 2048];
    let (len, endpoint) = timer_datagram(&mut session, NOW, &mut scratch);
    assert_eq!(endpoint, from);
    assert!(len >= 4);
    assert_eq!(u32::from_le_bytes(scratch[..4].try_into().unwrap()), 4);
    assert_eq!(session.take_facts(NOW), Vec::<String>::new());
    assert_eq!(session.health(NOW).upstream_connected, connected);
    assert_eq!(session.health(NOW).last_handshake_unix_ms, handshake_at);
}

#[test]
fn inbound_source_outside_allowed_ips_is_dropped() {
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut session = open(false);
    let text = wg(CLIENT, public_of(SERVER), "10.8.0.0/24", 0);
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake_back(&mut session, &mut server, from, NOW);
    let rx = session.peer_stats()[0].rx_bytes;

    let mut scratch = [0_u8; 2048];
    let outside = ipv4([10, 9, 0, 5], [10, 0, 0, 2], b"out");
    let sealed = seal(&mut server, &outside);
    assert_eq!(
        session
            .receive_upstream(from, &sealed, NOW, &mut scratch)
            .unwrap(),
        UpstreamRead::None
    );
    assert_eq!(session.peer_stats()[0].rx_bytes, rx);

    let inside = ipv4([10, 8, 0, 5], [10, 0, 0, 2], b"in");
    let sealed = seal(&mut server, &inside);
    match session
        .receive_upstream(from, &sealed, NOW, &mut scratch)
        .unwrap()
    {
        UpstreamRead::ToTun { len } => assert_eq!(&scratch[..len], inside.as_slice()),
        other => panic!("inside source was not delivered: {other:?}"),
    }
    assert!(session.peer_stats()[0].rx_bytes >= rx + u64::try_from(inside.len()).unwrap());
}

#[test]
fn non_active_peer_allowed_ips_judge_the_decrypting_peer() {
    let active_from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let other_from: SocketAddr = "192.0.2.2:51820".parse().unwrap();
    let other_key = [6_u8; 32];
    let mut session = open(false);
    let text = wg_two(
        CLIENT,
        (public_of(SERVER), "192.0.2.1:51820", "10.8.0.0/24", 0),
        (public_of(other_key), "192.0.2.2:51820", "10.9.0.0/24", 0),
    );
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();
    let mut active_server = server_for(CLIENT, SERVER);
    let mut other_server = server_for(CLIENT, other_key);
    handshake_back(&mut session, &mut active_server, active_from, NOW);
    handshake_at(&mut session, 1, &mut other_server, other_from, NOW);
    assert_eq!(session.active_peer_index(), Some(0));
    let active_rx = session.peer_stats()[0].rx_bytes;
    let other_rx = session.peer_stats()[1].rx_bytes;

    let mut scratch = [0_u8; 2048];
    let outside = ipv4([10, 8, 0, 5], [10, 0, 0, 2], b"out");
    let sealed = seal(&mut other_server, &outside);
    assert_eq!(
        session
            .receive_upstream(other_from, &sealed, NOW, &mut scratch)
            .unwrap(),
        UpstreamRead::None
    );
    assert_eq!(session.peer_stats()[0].rx_bytes, active_rx);
    assert_eq!(session.peer_stats()[1].rx_bytes, other_rx);

    let inside = ipv4([10, 9, 0, 5], [10, 0, 0, 2], b"in");
    let sealed = seal(&mut other_server, &inside);
    match session
        .receive_upstream(other_from, &sealed, NOW, &mut scratch)
        .unwrap()
    {
        UpstreamRead::ToTun { len } => assert_eq!(&scratch[..len], inside.as_slice()),
        other => panic!("inside source was not delivered: {other:?}"),
    }
    assert_eq!(session.peer_stats()[0].rx_bytes, active_rx);
    assert!(session.peer_stats()[1].rx_bytes >= other_rx + u64::try_from(inside.len()).unwrap());
    assert_eq!(session.active_peer_index(), Some(0));
}

#[test]
fn non_active_peer_timer_uses_that_tunn_and_leaves_route_facts() {
    let other_at: SocketAddr = "192.0.2.2:51820".parse().unwrap();
    let other_key = [7_u8; 32];
    let mut session = open(false);
    let text = wg_two(
        CLIENT,
        (public_of(SERVER), "192.0.2.1:51820", "0.0.0.0/0", 0),
        (public_of(other_key), "192.0.2.2:51820", "203.0.113.0/24", 1),
    );
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();
    assert_eq!(session.take_facts(NOW), Vec::<String>::new());
    let handshake_at = session.health(NOW).last_handshake_unix_ms;
    assert_eq!(handshake_at, 0);
    assert!(!session.health(NOW).upstream_connected);

    thread::sleep(Duration::from_millis(1500));
    let mut scratch = [0_u8; 2048];
    let PollSend::Datagram { len, endpoint } = session.poll(NOW, &mut scratch).unwrap() else {
        panic!("non-active peer timer did not queue a datagram");
    };
    assert_eq!(endpoint, other_at);
    assert!(len >= 4);
    let datagram = scratch[..len].to_vec();
    assert_eq!(u32::from_le_bytes(datagram[..4].try_into().unwrap()), 1);

    let mut owner = server_for(CLIENT, other_key);
    let mut active_server = server_for(CLIENT, SERVER);
    let mut buf = [0_u8; 2048];
    match owner.decapsulate(None, &datagram, &mut buf) {
        TunnResult::WriteToNetwork(_) => {}
        other => panic!("non-active peer rejected its timer packet: {other:?}"),
    }
    match active_server.decapsulate(None, &datagram, &mut buf) {
        TunnResult::Err(_) => {}
        other => panic!("active peer accepted the non-active timer packet: {other:?}"),
    }

    let facts = session.take_facts(NOW);
    assert_eq!(facts, Vec::<String>::new());
    assert_eq!(session.health(NOW).last_handshake_unix_ms, handshake_at);
    assert!(!session.health(NOW).upstream_connected);
    assert_eq!(session.peer_stats()[0].last_handshake_unix_ms, 0);
    assert_eq!(session.peer_stats()[1].last_handshake_unix_ms, 0);
    assert_eq!(session.active_peer_index(), Some(0));
}

/// The unix clock stays on the handshake instant, so the older keepalive path is idle.
/// A datagram here was queued by boringtun's `update_timers`.
fn timer_datagram(session: &mut Session, now: i64, scratch: &mut [u8]) -> (usize, SocketAddr) {
    if let PollSend::Datagram { len, endpoint } = session.poll(now, scratch).unwrap() {
        return (len, endpoint);
    }
    thread::sleep(Duration::from_millis(1500));
    match session.poll(now, scratch).unwrap() {
        PollSend::Datagram { len, endpoint } => (len, endpoint),
        PollSend::Idle => panic!("update_timers did not queue a keepalive"),
    }
}

fn wg(private: [u8; 32], public: [u8; 32], allowed: &str, keepalive: i32) -> String {
    format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.0.0.2/32\n\n[Peer]\nPublicKey = {}\nEndpoint = 192.0.2.1:51820\nAllowedIPs = {allowed}\nPersistentKeepalive = {keepalive}\n",
        b64(&private),
        b64(&public),
    )
}

fn wg_two(
    private: [u8; 32],
    first: ([u8; 32], &str, &str, i32),
    second: ([u8; 32], &str, &str, i32),
) -> String {
    format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.0.0.2/32\n\n[Peer]\nPublicKey = {}\nEndpoint = {}\nAllowedIPs = {}\nPersistentKeepalive = {}\n\n[Peer]\nPublicKey = {}\nEndpoint = {}\nAllowedIPs = {}\nPersistentKeepalive = {}\n",
        b64(&private),
        b64(&first.0),
        first.1,
        first.2,
        first.3,
        b64(&second.0),
        second.1,
        second.2,
        second.3,
    )
}

fn handshake_at(
    session: &mut Session,
    index: usize,
    server: &mut Tunn,
    from: SocketAddr,
    now: i64,
) {
    let mut scratch = [0_u8; 2048];
    let init = match session
        .live
        .as_mut()
        .unwrap()
        .tunn_mut(index)
        .format_handshake_initiation(&mut scratch, false)
    {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("initiation: {other:?}"),
    };
    let mut server_buf = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut server_buf) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("server did not answer the handshake: {other:?}"),
    };
    let read = session
        .receive_upstream(from, &response, now, &mut scratch)
        .unwrap();
    let UpstreamRead::ToPeer { len, .. } = read else {
        panic!("expected the handshake keepalive, got {read:?}");
    };
    let keepalive = scratch[..len].to_vec();
    if let TunnResult::Err(err) = server.decapsulate(None, &keepalive, &mut server_buf) {
        panic!("server did not take the keepalive: {err:?}");
    }
}

/// Completes the handshake and gives the server a session it can encapsulate from.
fn handshake_back(session: &mut Session, server: &mut Tunn, from: SocketAddr, now: i64) {
    let mut scratch = [0_u8; 2048];
    let PollSend::Datagram { len, .. } = session.poll(now, &mut scratch).unwrap() else {
        panic!("expected handshake initiation");
    };
    let init = scratch[..len].to_vec();
    let mut server_buf = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut server_buf) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("server did not answer the handshake: {other:?}"),
    };
    let read = session
        .receive_upstream(from, &response, now, &mut scratch)
        .unwrap();
    let UpstreamRead::ToPeer { len, .. } = read else {
        panic!("expected the handshake keepalive, got {read:?}");
    };
    let keepalive = scratch[..len].to_vec();
    if let TunnResult::Err(err) = server.decapsulate(None, &keepalive, &mut server_buf) {
        panic!("server did not take the keepalive: {err:?}");
    }
}

fn seal(server: &mut Tunn, packet: &[u8]) -> Vec<u8> {
    let mut buf = [0_u8; 2048];
    match server.encapsulate(packet, &mut buf) {
        TunnResult::WriteToNetwork(out) => out.to_vec(),
        other => panic!("server did not encapsulate: {other:?}"),
    }
}

#[test]
fn hostname_endpoint_is_resolved_again_after_a_network_change() {
    let mut session = open_endpoint("vpn.example=192.0.2.1:51820");
    assert_eq!(session.peer_stats()[0].endpoint, "192.0.2.1:51820");
    let mut asked = String::new();
    let updated = session.refresh_endpoint(EndpointTrigger::NetworkChange, |host| {
        asked = host.to_owned();
        Some(IpAddr::from([203, 0, 113, 50]))
    });
    assert!(updated);
    assert_eq!(asked, "vpn.example");
    assert_eq!(session.peer_stats()[0].endpoint, "203.0.113.50:51820");
    assert_eq!(session.peer_stats()[1].endpoint, "192.0.2.2:51820");
    assert_eq!(session.active_peer_index(), Some(0));
}

#[test]
fn numeric_endpoint_is_not_resolved() {
    let mut session = open_endpoint("192.0.2.1:51820");
    let mut calls = 0;
    let updated = session.refresh_endpoint(EndpointTrigger::NetworkChange, |_| {
        calls += 1;
        Some(IpAddr::from([203, 0, 113, 50]))
    });
    assert!(!updated);
    assert_eq!(calls, 0);
    assert_eq!(session.peer_stats()[0].endpoint, "192.0.2.1:51820");
    assert_eq!(session.selected_endpoint_host(), None);
}

#[test]
fn failed_resolve_does_not_verify_the_route_or_switch_to_local_direct() {
    let mut session = open_endpoint("vpn.example=192.0.2.1:51820");
    let coord = idle_coord();
    let before = snap(&coord);
    let mut calls = 0;
    let updated = session.refresh_endpoint(EndpointTrigger::PeerLost, |host| {
        calls += 1;
        assert_eq!(host, "vpn.example");
        None
    });
    assert!(!updated);
    assert_eq!(calls, 1);
    assert_eq!(session.peer_stats()[0].endpoint, "192.0.2.1:51820");
    assert_eq!(session.active_peer_index(), Some(0));
    assert_eq!(snap(&coord), before);
    assert_ne!(route_of(&coord), RouteUsability::Verified);
    assert_ne!(egress_of(&coord), ObservedEgress::LocalDirect);
    assert_ne!(resolver_of(&coord), ResolverHealth::Ready);
    assert_eq!(hold_of(&coord), ProfileHoldKind::ManualDisconnect);
    assert!(
        coord
            .state()
            .intent
            .as_ref()
            .unwrap()
            .selected_profile
            .is_none()
    );
    assert!(
        session
            .take_facts(NOW)
            .iter()
            .all(|fact| fact != "dns_ready")
    );
}

fn open_endpoint(endpoint: &str) -> Session {
    let mut session = open(false);
    let text = format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.0.0.2/32\n\n[Peer]\nPublicKey = {}\nEndpoint = {endpoint}\nAllowedIPs = 0.0.0.0/0\nPersistentKeepalive = 25\n\n[Peer]\nPublicKey = {}\nEndpoint = 192.0.2.2:51820\nAllowedIPs = 10.0.0.0/8\n",
        b64(&CLIENT),
        b64(&public_of(SERVER)),
        b64(&public_of([6; 32])),
    );
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();
    session
}

struct IdlePlatform;

impl CapturePlatform for IdlePlatform {
    fn establish(&mut self, _generation: u64) -> CaptureStart {
        CaptureStart::Failed
    }

    fn teardown(&mut self, _generation: u64) {}
}

struct IdleHop;

impl HopProtocol for IdleHop {
    fn connect(&mut self, _generation: u64, _tunnel_id: &str, _hop_revision: u64) -> HopStart {
        HopStart::Failed
    }

    fn disconnect(&mut self, _generation: u64) {}
}

fn idle_coord() -> Coordinator<IdlePlatform, IdleHop> {
    let mut coord = Coordinator::new(1, IdlePlatform, IdleHop);
    coord.replay_saved(
        &SavedDesire {
            networking: DesiredSwitch::Disabled,
            hold: ProfileHoldKind::ManualDisconnect,
            ..SavedDesire::default()
        },
        "hold",
        1,
        NOW,
    );
    coord
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snap {
    route: i32,
    egress: i32,
    resolver: i32,
    hold: i32,
}

fn snap(coord: &Coordinator<IdlePlatform, IdleHop>) -> Snap {
    let intent = coord.state().intent.as_ref().expect("intent");
    Snap {
        route: coord.state().route_usability,
        egress: coord.state().egress,
        resolver: coord.state().resolver_health,
        hold: intent.profile_hold,
    }
}

fn route_of(coord: &Coordinator<IdlePlatform, IdleHop>) -> RouteUsability {
    RouteUsability::try_from(coord.state().route_usability).unwrap_or(RouteUsability::Unspecified)
}

fn egress_of(coord: &Coordinator<IdlePlatform, IdleHop>) -> ObservedEgress {
    ObservedEgress::try_from(coord.state().egress).unwrap_or(ObservedEgress::Unspecified)
}

fn resolver_of(coord: &Coordinator<IdlePlatform, IdleHop>) -> ResolverHealth {
    ResolverHealth::try_from(coord.state().resolver_health).unwrap_or(ResolverHealth::Unspecified)
}

fn hold_of(coord: &Coordinator<IdlePlatform, IdleHop>) -> ProfileHoldKind {
    ProfileHoldKind::try_from(coord.state().intent.as_ref().expect("intent").profile_hold)
        .unwrap_or(ProfileHoldKind::Unspecified)
}

fn ipv4(src: [u8; 4], dst: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let total = 28 + payload.len();
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&src);
    packet[16..20].copy_from_slice(&dst);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&9_u16.to_be_bytes());
    packet[24..26].copy_from_slice(&u16::try_from(8 + payload.len()).unwrap().to_be_bytes());
    packet[28..].copy_from_slice(payload);
    packet
}

#[test]
fn force_handshake_triggers_immediate_initiation_without_waiting_for_interval() {
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut session = open(false);
    let text = wg(CLIENT, public_of(SERVER), "0.0.0.0/0", 25);
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();

    let mut scratch = [0_u8; 2048];
    let first = session.poll(NOW, &mut scratch).unwrap();
    assert!(matches!(first, PollSend::Datagram { endpoint, .. } if endpoint == from));
    assert_eq!(u32::from_le_bytes(scratch[..4].try_into().unwrap()), 1);

    // Without force_handshake, an immediate poll 50ms later is suppressed by the 5s backoff.
    assert!(matches!(
        session.poll(NOW + 50, &mut scratch).unwrap(),
        PollSend::Idle
    ));

    // After an underlay rebind, force_handshake immediately emits a fresh initiation.
    session.force_handshake();
    let forced = session.poll(NOW + 100, &mut scratch).unwrap();
    assert!(matches!(forced, PollSend::Datagram { endpoint, .. } if endpoint == from));
    assert_eq!(u32::from_le_bytes(scratch[..4].try_into().unwrap()), 1);
}

#[test]
fn server_initiated_handshake_updates_last_handshake_timestamp() {
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut session = open(false);
    let text = wg(CLIENT, public_of(SERVER), "0.0.0.0/0", 25);
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake(&mut session, &mut server, from, NOW);
    assert_eq!(session.health(NOW).last_handshake_unix_ms, NOW);

    // Server initiates a fresh handshake (rekey) at NOW + 60_000.
    let mut server_init = [0_u8; 2048];
    let init_len = match server.format_handshake_initiation(&mut server_init, false) {
        TunnResult::WriteToNetwork(bytes) => bytes.len(),
        other => panic!("server init failed: {other:?}"),
    };
    let mut scratch = [0_u8; 2048];
    let reply = session
        .receive_upstream(from, &server_init[..init_len], NOW + 60_000, &mut scratch)
        .unwrap();
    assert!(matches!(reply, UpstreamRead::ToPeer { endpoint, .. } if endpoint == from));
    assert_eq!(
        u32::from_le_bytes(scratch[..4].try_into().unwrap()),
        2,
        "client should reply with handshake response"
    );
    assert_eq!(
        session.health(NOW + 60_000).last_handshake_unix_ms,
        NOW + 60_000,
        "server-initiated handshake must update last_handshake_unix_ms"
    );
    assert!(session.health(NOW + 60_000).upstream_connected);
}

#[test]
fn cookie_reply_clears_backoff_for_immediate_retry() {
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut session = open(false);
    let text = wg(CLIENT, public_of(SERVER), "0.0.0.0/0", 25);
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();

    let mut scratch = [0_u8; 2048];
    let first = session.poll(NOW, &mut scratch).unwrap();
    let PollSend::Datagram { len, .. } = first else {
        panic!("expected initial handshake initiation");
    };
    let init = scratch[..len].to_vec();

    // Synthesize a WireGuard Cookie Reply (type 3, 64 bytes) from a rate-limiting server
    // using boringtun's own rate limiter cookie generator via a server Tunn under load.
    let rate_limiter = boringtun::noise::rate_limiter::RateLimiter::new(
        &boringtun::x25519::PublicKey::from(public_of(SERVER)),
        0,
    );
    let mut cookie_buf = [0_u8; 128];
    let cookie_len = match rate_limiter.verify_packet(Some(from.ip()), &init, &mut cookie_buf) {
        Err(TunnResult::WriteToNetwork(bytes)) => bytes.len(),
        other => panic!("expected cookie reply from rate limiter: {other:?}"),
    };
    assert_eq!(
        u32::from_le_bytes(cookie_buf[..4].try_into().unwrap()),
        3,
        "must be WireGuard Cookie Reply"
    );

    let read = session
        .receive_upstream(from, &cookie_buf[..cookie_len], NOW + 20, &mut scratch)
        .unwrap();
    assert_eq!(read, UpstreamRead::None);

    // Immediately polling 10ms later should send the cookie-authenticated handshake retry
    // instead of stalling for 5 seconds.
    let retry = session.poll(NOW + 30, &mut scratch).unwrap();
    assert!(matches!(retry, PollSend::Datagram { endpoint, .. } if endpoint == from));
    assert_eq!(u32::from_le_bytes(scratch[..4].try_into().unwrap()), 1);
}

#[test]
fn stale_round_robin_sibling_initiation_cannot_hijack_active_endpoint() {
    let active: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let sibling: SocketAddr = "192.0.2.2:51820".parse().unwrap();
    let mut session = open(false);
    let text = wg(CLIENT, public_of(SERVER), "0.0.0.0/0", 25);
    import(&mut session, "a", &text, NOW, None);
    session.activate("a", NOW, None).unwrap();

    // Establish a live handshake with the active server.
    let mut active_server = server_for(CLIENT, SERVER);
    handshake_back(&mut session, &mut active_server, active, NOW);
    assert_eq!(session.peer_stats()[0].endpoint, active.to_string());
    assert_eq!(session.health(NOW).last_handshake_unix_ms, NOW);

    // A second server in the same cluster (same WireGuard keypair) sends a
    // Type 1 Handshake Initiation 15 seconds later from a different IP.
    let mut sibling_server = server_for(CLIENT, SERVER);
    let mut sibling_init = [0_u8; 2048];
    let init_len = match sibling_server.format_handshake_initiation(&mut sibling_init, false) {
        TunnResult::WriteToNetwork(bytes) => bytes.len(),
        other => panic!("sibling init failed: {other:?}"),
    };
    let mut scratch = [0_u8; 2048];
    let ignored = session
        .receive_upstream(
            sibling,
            &sibling_init[..init_len],
            NOW + 15_000,
            &mut scratch,
        )
        .unwrap();
    assert_eq!(
        ignored,
        UpstreamRead::None,
        "packets from a different IP must be ignored rather than replying and hijacking the peer"
    );
    assert_eq!(session.peer_stats()[0].endpoint, active.to_string());
    assert_eq!(session.health(NOW + 15_000).last_handshake_unix_ms, NOW);

    // Existing traffic from the active server continues decrypting without disruption.
    let payload = ipv4([1, 1, 1, 1], [10, 0, 0, 2], b"still-live");
    let sealed = seal(&mut active_server, &payload);
    match session
        .receive_upstream(active, &sealed, NOW + 15_100, &mut scratch)
        .unwrap()
    {
        UpstreamRead::ToTun { len } => assert_eq!(&scratch[..len], payload.as_slice()),
        other => panic!("active server traffic broke after ignored sibling init: {other:?}"),
    }
}
