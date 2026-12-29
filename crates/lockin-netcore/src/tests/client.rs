use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use boringtun::noise::{Tunn, TunnResult};
use lockin_proto::network::v1::{
    BypassKind, FlowOutcome, OnDemandAction, OnDemandFacts, OnDemandMode, OnDemandRules,
    OnDemandTransport,
};

use super::support::{
    a_query, a_response, allow_unresolved, b64, handshake, import, ipv4_tcp, ipv4_udp, open,
    public_of, server_for, tls_hello, wg_text,
};
use crate::demand::{self, Action, Mode};
use crate::error::Error;
use crate::route::{Route, is_lan, longest_peer, parse_prefix, prefixes};
use crate::{Egress, PacketDecision, PollSend, Session};

const CLIENT: [u8; 32] = [4; 32];
const SERVER: [u8; 32] = [5; 32];
const OTHER: [u8; 32] = [6; 32];
const EXIT_CLIENT: [u8; 32] = [7; 32];
const EXIT_SERVER: [u8; 32] = [8; 32];

#[test]
fn overlapping_cidrs_pick_the_longest_prefix() {
    let v4 = [
        route("10.0.0.0/8", 0),
        route("10.1.0.0/16", 1),
        route("10.1.2.0/24", 2),
        route("10.1.2.0/24", 3),
    ];
    assert_eq!(longest_peer(ip4([10, 1, 2, 9]), &v4), Some(2));
    assert_eq!(longest_peer(ip4([10, 1, 3, 1]), &v4), Some(1));
    assert_eq!(longest_peer(ip4([10, 2, 0, 1]), &v4), Some(0));
    assert_eq!(longest_peer(ip4([11, 0, 0, 1]), &v4), None);
    let host = [route("10.1.2.3", 7)];
    assert_eq!(longest_peer(ip4([10, 1, 2, 3]), &host), Some(7));
    assert_eq!(longest_peer(ip4([10, 1, 2, 4]), &host), None);

    let v6 = [route("2001:db8::/32", 0), route("2001:db8:1::/48", 1)];
    assert_eq!(longest_peer(parse_ip("2001:db8:1::5"), &v6), Some(1));
    assert_eq!(longest_peer(parse_ip("2001:db8:2::1"), &v6), Some(0));
    assert_eq!(longest_peer(parse_ip("2001:db9::1"), &v6), None);
    assert!(parse_prefix("::1").is_some_and(|prefix| prefix.len == 128));
    assert!(parse_prefix("nope").is_none());

    let defaults = prefixes(&[]);
    assert!(
        defaults
            .iter()
            .any(|prefix| prefix.len == 0 && prefix.addr.is_ipv4())
    );
    assert!(
        defaults
            .iter()
            .any(|prefix| prefix.len == 0 && prefix.addr.is_ipv6())
    );
    let routes: Vec<Route> = defaults
        .iter()
        .copied()
        .map(|prefix| Route { prefix, peer: 4 })
        .collect();
    assert_eq!(longest_peer(ip4([8, 8, 8, 8]), &routes), Some(4));
    assert_eq!(longest_peer(parse_ip("2001:db9::1"), &routes), Some(4));
    assert_eq!(
        longest_peer(parse_ip("::1"), &[route("10.0.0.0/8", 1)]),
        None
    );
}

#[test]
fn lan_covers_rfc1918_link_local_and_multicast() {
    assert!(is_lan(ip4([10, 255, 255, 255])));
    assert!(is_lan(ip4([172, 16, 0, 0])));
    assert!(is_lan(ip4([172, 31, 255, 255])));
    assert!(!is_lan(ip4([172, 15, 255, 255])));
    assert!(!is_lan(ip4([172, 32, 0, 0])));
    assert!(is_lan(ip4([192, 168, 1, 1])));
    assert!(!is_lan(ip4([192, 169, 1, 1])));
    assert!(is_lan(ip4([169, 254, 1, 1])));
    assert!(!is_lan(ip4([169, 255, 0, 1])));
    assert!(is_lan(ip4([224, 0, 0, 1])));
    assert!(is_lan(ip4([239, 255, 255, 255])));
    assert!(!is_lan(ip4([223, 255, 255, 255])));
    assert!(!is_lan(ip4([8, 8, 8, 8])));
    assert!(is_lan(parse_ip("fe80::1")));
    assert!(is_lan(parse_ip("febf::1")));
    assert!(!is_lan(parse_ip("fec0::1")));
    assert!(is_lan(parse_ip("ff02::1")));
    assert!(!is_lan(parse_ip("fd00::1")));
    assert!(!is_lan(parse_ip("2001:db8::1")));
}

