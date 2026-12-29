use std::net::SocketAddr;

use boringtun::noise::{Tunn, TunnResult};
use lockin_proto::network::v1::{
    AttributionKind, BypassKind, FlowOutcome, InspectFilterMode, TlsParseOutcome,
};

use super::support::{
    a_response, import, ipv4_tcp, ipv4_udp, open, public_of, server_for, tls_hello, wg_text,
};
use crate::quic::{self, TlsInvalid, TlsRead};
use crate::{Egress, PacketAttr, PacketDecision, PollSend, Session, UpstreamRead};

mod regressions;
mod shared;

const CLIENT: [u8; 32] = [4; 32];
const SERVER: [u8; 32] = [5; 32];
const NOW: i64 = 5_000;

#[test]
fn mid_stream_client_hello_cannot_bypass_a_domain_block() {
    let mut session = open(false);
    session.block_name("evil.example");
    let mut dns = [0_u8; 512];
    session
        .take_upstream_dns(
            &a_response("example.com", [93, 184, 216, 34], 300),
            NOW,
            &mut dns,
        )
        .unwrap();
    let mut scratch = [0_u8; 2048];
    let syn = tcp([93, 184, 216, 34], 443, 40_000, 1_000, 0x02, &[]);
    let allowed = session
        .on_packet(7, "browser", &syn, NOW, &mut scratch)
        .unwrap();
    assert_eq!(allowed.outcome, FlowOutcome::Allowed);

    let app_data = tcp(
        [93, 184, 216, 34],
        443,
        40_000,
        1_001,
        0x18,
        b"encrypted-tls-record",
    );
    let mid = session
        .on_packet(7, "browser", &app_data, NOW, &mut scratch)
        .unwrap();
    assert_eq!(
        mid.outcome,
        FlowOutcome::Allowed,
        "a non-hello record stays on the flow cache"
    );

    let hello = tcp(
        [93, 184, 216, 34],
        443,
        40_000,
        1_020,
        0x18,
        &tls_hello("evil.example"),
    );
    let blocked = session
        .on_packet(7, "browser", &hello, NOW, &mut scratch)
        .unwrap();
    assert_eq!(blocked.outcome, FlowOutcome::Blocked);
    assert_eq!(blocked.egress, Egress::Drop);
}

#[test]
fn quic_without_readable_sni_stays_blocked() {
    let mut session = open(false);
    let mut scratch = [0_u8; 2048];
    let long_header = ipv4_udp([203, 0, 113, 9], 443, &[0xc0, 0x00, 0x00, 0x00, 0x01, 0x00]);
    let decision = session
        .on_packet(1, "app", &long_header, NOW, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);
    assert_eq!(decision.egress, Egress::Drop);
    assert_eq!(
        decision.transport,
        lockin_proto::network::v1::Transport::Quic
    );

    let short_header = ipv4_udp([203, 0, 113, 9], 443, &[0x40, 0x01, 0x02, 0x03]);
    let decision = session
        .on_packet(1, "app", &short_header, NOW, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);
    assert_eq!(decision.egress, Egress::Drop);
}

#[test]
fn vpn_down_drops_a_remembered_syn_before_other_checks() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 0)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    let mut dns = [0_u8; 512];
    session
        .take_upstream_dns(
            &a_response("ok.example", [93, 184, 216, 34], 300),
            1,
            &mut dns,
        )
        .unwrap();
    let mut scratch = [0_u8; 2048];
    let syn = tcp([93, 184, 216, 34], 443, 40_000, 1_000, 0x02, &[]);
    let decision = session.on_packet(1, "app", &syn, 1, &mut scratch).unwrap();
    assert_eq!(decision.bypass, BypassKind::VpnDown);
    assert_eq!(decision.egress, Egress::Drop);
    let row = blocked_row(&session, |row| row.bypass_kind() == BypassKind::VpnDown);
    assert!(row.remembered_dns_hit);
    assert!(row.is_tcp_syn);
    assert_eq!(row.filter_mode(), InspectFilterMode::FullVpnDown);

    let hello = tcp(
        [93, 184, 216, 34],
        443,
        40_000,
        1_001,
        0x18,
        &tls_hello("ok.example"),
    );
    let decision = session
        .on_packet(1, "app", &hello, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::VpnDown);
    assert_eq!(decision.egress, Egress::Drop);
}

