use super::regressions::{IP, MESSAGES, YOUTUBE, direct};
use super::{
    BypassKind, Egress, FlowOutcome, NOW, Session, ipv4_udp, live, open, remember, send, tcp,
    tls_hello,
};
use crate::tests::support::{a_response, udp_quic};

fn shared(session: &mut Session, reverse: bool) {
    session.replace_rule_names(&[YOUTUBE.to_owned()], &[]);
    session.set_app_host_allow("player", &[YOUTUBE.to_owned()]);
    let mut names = [YOUTUBE, MESSAGES];
    if reverse {
        names.reverse();
    }
    for name in names {
        remember(session, name, IP);
    }
}

#[test]
fn shared_dns_never_overrides_the_actual_tcp_or_quic_host_in_either_order() {
    for reverse in [false, true] {
        let mut session = open(false);
        session.note_runtime(&direct());
        shared(&mut session, reverse);
        let mut scratch = [0; 4096];
        let syn = tcp(IP, 443, 40_000, 1000, 0x02, &[]);
        assert_eq!(
            send(&mut session, &syn, &mut scratch).0.outcome,
            FlowOutcome::Allowed
        );
        for packet in [
            tcp(IP, 443, 40_000, 1001, 0x18, &tls_hello(MESSAGES)),
            tcp(IP, 443, 40_000, 1500, 0x18, b"data"),
            udp_quic(MESSAGES, IP),
            ipv4_udp(IP, 443, &[0x40, 1, 2]),
        ] {
            assert!(matches!(
                send(&mut session, &packet, &mut scratch).0.egress,
                Egress::Relay { .. }
            ));
        }
        assert_eq!(session.blocked_request_count(), 0);
        for packet in [
            tcp(IP, 443, 40_000, 1800, 0x18, &tls_hello(YOUTUBE)),
            udp_quic(YOUTUBE, IP),
        ] {
            assert_eq!(
                send(&mut session, &packet, &mut scratch).0.outcome,
                FlowOutcome::Blocked
            );
            let excepted = session
                .on_packet(2, "player", &packet, NOW, &mut scratch)
                .unwrap();
            assert_eq!(excepted.outcome, FlowOutcome::Allowed);
        }
        assert!(
            session
                .blocked_requests()
                .entries
                .iter()
                .all(|row| row.host == YOUTUBE && row.reason == "Host rule")
        );
        session.block_name(YOUTUBE);
        let blocked = session
            .on_packet(2, "player", &udp_quic(YOUTUBE, IP), NOW, &mut scratch)
            .unwrap();
        assert_eq!(blocked.outcome, FlowOutcome::Blocked);
        session.block_uid(1);
        assert_eq!(
            send(&mut session, &udp_quic(MESSAGES, IP), &mut scratch)
                .0
                .outcome,
            FlowOutcome::Blocked
        );
    }
}

#[test]
fn shared_address_alone_does_not_authorize_data_or_name_a_block() {
    for reverse in [false, true] {
        let mut session = open(false);
        shared(&mut session, reverse);
        let mut scratch = [0; 4096];
        for packet in [
            tcp(IP, 443, 40_000, 1001, 0x18, b"unidentified"),
            ipv4_udp(IP, 443, &[0xc0, 0]),
        ] {
            assert_eq!(
                send(&mut session, &packet, &mut scratch).0.bypass,
                BypassKind::NoSni
            );
        }
        assert!(
            session
                .blocked_requests()
                .entries
                .iter()
                .all(|row| row.host.is_empty() && row.remembered_dns_hit)
        );
    }
}

#[test]
fn one_stale_sibling_is_not_more_authoritative_than_the_actual_host() {
    let mut session = open(false);
    session.note_runtime(&direct());
    remember(&mut session, YOUTUBE, IP);
    session.block_name(YOUTUBE);
    let mut scratch = [0; 4096];
    for packet in [
        tcp(IP, 443, 40_000, 1001, 0x18, &tls_hello(MESSAGES)),
        tcp(IP, 443, 40_000, 1500, 0x18, b"data"),
        udp_quic(MESSAGES, IP),
        ipv4_udp(IP, 443, &[0x40, 1, 2]),
    ] {
        assert!(matches!(
            send(&mut session, &packet, &mut scratch).0.egress,
            Egress::Relay { .. }
        ));
    }
    assert_eq!(session.blocked_request_count(), 0);
    let blocked = udp_quic(YOUTUBE, IP);
    assert_eq!(
        send(&mut session, &blocked, &mut scratch).0.outcome,
        FlowOutcome::Blocked
    );
    assert_eq!(session.blocked_requests().entries[0].host, YOUTUBE);
}

#[test]
fn shared_names_expire_independently_and_only_an_allowed_name_opens_the_flow() {
    let mut session = open(false);
    shared(&mut session, false);
    let mut scratch = [0; 4096];
    session
        .take_upstream_dns(&a_response(MESSAGES, IP, 1), NOW, &mut scratch)
        .unwrap();
    let syn = tcp(IP, 443, 40_000, 1000, 0x02, &[]);
    let decision = session
        .on_packet(1, "app", &syn, NOW + 1_000, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    assert_eq!(session.blocked_requests().entries[0].host, YOUTUBE);
}

#[test]
fn a_cached_companion_permission_is_rechecked_for_another_app_on_the_same_uid() {
    let (mut session, _) = live();
    shared(&mut session, false);
    let mut scratch = [0; 4096];
    let data = tcp(IP, 443, 40_000, 1500, 0x18, b"data");
    for packet in [
        &tcp(IP, 443, 40_000, 1001, 0x18, &tls_hello(YOUTUBE)),
        &data,
    ] {
        let decision = session
            .on_packet(1, "player", packet, NOW, &mut scratch)
            .unwrap();
        assert!(matches!(decision.egress, Egress::Upstream { .. }));
    }
    let denied = send(&mut session, &data, &mut scratch);
    assert_eq!(denied.0.outcome, FlowOutcome::Blocked);
    assert_eq!(session.blocked_requests().entries[0].host, YOUTUBE);
}