#[test]
fn allowed_ips_route_v4_and_v6_and_default_when_empty() {
    let mut session = boot(Some("10.0.0.0/8, 2001:db8::/32"));
    let inside_v4 = ipv4_udp([10, 1, 2, 3], 9, b"in");
    let outside_v4 = ipv4_udp([11, 0, 0, 1], 9, b"out");
    assert!(upstream(&mut session, &inside_v4));
    assert!(straight(&mut session, &outside_v4));
    let inside_v6 = ipv6_udp(octets(0x2001, 0x0db8), 9, b"in");
    let outside_v6 = ipv6_udp(octets(0x2001, 0x0db9), 9, b"out");
    assert!(upstream(&mut session, &inside_v6));
    assert!(straight(&mut session, &outside_v6));
    set_vpn(&mut session, true);
    assert_eq!(send(&mut session, 1, &outside_v4).egress, Egress::Drop);
    assert!(upstream(&mut session, &inside_v4));
    assert_eq!(send(&mut session, 1, &outside_v6).egress, Egress::Drop);

    let mut defaults = boot(None);
    assert!(upstream(&mut defaults, &outside_v4));
    assert!(upstream(&mut defaults, &outside_v6));
}

#[test]
fn handshake_drop_stays_on_tunnel_traffic_only() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    let text = wg_allowed(
        CLIENT,
        public_of(SERVER),
        "192.0.2.1:51820",
        Some("10.0.0.0/8"),
    );
    import(&mut session, "a", &text, 1, None);
    session.set_hops(&["a"], 1).unwrap();
    let inside = ipv4_udp([10, 1, 1, 1], 9, b"in");
    let outside = ipv4_udp([11, 0, 0, 1], 9, b"out");
    let held = send_at(&mut session, 1, &inside, 2);
    assert_eq!(held.egress, Egress::Drop);
    assert_eq!(held.bypass, BypassKind::VpnDown);
    assert!(matches!(
        send_at(&mut session, 1, &outside, 2).egress,
        Egress::Straight { .. }
    ));
}

#[test]
fn exclude_and_include_split_apps_and_block_uid_still_drops() {
    let mut session = boot(Some("0.0.0.0/0"));
    let packet = ipv4_udp([203, 0, 113, 9], 9, b"app");
    session.exclude_uid(4);
    assert!(straight_uid(&mut session, 4, &packet));
    assert!(upstream_uid(&mut session, 5, &packet));
    session.unexclude_uid(4);
    assert!(upstream_uid(&mut session, 4, &packet));

    session.set_included_uids(&[7, 9]);
    session.exclude_uid(7);
    assert!(straight_uid(&mut session, 7, &packet));
    assert!(upstream_uid(&mut session, 9, &packet));
    assert!(straight_uid(&mut session, 8, &packet));

    set_vpn(&mut session, true);
    assert_eq!(send(&mut session, 7, &packet).egress, Egress::Drop);
    assert_eq!(send(&mut session, 8, &packet).egress, Egress::Drop);
    assert!(upstream_uid(&mut session, 9, &packet));
    session.block_uid(9);
    let blocked = send(&mut session, 9, &packet);
    assert_eq!(blocked.outcome, FlowOutcome::Blocked);
    assert_eq!(blocked.egress, Egress::Drop);
}