#[test]
fn split_client_hello_is_held_then_flushed_in_order_when_the_name_is_allowed() {
    let (session, server) = live();
    let mut session = session;
    let mut server = server;
    remember(&mut session, "ok.example", [93, 184, 216, 34]);
    let mut scratch = [0_u8; 8192];
    let syn = tcp([93, 184, 216, 34], 443, 40_000, 1_000, 0x02, &[]);
    let opened = send(&mut session, &syn, &mut scratch);
    assert!(matches!(opened.0.egress, Egress::Upstream { .. }));
    peel(&mut server, &opened.1);

    let record = client_hello("ok.example", 1_800, false);
    let mid = record.len() / 2;
    assert!(matches!(
        quic::tls_sni(&record[..mid]),
        TlsRead::NeedMoreBytes { .. }
    ));
    assert_eq!(
        quic::tls_sni(&record),
        TlsRead::Found("ok.example".to_owned())
    );
    let seg1 = tcp([93, 184, 216, 34], 443, 40_000, 1_001, 0x18, &record[..mid]);
    let seg2 = tcp(
        [93, 184, 216, 34],
        443,
        40_000,
        1_001 + u32::try_from(mid).unwrap(),
        0x18,
        &record[mid..],
    );
    let held = send(&mut session, &seg1, &mut scratch);
    assert_eq!(held.0.outcome, FlowOutcome::Allowed);
    assert_eq!(held.0.egress, Egress::Drop);
    assert_eq!(held.1, Vec::<u8>::new());
    assert_eq!(session.held_hello_count(), 1);

    let flushed = send(&mut session, &seg2, &mut scratch);
    let Egress::Upstream { .. } = flushed.0.egress else {
        panic!(
            "first held segment should leave now: {:?}",
            flushed.0.egress
        );
    };
    assert_eq!(peel(&mut server, &flushed.1), seg1);
    assert_eq!(session.held_hello_count(), 0);
    let PollSend::Datagram { len, .. } = session.poll(NOW, &mut scratch).unwrap() else {
        panic!("second segment should flush on poll");
    };
    assert_eq!(peel(&mut server, &scratch[..len]), seg2);
}

#[test]
fn split_client_hello_to_a_blocked_name_rsts_with_nothing_upstream() {
    let (session, server) = live();
    let mut session = session;
    let mut server = server;
    remember(&mut session, "cdn.example", [93, 184, 216, 34]);
    session.block_name("blocked.example");
    let mut scratch = [0_u8; 8192];
    let syn = tcp([93, 184, 216, 34], 443, 40_000, 1_000, 0x02, &[]);
    let opened = send(&mut session, &syn, &mut scratch);
    assert!(matches!(opened.0.egress, Egress::Upstream { .. }));
    let syn_inner = peel(&mut server, &opened.1);
    assert!(
        !syn_inner
            .windows(15)
            .any(|bytes| bytes == b"blocked.example")
    );

    let record = client_hello("blocked.example", 1_800, false);
    let mid = record.len() / 2;
    let seg1 = tcp([93, 184, 216, 34], 443, 40_000, 1_001, 0x18, &record[..mid]);
    let seg2 = tcp(
        [93, 184, 216, 34],
        443,
        40_000,
        1_001 + u32::try_from(mid).unwrap(),
        0x18,
        &record[mid..],
    );
    let held = send(&mut session, &seg1, &mut scratch);
    assert_eq!(held.0.egress, Egress::Drop);
    assert_eq!(held.1, Vec::<u8>::new());
    let blocked = send(&mut session, &seg2, &mut scratch);
    assert_eq!(blocked.0.outcome, FlowOutcome::Blocked);
    assert_inject_rst(&blocked, &seg2);
    assert_eq!(session.held_hello_count(), 0);
    let row = blocked_row(&session, |row| row.host == "blocked.example");
    assert_eq!(row.outcome(), FlowOutcome::Blocked);
    assert_eq!(row.reason, "Manual block");
    assert!(matches!(
        session.poll(NOW, &mut scratch).unwrap(),
        PollSend::Idle
    ));
}