#[test]
fn domain_allow_uses_suffixes_and_keeps_the_block_list() {
    let mut session = open(false);
    session.block_name("stay.example");
    session.set_domain_allow_mode(true);
    assert!(session.name_blocked("stay.example"));
    session.allow_name("ok.example");
    session.allow_name("both.example");
    session.block_name("both.example");

    assert_eq!(
        sni(&mut session, "ok.example").outcome,
        FlowOutcome::Allowed
    );
    assert_eq!(
        sni(&mut session, "a.ok.example").outcome,
        FlowOutcome::Allowed
    );
    assert_eq!(
        sni(&mut session, "other.example").outcome,
        FlowOutcome::Blocked
    );
    assert_eq!(
        sni(&mut session, "notok.example").outcome,
        FlowOutcome::Blocked
    );
    assert_eq!(
        sni(&mut session, "both.example").outcome,
        FlowOutcome::Blocked
    );
    assert_eq!(
        sni(&mut session, "stay.example").outcome,
        FlowOutcome::Blocked
    );

    let mut dns = [0_u8; 512];
    session
        .take_upstream_dns(&a_response("ok.example", [9, 9, 9, 9], 30), 1_000, &mut dns)
        .unwrap();
    session
        .take_upstream_dns(&a_response("no.example", [9, 9, 9, 8], 30), 1_000, &mut dns)
        .unwrap();
    let remembered = ipv4_udp([9, 9, 9, 9], 9, b"ok");
    let denied = ipv4_udp([9, 9, 9, 8], 9, b"no");
    assert_eq!(
        send_at(&mut session, 1, &remembered, 1_000).outcome,
        FlowOutcome::Allowed
    );
    assert_eq!(
        send_at(&mut session, 1, &denied, 1_000).outcome,
        FlowOutcome::Blocked
    );

    session.set_domain_allow_mode(false);
    assert!(session.name_blocked("stay.example"));
    assert_eq!(
        sni(&mut session, "other.example").outcome,
        FlowOutcome::Allowed
    );
    assert_eq!(
        sni(&mut session, "stay.example").outcome,
        FlowOutcome::Blocked
    );
    session.set_allow_names(&["fresh.example".to_owned()]);
    assert!(session.name_blocked("stay.example"));
    assert!(session.name_blocked("both.example"));
}

#[test]
fn lan_bypass_skips_encapsulation_except_dns_and_lockdown() {
    let mut session = boot(Some("0.0.0.0/0, ::/0"));
    session.set_lan_bypass(true);
    for dest in [
        [10, 1, 1, 1],
        [192, 168, 5, 5],
        [172, 16, 0, 1],
        [169, 254, 1, 1],
        [224, 0, 0, 1],
    ] {
        assert!(straight(&mut session, &ipv4_udp(dest, 80, b"lan")));
    }
    assert!(straight(&mut session, &ipv6_udp(fe80(), 80, b"lan")));
    assert!(straight(&mut session, &ipv6_udp(ff02(), 80, b"lan")));
    assert!(upstream(
        &mut session,
        &ipv4_udp([203, 0, 113, 9], 80, b"wan")
    ));
    assert!(upstream(
        &mut session,
        &ipv6_udp(octets(0x2001, 0x0db8), 80, b"wan")
    ));
    let tcp_dns = ipv4_tcp([192, 168, 5, 5], 53, b"dns");
    assert!(upstream(&mut session, &tcp_dns));
    let udp_dns = ipv4_udp([192, 168, 5, 5], 53, &a_query("ok.example"));
    assert_eq!(send(&mut session, 1, &udp_dns).egress, Egress::ForwardDns);

    set_vpn(&mut session, true);
    assert!(upstream(&mut session, &ipv4_udp([10, 1, 1, 1], 80, b"lan")));

    let mut narrow = boot(Some("203.0.113.0/24"));
    narrow.set_lan_bypass(true);
    set_vpn(&mut narrow, true);
    assert_eq!(
        send(&mut narrow, 1, &ipv4_udp([192, 168, 1, 1], 80, b"lan")).egress,
        Egress::Drop
    );
    assert!(upstream(
        &mut narrow,
        &ipv4_udp([203, 0, 113, 9], 80, b"wan")
    ));
}