#[test]
fn held_client_hello_times_out_and_rsts() {
    let (session, _server) = live();
    let mut session = session;
    remember(&mut session, "ok.example", [93, 184, 216, 34]);
    let mut scratch = [0_u8; 8192];
    let syn = tcp([93, 184, 216, 34], 443, 40_000, 1_000, 0x02, &[]);
    let _ = send(&mut session, &syn, &mut scratch);
    let record = client_hello("ok.example", 1_800, false);
    let seg1 = tcp([93, 184, 216, 34], 443, 40_000, 1_001, 0x18, &record[..900]);
    let held = send(&mut session, &seg1, &mut scratch);
    assert_eq!(held.0.egress, Egress::Drop);
    assert_eq!(session.held_hello_count(), 1);
    let seg2 = tcp([93, 184, 216, 34], 443, 40_000, 1_901, 0x18, &record[900..]);
    let timed = session
        .on_packet(1, "app", &seg2, NOW + 2_000, &mut scratch)
        .unwrap();
    assert_eq!(timed.bypass, BypassKind::ClientHelloTimeout);
    assert!(matches!(timed.egress, Egress::Inject { len: 40 }));
    assert_eq!(session.held_hello_count(), 0);
    let row = blocked_row(&session, |row| {
        row.bypass_kind() == BypassKind::ClientHelloTimeout
    });
    assert_eq!(row.reason, "Incomplete TLS handshake");
    assert_eq!(row.parse_outcome(), TlsParseOutcome::TruncatedClientHello);
}

#[test]
fn held_client_hello_overflow_rsts() {
    let (session, _server) = live();
    let mut session = session;
    remember(&mut session, "ok.example", [93, 184, 216, 34]);
    let mut scratch = [0_u8; 8192];
    let syn = tcp([93, 184, 216, 34], 443, 40_000, 1_000, 0x02, &[]);
    let _ = send(&mut session, &syn, &mut scratch);
    let mut seq = 1_001_u32;
    for index in 0..8 {
        let piece = hello_fragment(index == 0);
        let seg = tcp([93, 184, 216, 34], 443, 40_000, seq, 0x18, &piece);
        let decision = send(&mut session, &seg, &mut scratch);
        assert_eq!(
            decision.0.egress,
            Egress::Drop,
            "segment {index} left the host"
        );
        seq += u32::try_from(piece.len()).unwrap();
    }
    assert_eq!(session.held_hello_count(), 1);
    let extra = hello_fragment(false);
    let seg = tcp([93, 184, 216, 34], 443, 40_000, seq, 0x18, &extra);
    let decision = send(&mut session, &seg, &mut scratch);
    assert_eq!(decision.0.bypass, BypassKind::ClientHelloTimeout);
    assert_inject_rst(&decision, &seg);
    assert_eq!(session.held_hello_count(), 0);
}

#[test]
fn hello_hold_cap_evicts_the_oldest_with_an_rst() {
    let (session, _server) = live();
    let mut session = session;
    remember(&mut session, "ok.example", [93, 184, 216, 34]);
    let mut scratch = [0_u8; 8192];
    for index in 0..32 {
        let sport = 50_000 + index;
        let syn = tcp([93, 184, 216, 34], 443, sport, 1_000, 0x02, &[]);
        let _ = send(&mut session, &syn, &mut scratch);
        let seg = tcp(
            [93, 184, 216, 34],
            443,
            sport,
            1_001,
            0x18,
            &hello_fragment(true),
        );
        let held = send(&mut session, &seg, &mut scratch);
        assert_eq!(held.0.egress, Egress::Drop);
    }
    assert_eq!(session.held_hello_count(), 32);
    let sport = 50_032_u16;
    let syn = tcp([93, 184, 216, 34], 443, sport, 1_000, 0x02, &[]);
    let _ = send(&mut session, &syn, &mut scratch);
    let seg = tcp(
        [93, 184, 216, 34],
        443,
        sport,
        1_001,
        0x18,
        &hello_fragment(true),
    );
    let decision = send(&mut session, &seg, &mut scratch);
    assert_eq!(decision.0.bypass, BypassKind::ClientHelloTimeout);
    assert!(matches!(decision.0.egress, Egress::Inject { len: 40 }));
    assert_eq!(session.held_hello_count(), 32);
    assert_eq!(u16::from_be_bytes([scratch[22], scratch[23]]), 50_000);
}