#[test]
fn one_hop_matches_single_encapsulation() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    let text = wg_allowed(
        CLIENT,
        public_of(SERVER),
        "192.0.2.1:51820",
        Some("0.0.0.0/0"),
    );
    import(&mut session, "entry", &text, 1, None);
    session.set_hops(&["entry"], 1).unwrap();
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake_hop(&mut session, 0, &mut server, from, 5_000);
    let packet = ipv4_udp([203, 0, 113, 9], 9, b"ping");
    let (decision, bytes) = drive(&mut session, 1, &packet, 6_000);
    let Egress::Upstream { endpoint, .. } = decision.egress else {
        panic!("expected upstream, got {decision:?}");
    };
    assert_eq!(endpoint, from);
    assert_eq!(peel(&mut server, &bytes), packet);
}

#[test]
fn multi_hop_enters_the_first_and_leaves_the_last() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    import_pair(&mut session, "entry", CLIENT, SERVER, "192.0.2.1:51820");
    import_pair(
        &mut session,
        "exit",
        EXIT_CLIENT,
        EXIT_SERVER,
        "192.0.2.2:51820",
    );
    session.set_hops(&["entry", "exit"], 1).unwrap();
    assert_eq!(
        session.set_hops(&["entry", "missing"], 1).unwrap_err(),
        Error::UnknownTunnel
    );
    assert_eq!(
        session.set_hops(&["entry", "entry"], 1).unwrap_err(),
        Error::BadConfig
    );
    assert_eq!(session.hop_ids(), ["entry", "exit"]);

    let entry_from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let exit_from: SocketAddr = "192.0.2.2:51820".parse().unwrap();
    let mut entry = server_for(CLIENT, SERVER);
    let mut exit = server_for(EXIT_CLIENT, EXIT_SERVER);
    handshake_hop(&mut session, 0, &mut entry, entry_from, 5_000);
    handshake_hop(&mut session, 1, &mut exit, exit_from, 5_000);
    let packet = ipv4_udp([203, 0, 113, 40], 9, b"ping");
    let (decision, bytes) = drive(&mut session, 1, &packet, 6_000);
    let Egress::Upstream { endpoint, .. } = decision.egress else {
        panic!("expected upstream, got {decision:?}");
    };
    assert_eq!(endpoint, entry_from);
    let middle = peel(&mut entry, &bytes);
    assert_ne!(middle, packet);
    let view = crate::packet::parse(&middle).expect("wrapped hop");
    assert_eq!(view.dest, IpAddr::from([192, 0, 2, 2]));
    assert_eq!(view.dst_port, 51820);
    let payload = view.payload.to_vec();
    assert_eq!(peel(&mut exit, &payload), packet);
}

#[test]
fn empty_hops_follow_the_active_tunnel() {
    let mut session = boot(Some("0.0.0.0/0"));
    let extra = wg_allowed(
        OTHER,
        public_of(EXIT_SERVER),
        "192.0.2.2:51820",
        Some("0.0.0.0/0"),
    );
    import(&mut session, "b", &extra, 1, None);
    session.set_hops(&["b"], 6_000).unwrap();
    let packet = ipv4_udp([203, 0, 113, 9], 9, b"x");
    let held = send(&mut session, 1, &packet);
    assert_eq!(held.bypass, BypassKind::VpnDown);
    session.set_hops(&[], 6_000).unwrap();
    assert_eq!(session.hop_ids().len(), 0);
    let decision = send(&mut session, 1, &packet);
    let Egress::Upstream { endpoint, .. } = decision.egress else {
        panic!("expected the active tunnel, got {decision:?}");
    };
    assert_eq!(endpoint, "192.0.2.1:51820".parse().unwrap());
}