#[test]
fn tls12_flight_passes_only_after_a_client_hello() {
    let mut session = open(false);
    let mut scratch = [0_u8; 2048];
    let hello = tcp(
        [1, 2, 3, 4],
        443,
        40_000,
        1_001,
        0x18,
        &tls_hello("ok.example"),
    );
    let allowed = session
        .on_packet(1, "app", &hello, NOW, &mut scratch)
        .unwrap();
    assert_eq!(allowed.outcome, FlowOutcome::Allowed);
    session.forget_resolved();
    let flight = tcp([1, 2, 3, 4], 443, 40_000, 1_100, 0x18, &flight2());
    let passed = session
        .on_packet(1, "app", &flight, NOW, &mut scratch)
        .unwrap();
    assert_eq!(passed.outcome, FlowOutcome::Allowed);
    let fresh = tcp([1, 2, 3, 4], 443, 40_001, 1_100, 0x18, &flight2());
    let blocked = session
        .on_packet(1, "app", &fresh, NOW, &mut scratch)
        .unwrap();
    assert_eq!(blocked.bypass, BypassKind::NoSni);
    assert_eq!(blocked.egress, Egress::Drop);
}

#[test]
fn ech_grease_keeps_the_cleartext_name_and_a_nameless_hello_resets() {
    let mut session = open(false);
    let mut scratch = [0_u8; 2048];
    let record = client_hello("ok.example", 83, true);
    assert!(matches!(
        quic::tls_sni(&record),
        TlsRead::NoSniOrInvalid(TlsInvalid::EchDetected { outer_sni: Some(name) })
            if name == "ok.example"
    ));
    let packet = tcp([1, 2, 3, 9], 443, 40_000, 1_001, 0x18, &record);
    let decision = session
        .on_packet(1, "app", &packet, NOW, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);

    session.block_name("evil.example");
    let blocked_hello = tcp(
        [1, 2, 3, 10],
        443,
        40_000,
        1_001,
        0x18,
        &client_hello("evil.example", 85, true),
    );
    let blocked = session
        .on_packet(1, "app", &blocked_hello, NOW, &mut scratch)
        .unwrap();
    assert_eq!(blocked.outcome, FlowOutcome::Blocked);

    let nameless = tcp([1, 2, 3, 11], 443, 40_000, 1_001, 0x18, &ech_without_sni());
    let reset = session
        .on_packet(1, "app", &nameless, NOW, &mut scratch)
        .unwrap();
    assert_eq!(reset.bypass, BypassKind::Ech);
    assert_inject_rst(&(reset, scratch[..40].to_vec()), &nameless);
    let row = blocked_row(&session, |row| row.bypass_kind() == BypassKind::Ech);
    assert_eq!(row.reason, "Encrypted ClientHello (ECH)");
    assert_eq!(row.parse_outcome(), TlsParseOutcome::EchDetected);

    let (session, _server) = live();
    let mut session = session;
    remember(&mut session, "ok.example", [93, 184, 216, 34]);
    let mut scratch = [0_u8; 8192];
    let syn = tcp([93, 184, 216, 34], 443, 40_000, 1_000, 0x02, &[]);
    let _ = send(&mut session, &syn, &mut scratch);
    let split = client_hello("ok.example", 1_800, true);
    let mid = split.len() / 2;
    assert!(matches!(
        quic::tls_sni(&split[..mid]),
        TlsRead::NeedMoreBytes { .. }
    ));
    let seg1 = tcp([93, 184, 216, 34], 443, 40_000, 1_001, 0x18, &split[..mid]);
    let seg2 = tcp(
        [93, 184, 216, 34],
        443,
        40_000,
        1_001 + u32::try_from(mid).unwrap(),
        0x18,
        &split[mid..],
    );
    assert_eq!(
        send(&mut session, &seg1, &mut scratch).0.egress,
        Egress::Drop
    );
    let ech = send(&mut session, &seg2, &mut scratch);
    assert_eq!(ech.0.outcome, FlowOutcome::Allowed);
    assert_ne!(ech.0.bypass, BypassKind::Ech);
    assert_eq!(session.held_hello_count(), 0);
    assert!(
        !session
            .blocked_requests()
            .entries
            .iter()
            .any(|row| row.host == "ok.example" && row.bypass_kind() == BypassKind::Ech)
    );
}

#[test]
fn firefox_grease_ech_keeps_the_dns_name_and_a_foreign_outer_name_resets() {
    let mut session = open(false);
    remember(&mut session, "ok.example", [93, 184, 216, 34]);
    let mut scratch = [0_u8; 2048];
    let allowed = tcp(
        [93, 184, 216, 34],
        443,
        40_000,
        1_001,
        0x18,
        &firefox_grease_hello("ok.example"),
    );
    let decision = session
        .on_packet(1, "app", &allowed, NOW, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Allowed);
    assert_ne!(decision.bypass, BypassKind::Ech);

    session.block_name("evil.example");
    let blocked = tcp(
        [93, 184, 216, 35],
        443,
        40_001,
        1_001,
        0x18,
        &firefox_grease_hello("evil.example"),
    );
    let blocked = session
        .on_packet(1, "app", &blocked, NOW, &mut scratch)
        .unwrap();
    assert_eq!(blocked.outcome, FlowOutcome::Blocked);

    let foreign = tcp(
        [93, 184, 216, 34],
        443,
        40_002,
        1_001,
        0x18,
        &firefox_grease_hello("cloudflare-ech.com"),
    );
    let reset = session
        .on_packet(1, "app", &foreign, NOW, &mut scratch)
        .unwrap();
    assert_eq!(reset.bypass, BypassKind::Ech);
    assert_inject_rst(&(reset, scratch[..40].to_vec()), &foreign);
}

#[test]
fn diagnostics_distinguish_syn_truncation_ech_and_non_tls() {
    let mut session = open(false);
    session.note_packet_attribution(PacketAttr {
        binary_name: "browser".to_owned(),
        desktop_id: "browser.desktop".to_owned(),
        attribution_kind: i32::from(AttributionKind::DesktopApp),
        display_name: "Browser".to_owned(),
        safe_target: String::new(),
        icon_key: "web-browser".to_owned(),
    });
    let mut scratch = [0_u8; 4096];
    let syn = tcp([9, 9, 9, 1], 443, 40_000, 1_000, 0x02, &[]);
    let decision = session
        .on_packet(4, "browser", &syn, NOW, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);
    let row = blocked_row(&session, |row| row.is_tcp_syn);
    assert!(!row.remembered_dns_hit);
    assert_eq!(row.parse_outcome(), TlsParseOutcome::EmptyPayload);
    assert!(!row.is_tls_handshake_0x16);
    assert_eq!(row.tls_handshake_type, None);
    assert_eq!(row.payload_len, 0);
    assert_eq!(row.app_id, "browser");
    assert_eq!(row.binary_name, "browser");
    assert_eq!(row.desktop_id, "browser.desktop");
    assert_eq!(row.display_name, "Browser");
    assert_eq!(row.icon_key, "web-browser");
    assert_eq!(row.attribution_kind(), AttributionKind::DesktopApp);
    assert_eq!(row.filter_mode(), InspectFilterMode::FullVpnLive);
    assert_ne!(row.app_id, row.display_name);

    let partial = client_hello("ok.example", 1_800, false);
    let truncated = tcp([9, 9, 9, 2], 443, 40_000, 1_001, 0x18, &partial[..900]);
    let decision = session
        .on_packet(4, "browser", &truncated, NOW, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::ClientHelloTimeout);
    assert_eq!(decision.egress, Egress::Drop);
    assert_eq!(session.held_hello_count(), 0);
    let row = blocked_row(&session, |row| {
        row.parse_outcome() == TlsParseOutcome::TruncatedClientHello
    });
    assert!(!row.is_tcp_syn);
    assert!(row.is_tls_handshake_0x16);
    assert_eq!(row.tls_handshake_type, Some(1));
    assert!(!row.remembered_dns_hit);

    let ech = tcp([9, 9, 9, 3], 443, 40_000, 1_001, 0x18, &ech_without_sni());
    let decision = session
        .on_packet(4, "browser", &ech, NOW, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::Ech);
    let row = blocked_row(&session, |row| {
        row.parse_outcome() == TlsParseOutcome::EchDetected
    });
    assert_eq!(row.bypass_kind(), BypassKind::Ech);
    assert!(row.is_tls_handshake_0x16);

    let plain = tcp([9, 9, 9, 4], 80, 40_000, 1_001, 0x18, b"GET / HTTP/1.1\r\n");
    let decision = session
        .on_packet(4, "browser", &plain, NOW, &mut scratch)
        .unwrap();
    assert_eq!(decision.bypass, BypassKind::NoSni);
    let row = blocked_row(&session, |row| {
        row.parse_outcome() == TlsParseOutcome::NotTls
    });
    assert!(!row.is_tls_handshake_0x16);
    assert!(!row.is_tcp_syn);
    assert!(row.payload_len > 0);
}