#[test]
fn switching_hops_keeps_block_allow_and_resolver_state() {
    let mut session = open(false);
    session.block_name("stay.example");
    session.allow_name("keep.example");
    session.set_domain_allow_mode(true);
    let mut dns = [0_u8; 512];
    session
        .take_upstream_dns(
            &a_response("kept.example", [7, 7, 7, 7], 60),
            1_000,
            &mut dns,
        )
        .unwrap();
    assert_eq!(
        sni(&mut session, "keep.example").outcome,
        FlowOutcome::Allowed
    );
    assert_eq!(
        sni(&mut session, "a.keep.example").outcome,
        FlowOutcome::Allowed
    );
    assert_eq!(
        sni(&mut session, "no.example").outcome,
        FlowOutcome::Blocked
    );

    import_pair(&mut session, "entry", CLIENT, SERVER, "192.0.2.1:51820");
    import_pair(
        &mut session,
        "exit",
        EXIT_CLIENT,
        EXIT_SERVER,
        "192.0.2.2:51820",
    );
    session.set_hops(&["entry", "exit"], 1).unwrap();
    assert!(session.name_blocked("stay.example"));
    assert_eq!(
        session.resolved_name(IpAddr::from([7, 7, 7, 7]), 1_000),
        Some("kept.example")
    );
    assert_eq!(
        sni(&mut session, "stay.example").outcome,
        FlowOutcome::Blocked
    );
    assert_eq!(
        sni(&mut session, "no.example").outcome,
        FlowOutcome::Blocked
    );
    session.set_hops(&[], 2).unwrap();
    assert_eq!(
        session.resolved_name(IpAddr::from([7, 7, 7, 7]), 2_000),
        Some("kept.example")
    );
    session.set_allow_names(&["fresh.example".to_owned()]);
    assert!(session.name_blocked("stay.example"));
}

#[test]
fn hop_failover_still_rotates_peers() {
    let mut session = open(false);
    let text = wg_text(
        CLIENT,
        &[
            (public_of(SERVER), "192.0.2.1:51820", 0),
            (public_of(OTHER), "192.0.2.2:51820", 0),
        ],
    );
    import(&mut session, "a", &text, 0, None);
    session.set_hops(&["a"], 0).unwrap();
    assert_eq!(session.hop_active_index(0), Some(0));
    let mut scratch = [0_u8; 256];
    session.poll_hop(0, 180_001, &mut scratch).unwrap();
    assert_eq!(session.hop_active_index(0), Some(1));
}

#[test]
fn on_demand_answers_from_rules_and_facts_only() {
    let wifi_on = fact(demand::Transport::Wifi, "Home", false, true);
    let wifi_off = fact(demand::Transport::Wifi, "Home", false, false);
    let cell = fact(demand::Transport::Cell, "Home", false, true);
    let always = demand_rules(Mode::Always, &[]);
    assert_eq!(demand::evaluate(&always, &wifi_on), Action::Connect);
    assert_eq!(
        demand::evaluate(&always, &fact(demand::Transport::Cell, "", true, false)),
        Action::Connect
    );
    assert_eq!(
        demand::evaluate(&demand_rules(Mode::Never, &[]), &wifi_on),
        Action::Leave
    );
    assert_eq!(
        demand::evaluate(&demand_rules(Mode::WifiOnly, &[]), &wifi_on),
        Action::Connect
    );
    assert_eq!(
        demand::evaluate(&demand_rules(Mode::WifiOnly, &[]), &wifi_off),
        Action::Connect
    );
    assert_eq!(
        demand::evaluate(&demand_rules(Mode::WifiOnly, &[]), &cell),
        Action::Leave
    );
    assert_eq!(
        demand::evaluate(
            &demand_rules(Mode::UnmeteredOnly, &[]),
            &fact(demand::Transport::Wifi, "", true, true)
        ),
        Action::Leave
    );
    assert_eq!(
        demand::evaluate(
            &demand_rules(Mode::UnmeteredOnly, &[]),
            &fact(demand::Transport::Cell, "", false, false)
        ),
        Action::Connect
    );
    let cafe = demand_rules(Mode::SsidAllow, &["Cafe"]);
    assert_eq!(
        demand::evaluate(&cafe, &fact(demand::Transport::Wifi, "cafe", true, false)),
        Action::Connect
    );
    assert_eq!(
        demand::evaluate(&cafe, &fact(demand::Transport::Wifi, "other", false, true)),
        Action::Leave
    );
    assert_eq!(
        demand::evaluate(&cafe, &fact(demand::Transport::Cell, "cafe", false, true)),
        Action::Leave
    );
    assert_eq!(
        demand::evaluate(
            &demand_rules(Mode::SsidAllow, &[]),
            &fact(demand::Transport::Wifi, "cafe", false, true)
        ),
        Action::Leave
    );

    let mut session = open(false);
    session.set_on_demand(OnDemandRules {
        mode: i32::from(OnDemandMode::WifiOnly),
        ..OnDemandRules::default()
    });
    let mut facts = OnDemandFacts {
        transport: i32::from(OnDemandTransport::Cell),
        screen_on: true,
        ..OnDemandFacts::default()
    };
    assert_eq!(
        session.evaluate_on_demand(&facts).action(),
        OnDemandAction::Leave
    );
    facts.transport = i32::from(OnDemandTransport::Wifi);
    facts.screen_on = false;
    assert_eq!(
        session.evaluate_on_demand(&facts).action(),
        OnDemandAction::Connect
    );
    session.set_on_demand(OnDemandRules::default());
    facts.transport = i32::from(OnDemandTransport::Cell);
    assert_eq!(
        session.evaluate_on_demand(&facts).action(),
        OnDemandAction::Connect
    );
}