#[test]
fn name_checks_use_each_policy_id_and_a_manual_block_wins() {
    let mut session = open(false);
    session.replace_rule_names(&["youtube.com".to_owned()], &[]);
    session.set_app_host_allow("namida", &["youtube.com".to_owned()]);
    session.set_app_host_allow("com.msob7y.namida", &["youtube.com".to_owned()]);
    let mut scratch = [0_u8; 2048];
    let hello = tcp(
        [1, 2, 3, 8],
        443,
        40_000,
        1_001,
        0x18,
        &tls_hello("youtube.com"),
    );
    session.note_packet_attribution(PacketAttr {
        binary_name: "namida".to_owned(),
        desktop_id: "com.msob7y.namida".to_owned(),
        ..PacketAttr::default()
    });
    let allowed = session
        .on_packet(3, "namida", &hello, NOW, &mut scratch)
        .unwrap();
    assert_eq!(allowed.outcome, FlowOutcome::Allowed);

    session.note_packet_attribution(PacketAttr {
        binary_name: "zen-bin".to_owned(),
        desktop_id: "zen".to_owned(),
        ..PacketAttr::default()
    });
    let blocked = session
        .on_packet(3, "zen-bin", &hello, NOW, &mut scratch)
        .unwrap();
    assert_eq!(blocked.outcome, FlowOutcome::Blocked);
    assert_eq!(blocked.egress, Egress::Drop);

    session.note_packet_attribution(PacketAttr {
        binary_name: "namida".to_owned(),
        desktop_id: "zen-bin".to_owned(),
        ..PacketAttr::default()
    });
    let mixed = session
        .on_packet(3, "namida", &hello, NOW, &mut scratch)
        .unwrap();
    assert_eq!(
        mixed.outcome,
        FlowOutcome::Blocked,
        "a block on one id wins over an allow on another"
    );

    session.block_name("youtube.com");
    session.note_packet_attribution(PacketAttr {
        binary_name: "namida".to_owned(),
        desktop_id: "com.msob7y.namida".to_owned(),
        ..PacketAttr::default()
    });
    let manual = session
        .on_packet(3, "namida", &hello, NOW, &mut scratch)
        .unwrap();
    assert_eq!(manual.outcome, FlowOutcome::Blocked);
    let row = blocked_row(&session, |row| {
        row.host == "youtube.com" && row.reason == "Manual block"
    });
    assert_eq!(row.app_id, "namida");
}

fn live() -> (Session, Tunn) {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of(SERVER), "192.0.2.1:51820", 0)]);
    import(&mut session, "a", &text, 1_000, None);
    session.activate("a", 1_000, None).unwrap();
    let mut server = server_for(CLIENT, SERVER);
    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut scratch = [0_u8; 2048];
    let PollSend::Datagram { len, .. } = session.poll(NOW, &mut scratch).unwrap() else {
        panic!("handshake initiation");
    };
    let init = scratch[..len].to_vec();
    let mut srv = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut srv) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("handshake response: {other:?}"),
    };
    if let UpstreamRead::ToPeer { len, .. } = session
        .receive_upstream(from, &response, NOW, &mut scratch)
        .unwrap()
    {
        let _ = server.decapsulate(None, &scratch[..len], &mut srv);
    }
    (session, server)
}

fn remember(session: &mut Session, name: &str, ip: [u8; 4]) {
    let mut dns = [0_u8; 512];
    session
        .take_upstream_dns(&a_response(name, ip, 300), NOW, &mut dns)
        .unwrap();
}

fn send(session: &mut Session, packet: &[u8], scratch: &mut [u8]) -> (PacketDecision, Vec<u8>) {
    let decision = session.on_packet(1, "app", packet, NOW, scratch).unwrap();
    let bytes = match decision.egress {
        Egress::Upstream { len, .. } | Egress::Inject { len } | Egress::Straight { len } => {
            scratch[..len].to_vec()
        }
        _ => Vec::new(),
    };
    (decision, bytes)
}

fn peel(server: &mut Tunn, datagram: &[u8]) -> Vec<u8> {
    let mut buf = [0_u8; 8192];
    match server.decapsulate(None, datagram, &mut buf) {
        TunnResult::WriteToTunnelV4(packet, _) | TunnResult::WriteToTunnelV6(packet, _) => {
            packet.to_vec()
        }
        other => panic!("did not decapsulate: {other:?}"),
    }
}

fn assert_inject_rst(decision: &(PacketDecision, Vec<u8>), original: &[u8]) {
    let Egress::Inject { len: 40 } = decision.0.egress else {
        panic!("expected a TCP RST, got {:?}", decision.0.egress);
    };
    let rst = &decision.1;
    assert_eq!(rst.len(), 40);
    assert_eq!(&rst[12..16], &original[16..20]);
    assert_eq!(&rst[16..20], &original[12..16]);
    assert_ne!(rst[33] & 0x04, 0);
}

fn blocked_row(
    session: &Session,
    pred: impl Fn(&lockin_proto::network::v1::BlockedRequest) -> bool,
) -> lockin_proto::network::v1::BlockedRequest {
    session
        .blocked_requests()
        .entries
        .into_iter()
        .find(pred)
        .expect("blocked row")
}

fn tcp(dst: [u8; 4], dport: u16, sport: u16, seq: u32, flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut packet = ipv4_tcp(dst, dport, payload);
    packet[20..22].copy_from_slice(&sport.to_be_bytes());
    packet[24..28].copy_from_slice(&seq.to_be_bytes());
    packet[33] = flags;
    packet
}

fn flight2() -> Vec<u8> {
    vec![0x16, 0x03, 0x03, 0x00, 0x04, 0x10, 0x00, 0x00, 0x00]
}

fn hello_fragment(head: bool) -> Vec<u8> {
    let mut piece = vec![0_u8; 50];
    if head {
        piece[..9].copy_from_slice(&[0x16, 0x03, 0x01, 0x1f, 0x40, 0x01, 0x1f, 0x30, 0x00]);
    } else {
        piece.fill(0x11);
    }
    piece
}