#[test]
fn per_app_counters_separate_blocked_and_allowed_uids() {
    let mut session = boot(Some("0.0.0.0/0"));
    set_vpn(&mut session, true);
    session.exclude_uid(4);
    let blocked = ipv4_udp([203, 0, 113, 9], 9, b"no");
    let allowed = ipv4_udp([203, 0, 113, 9], 9, b"yes-please");
    assert_eq!(send(&mut session, 4, &blocked).egress, Egress::Drop);
    assert_eq!(send(&mut session, 4, &blocked).egress, Egress::Drop);
    assert!(upstream_uid(&mut session, 5, &allowed));
    let counts = session.uid_byte_counts();
    let row = |uid: u32| {
        *counts
            .counts
            .iter()
            .find(|item| item.uid == uid)
            .unwrap_or_else(|| panic!("missing uid {uid}"))
    };
    let blocked_row = row(4);
    let allowed_row = row(5);
    assert_eq!(
        blocked_row.dropped_bytes,
        u64::try_from(blocked.len()).unwrap() * 2
    );
    assert_eq!(blocked_row.allowed_bytes, 0);
    assert_eq!(
        allowed_row.allowed_bytes,
        u64::try_from(allowed.len()).unwrap()
    );
    assert_eq!(allowed_row.dropped_bytes, 0);
    assert!(
        counts
            .counts
            .iter()
            .all(|item| item.uid == 4 || item.uid == 5)
    );
}

fn route(text: &str, peer: usize) -> Route {
    Route {
        prefix: parse_prefix(text).unwrap_or_else(|| panic!("prefix {text}")),
        peer,
    }
}

fn ip4(octets: [u8; 4]) -> IpAddr {
    IpAddr::from(octets)
}

fn parse_ip(text: &str) -> IpAddr {
    text.parse().unwrap_or_else(|_| panic!("ip {text}"))
}

fn octets(first: u16, second: u16) -> [u8; 16] {
    Ipv6Addr::new(first, second, 0, 0, 0, 0, 0, 1).octets()
}

fn fe80() -> [u8; 16] {
    Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1).octets()
}

fn ff02() -> [u8; 16] {
    Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1).octets()
}

fn fact(
    transport: demand::Transport,
    ssid: &str,
    metered: bool,
    screen_on: bool,
) -> demand::Facts<'_> {
    demand::Facts {
        transport,
        ssid,
        metered,
        screen_on,
    }
}

fn demand_rules(mode: Mode, ssids: &[&str]) -> demand::Rules {
    demand::Rules {
        mode,
        ssids: ssids.iter().map(|ssid| (*ssid).to_owned()).collect(),
    }
}

fn set_vpn(session: &mut Session, on: bool) {
    let mut protections = *session.protections();
    protections.require_vpn = on;
    session.set_protections(protections);
}

fn wg_allowed(
    private: [u8; 32],
    public: [u8; 32],
    endpoint: &str,
    allowed: Option<&str>,
) -> String {
    let ips = allowed.map_or(String::new(), |ips| format!("AllowedIPs = {ips}\n"));
    format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.0.0.2/32\n\n[Peer]\nPublicKey = {}\nEndpoint = {endpoint}\n{ips}",
        b64(&private),
        b64(&public),
    )
}

fn boot(allowed: Option<&str>) -> Session {
    let mut session = open(false);
    allow_unresolved(&mut session);
    let text = wg_allowed(CLIENT, public_of(SERVER), "192.0.2.1:51820", allowed);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    handshake(
        &mut session,
        &mut server,
        "192.0.2.1:51820".parse().unwrap(),
        5_000,
    );
    session
}