fn ech_without_sni() -> Vec<u8> {
    let mut ext = Vec::new();
    ext.extend_from_slice(&0xfe0d_u16.to_be_bytes());
    ext.extend_from_slice(&4_u16.to_be_bytes());
    ext.extend_from_slice(&[9, 9, 9, 9]);
    let mut body = Vec::new();
    body.extend_from_slice(&0x0303_u16.to_be_bytes());
    body.extend_from_slice(&[0x22; 32]);
    body.push(0);
    body.extend_from_slice(&2_u16.to_be_bytes());
    body.extend_from_slice(&0x1301_u16.to_be_bytes());
    body.push(1);
    body.push(0);
    body.extend_from_slice(&u16::try_from(ext.len()).unwrap().to_be_bytes());
    body.extend_from_slice(&ext);
    let mut handshake = vec![0x01];
    let len = u32::try_from(body.len()).unwrap().to_be_bytes();
    handshake.extend_from_slice(&len[1..]);
    handshake.extend_from_slice(&body);
    let mut record = vec![0x16, 0x03, 0x01];
    record.extend_from_slice(&u16::try_from(handshake.len()).unwrap().to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

/// NSS GREASE ECH: outer type, HKDF-SHA256, AES-128-GCM, then random key and payload.
fn firefox_grease_hello(sni: &str) -> Vec<u8> {
    let name = sni.as_bytes();
    let mut ech = vec![0x00, 0x00, 0x01, 0x00, 0x01, 0x44];
    ech.extend_from_slice(&32_u16.to_be_bytes());
    ech.extend_from_slice(&[0x11; 32]);
    ech.extend_from_slice(&16_u16.to_be_bytes());
    ech.extend_from_slice(&[0x22; 16]);
    let mut ext = Vec::new();
    ext.extend_from_slice(&0_u16.to_be_bytes());
    ext.extend_from_slice(&u16::try_from(5 + name.len()).unwrap().to_be_bytes());
    ext.extend_from_slice(&u16::try_from(3 + name.len()).unwrap().to_be_bytes());
    ext.push(0);
    ext.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
    ext.extend_from_slice(name);
    ext.extend_from_slice(&0xfe0d_u16.to_be_bytes());
    ext.extend_from_slice(&u16::try_from(ech.len()).unwrap().to_be_bytes());
    ext.extend_from_slice(&ech);
    let mut body = Vec::new();
    body.extend_from_slice(&0x0303_u16.to_be_bytes());
    body.extend_from_slice(&[0x22; 32]);
    body.push(0);
    body.extend_from_slice(&2_u16.to_be_bytes());
    body.extend_from_slice(&0x1301_u16.to_be_bytes());
    body.push(1);
    body.push(0);
    body.extend_from_slice(&u16::try_from(ext.len()).unwrap().to_be_bytes());
    body.extend_from_slice(&ext);
    let mut handshake = vec![0x01];
    let len = u32::try_from(body.len()).unwrap().to_be_bytes();
    handshake.extend_from_slice(&len[1..]);
    handshake.extend_from_slice(&body);
    let mut record = vec![0x16, 0x03, 0x01];
    record.extend_from_slice(&u16::try_from(handshake.len()).unwrap().to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

fn client_hello(sni: &str, total: usize, with_ech: bool) -> Vec<u8> {
    let name = sni.as_bytes();
    let sni_ext = 9 + name.len();
    let ech_ext = if with_ech { 8 } else { 0 };
    let ext_bytes = total - 52;
    let pad = ext_bytes - sni_ext - ech_ext - 4;
    let mut ext = Vec::new();
    ext.extend_from_slice(&0_u16.to_be_bytes());
    ext.extend_from_slice(&u16::try_from(5 + name.len()).unwrap().to_be_bytes());
    ext.extend_from_slice(&u16::try_from(3 + name.len()).unwrap().to_be_bytes());
    ext.push(0);
    ext.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
    ext.extend_from_slice(name);
    ext.extend_from_slice(&21_u16.to_be_bytes());
    ext.extend_from_slice(&u16::try_from(pad).unwrap().to_be_bytes());
    ext.extend(std::iter::repeat_n(0, pad));
    if with_ech {
        ext.extend_from_slice(&0xfe0d_u16.to_be_bytes());
        ext.extend_from_slice(&4_u16.to_be_bytes());
        ext.extend_from_slice(&[9, 9, 9, 9]);
    }
    assert_eq!(ext.len(), ext_bytes);
    let mut body = Vec::new();
    body.extend_from_slice(&0x0303_u16.to_be_bytes());
    body.extend_from_slice(&[0x22; 32]);
    body.push(0);
    body.extend_from_slice(&2_u16.to_be_bytes());
    body.extend_from_slice(&0x1301_u16.to_be_bytes());
    body.push(1);
    body.push(0);
    body.extend_from_slice(&u16::try_from(ext.len()).unwrap().to_be_bytes());
    body.extend_from_slice(&ext);
    let mut handshake = vec![0x01];
    let len = u32::try_from(body.len()).unwrap().to_be_bytes();
    handshake.extend_from_slice(&len[1..]);
    handshake.extend_from_slice(&body);
    let mut record = vec![0x16, 0x03, 0x01];
    record.extend_from_slice(&u16::try_from(handshake.len()).unwrap().to_be_bytes());
    record.extend_from_slice(&handshake);
    assert_eq!(record.len(), total);
    record
}