fn import_pair(session: &mut Session, id: &str, private: [u8; 32], peer: [u8; 32], endpoint: &str) {
    let text = wg_allowed(private, public_of(peer), endpoint, Some("0.0.0.0/0"));
    import(session, id, &text, 1, None);
}

fn send(session: &mut Session, uid: u32, packet: &[u8]) -> PacketDecision {
    send_at(session, uid, packet, 6_000)
}

fn send_at(session: &mut Session, uid: u32, packet: &[u8], now: i64) -> PacketDecision {
    let mut scratch = [0_u8; 4096];
    session
        .on_packet(uid, "app", packet, now, &mut scratch)
        .unwrap_or_else(|error| panic!("packet: {error}"))
}

fn upstream(session: &mut Session, packet: &[u8]) -> bool {
    upstream_uid(session, 1, packet)
}

fn upstream_uid(session: &mut Session, uid: u32, packet: &[u8]) -> bool {
    matches!(send(session, uid, packet).egress, Egress::Upstream { .. })
}

fn straight(session: &mut Session, packet: &[u8]) -> bool {
    straight_uid(session, 1, packet)
}

fn straight_uid(session: &mut Session, uid: u32, packet: &[u8]) -> bool {
    matches!(send(session, uid, packet).egress, Egress::Straight { .. })
}

fn sni(session: &mut Session, name: &str) -> PacketDecision {
    let packet = ipv4_tcp([1, 2, 3, 4], 443, &tls_hello(name));
    send_at(session, 1, &packet, 1)
}

fn drive(session: &mut Session, uid: u32, packet: &[u8], now: i64) -> (PacketDecision, Vec<u8>) {
    let mut scratch = [0_u8; 4096];
    let decision = session
        .on_packet(uid, "app", packet, now, &mut scratch)
        .unwrap_or_else(|error| panic!("packet: {error}"));
    let bytes = match decision.egress {
        Egress::Upstream { len, .. } | Egress::Straight { len } | Egress::Inject { len } => {
            scratch[..len].to_vec()
        }
        _ => Vec::new(),
    };
    (decision, bytes)
}

fn handshake_hop(
    session: &mut Session,
    index: usize,
    server: &mut Tunn,
    from: SocketAddr,
    now: i64,
) {
    let mut scratch = [0_u8; 2048];
    let sent = session
        .poll_hop(index, now, &mut scratch)
        .unwrap_or_else(|error| panic!("poll hop: {error}"));
    let PollSend::Datagram { len, .. } = sent else {
        panic!("expected handshake initiation");
    };
    let init = scratch[..len].to_vec();
    let mut server_buf = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut server_buf) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("server did not answer the handshake: {other:?}"),
    };
    session
        .receive_hop(index, from, &response, now, &mut scratch)
        .unwrap_or_else(|error| panic!("receive hop: {error}"));
}

fn peel(server: &mut Tunn, datagram: &[u8]) -> Vec<u8> {
    let mut buf = [0_u8; 4096];
    match server.decapsulate(None, datagram, &mut buf) {
        TunnResult::WriteToTunnelV4(packet, _) | TunnResult::WriteToTunnelV6(packet, _) => {
            packet.to_vec()
        }
        other => panic!("did not decapsulate: {other:?}"),
    }
}

fn ipv6_udp(dst: [u8; 16], dport: u16, payload: &[u8]) -> Vec<u8> {
    let udp_len = 8 + payload.len();
    let mut packet = vec![0_u8; 40 + udp_len];
    packet[0] = 0x60;
    packet[4..6].copy_from_slice(&u16::try_from(udp_len).unwrap().to_be_bytes());
    packet[6] = 17;
    packet[7] = 64;
    packet[8..24].copy_from_slice(&Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 1).octets());
    packet[24..40].copy_from_slice(&dst);
    packet[40..42].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[42..44].copy_from_slice(&dport.to_be_bytes());
    packet[44..46].copy_from_slice(&u16::try_from(udp_len).unwrap().to_be_bytes());
    packet[48..].copy_from_slice(payload);
    packet
}
