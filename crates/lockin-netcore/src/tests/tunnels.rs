use lockin_proto::network::v1::FlowOutcome;

use super::support::{device_key, grant, import, open, public_of, sign, wg_text};
use crate::Egress;
use crate::error::Error;
use crate::wgquick::parse_wg_quick;

const CLIENT: [u8; 32] = [1; 32];

#[test]
fn import_lists_renames_and_rejects_a_bad_signature() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of([2; 32]), "192.0.2.1:51820", 25)]);
    let config = parse_wg_quick(&text).unwrap();
    let mut signature = sign(&config);
    signature.signature[0] ^= 1;
    assert_eq!(
        session.import_wg_quick("a", "one", &text, signature, 10, None),
        Err(Error::BadSignature)
    );
    import(&mut session, "a", &text, 10, None);
    assert_eq!(
        session.import_wg_quick("a", "one", &text, sign(&config), 10, None),
        Err(Error::DuplicateTunnel)
    );
    session.set_display_name("a", "Surfshark").unwrap();
    let listed = session.list();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].display_name, "Surfshark");
    assert_eq!(listed[0].wireguard.as_ref().unwrap().mtu, 1280);
    session.activate("a", 10, None).unwrap();
    assert_eq!(session.active_id(), Some("a"));
}

#[test]
fn altered_config_and_other_device_key_are_rejected() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of([2; 32]), "192.0.2.1:51820", 0)]);
    let config = parse_wg_quick(&text).unwrap();
    let signature = sign(&config);
    let altered = text.replace("MTU = 1280", "MTU = 1400");
    assert_eq!(
        session.import_wg_quick("a", "a", &altered, signature.clone(), 1, None),
        Err(Error::BadSignature)
    );
    let mut other = signature;
    other.device_public_key = vec![1; 32];
    assert_eq!(
        session.import_wg_quick("a", "a", &text, other, 1, None),
        Err(Error::BadSignature)
    );
    let mut empty = sign(&config);
    empty.signature.clear();
    assert_eq!(
        session.import_wg_quick("a", "a", &text, empty, 1, None),
        Err(Error::BadSignature)
    );
    assert_eq!(session.list().len(), 0);
    let _ = device_key();
}

#[test]
fn guard_gates_import_and_delete_but_not_a_switch() {
    let mut session = open(true);
    let first = wg_text(CLIENT, &[(public_of([2; 32]), "192.0.2.1:51820", 0)]);
    let second = wg_text(CLIENT, &[(public_of([3; 32]), "192.0.2.2:51820", 0)]);
    let first_grant = grant("a", 0, 100);
    assert_eq!(
        session.import_wg_quick(
            "a",
            "a",
            &first,
            sign(&parse_wg_quick(&first).unwrap()),
            10,
            None
        ),
        Err(Error::MissingGrant)
    );
    import(&mut session, "a", &first, 10, Some(&first_grant));
    session.activate("a", 10, None).unwrap();
    assert_eq!(session.active_id(), Some("a"));

    let second_grant = grant("b", 50, 80);
    import(&mut session, "b", &second, 60, Some(&second_grant));
    session.block_name("blocked.example");
    session.activate("b", 60, None).unwrap();
    assert_eq!(session.active_id(), Some("b"));
    assert!(session.name_blocked("a.blocked.example"));

    assert_eq!(
        session.delete("b", 49, Some(&second_grant)),
        Err(Error::GrantWindow)
    );
    assert_eq!(
        session.delete("b", 60, Some(&first_grant)),
        Err(Error::GrantMismatch)
    );
    assert_eq!(session.active_id(), Some("b"));
    session.delete("b", 60, Some(&second_grant)).unwrap();
    assert_eq!(session.active_id(), None);
    assert!(session.name_blocked("blocked.example"));
    session.deactivate(60, None).unwrap();
}

#[test]
fn guarded_direct_drops_the_upstream_and_keeps_filtering() {
    let mut session = open(true);
    let text = wg_text(CLIENT, &[(public_of([2; 32]), "192.0.2.1:51820", 0)]);
    let pass = grant("a", 0, 100);
    import(&mut session, "a", &text, 1, Some(&pass));
    session.activate("a", 1, None).unwrap();
    session.block_name("blocked.example");
    session.deactivate(1, None).unwrap();
    assert_eq!(session.active_id(), None);
    let mut scratch = [0_u8; 2048];
    let query = super::support::a_query("blocked.example");
    let packet = super::support::ipv4_udp([8, 8, 8, 8], 53, &query);
    let decision = session
        .on_packet(3, "app", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    assert!(matches!(decision.egress, Egress::Inject { len } if len > 28));
}

#[test]
fn flag_off_activates_without_a_grant_and_deactivate_keeps_filtering() {
    let mut session = open(false);
    let text = wg_text(CLIENT, &[(public_of([2; 32]), "192.0.2.1:51820", 0)]);
    import(&mut session, "a", &text, 1, None);
    session.activate("a", 1, None).unwrap();
    session.block_name("blocked.example");
    session.deactivate(1, None).unwrap();
    assert_eq!(session.active_id(), None);
    let mut scratch = [0_u8; 2048];
    let query = super::support::a_query("blocked.example");
    let packet = super::support::ipv4_udp([8, 8, 8, 8], 53, &query);
    let decision = session
        .on_packet(3, "app", &packet, 1, &mut scratch)
        .unwrap();
    assert_eq!(decision.outcome, FlowOutcome::Blocked);
    assert!(matches!(decision.egress, Egress::Inject { len } if len > 28));
}

#[test]
fn tor_profile_activates_when_ready_and_refuses_hop_chain() {
    let mut session = open(false);
    session.import_tor("tor-exit", "Tor Exit", 1).unwrap();
    assert_eq!(
        session.activate("tor-exit", 1, None),
        Err(Error::TorUnavailable)
    );
    assert_eq!(session.active_id(), None);

    session.tor_runtime_mut().force_ready_for_test();
    session.activate("tor-exit", 1, None).unwrap();
    assert_eq!(session.active_id(), Some("tor-exit"));
    assert!(session.tor_active());

    assert_eq!(
        session.set_hops(&["tor-exit"], 1),
        Err(Error::TorUnavailable)
    );
    assert_eq!(session.hop_ids(), Vec::<String>::new());

    session.deactivate(1, None).unwrap();
    assert_eq!(session.active_id(), None);
}

#[test]
fn tor_upstream_fail_closes_udp() {
    use crate::tor::TorFilterVerdict;
    use crate::tor::filter_tor_packet;

    let mut session = open(false);
    session.import_tor("tor-exit", "Tor Exit", 1).unwrap();
    session.tor_runtime_mut().force_ready_for_test();
    session.activate("tor-exit", 1, None).unwrap();

    let mut udp = vec![0u8; 28];
    udp[0] = 0x45;
    udp[9] = 17;
    udp[16..20].copy_from_slice(&[8, 8, 8, 8]);
    // Non-DNS UDP so the FullVpn DNS path does not intercept before Tor filter.
    udp[22..24].copy_from_slice(&5000u16.to_be_bytes());
    assert!(matches!(
        filter_tor_packet(&udp, true),
        TorFilterVerdict::DropUnsupported { .. }
    ));

    let mut scratch = [0_u8; 2048];
    let decision = session.on_packet(3, "app", &udp, 1, &mut scratch).unwrap();
    assert_eq!(decision.egress, crate::Egress::Drop);
}

#[test]
fn tor_upstream_tcp_relays_without_opening_stream_in_filter() {
    let mut session = open(false);
    session.import_tor("tor-exit", "Tor Exit", 1).unwrap();
    session.tor_runtime_mut().force_ready_for_test();
    session.activate("tor-exit", 1, None).unwrap();

    let mut tcp = vec![0u8; 40];
    tcp[0] = 0x45;
    tcp[9] = 6;
    tcp[16..20].copy_from_slice(&[1, 2, 3, 4]);
    tcp[20..22].copy_from_slice(&40_000u16.to_be_bytes());
    tcp[22..24].copy_from_slice(&443u16.to_be_bytes());
    let mut scratch = [0_u8; 2048];
    let decision = session.on_packet(3, "app", &tcp, 1, &mut scratch).unwrap();
    assert!(matches!(decision.egress, crate::Egress::Relay { .. }));
    assert_eq!(session.tor_runtime().unwrap().active_stream_count(), 0);
}

#[test]
fn tor_upstream_dns_is_synthetic_not_direct() {
    let mut session = open(false);
    session.import_tor("tor-exit", "Tor Exit", 1).unwrap();
    session.tor_runtime_mut().force_ready_for_test();
    session.activate("tor-exit", 1, None).unwrap();

    let query = super::support::a_query("example.com");
    let packet = super::support::ipv4_udp([8, 8, 8, 8], 53, &query);
    let mut scratch = [0_u8; 2048];
    let decision = session
        .on_packet(3, "app", &packet, 1, &mut scratch)
        .unwrap();
    assert!(matches!(decision.egress, crate::Egress::Inject { .. }));
    assert_ne!(decision.egress, crate::Egress::DirectDns);
    assert_ne!(decision.egress, crate::Egress::ForwardDns);
}

#[test]
fn tor_onion_aaaa_is_ula_and_clearnet_aaaa_stays_nodata() {
    let mut session = open(false);
    session.import_tor("tor-exit", "Tor Exit", 1).unwrap();
    session.tor_runtime_mut().force_ready_for_test();
    session.activate("tor-exit", 1, None).unwrap();

    let onion = aaaa_query("name.onion");
    let packet = super::support::ipv4_udp([8, 8, 8, 8], 53, &onion);
    let mut scratch = [0_u8; 2048];
    let decision = session
        .on_packet(3, "app", &packet, 1, &mut scratch)
        .unwrap();
    let crate::Egress::Inject { len } = decision.egress else {
        panic!(
            "onion AAAA should inject the ULA, got {:?}",
            decision.egress
        );
    };
    let ula = scratch[..len]
        .windows(4)
        .position(|word| word == [0xfc, 0x00, 0x70, 0x72])
        .expect("fc00:7072 prefix");
    let mut dest = [0_u8; 16];
    dest.copy_from_slice(&scratch[ula..ula + 16]);
    assert_ne!(dest[0] & 0xe0, 0x20);

    let clear = aaaa_query("example.com");
    let packet = super::support::ipv4_udp([8, 8, 8, 8], 53, &clear);
    let decision = session
        .on_packet(3, "app", &packet, 1, &mut scratch)
        .unwrap();
    let crate::Egress::Inject { len } = decision.egress else {
        panic!("clearnet AAAA should be NODATA, got {:?}", decision.egress);
    };
    assert!(
        !scratch[..len]
            .windows(4)
            .any(|word| word == [0xfc, 0x00, 0x70, 0x72])
    );

    let mut tcp = vec![0_u8; 60];
    tcp[0] = 0x60;
    tcp[4..6].copy_from_slice(&20_u16.to_be_bytes());
    tcp[6] = 6;
    tcp[7] = 64;
    tcp[24..40].copy_from_slice(&dest);
    tcp[40..42].copy_from_slice(&40_000_u16.to_be_bytes());
    tcp[42..44].copy_from_slice(&80_u16.to_be_bytes());
    tcp[52] = 0x50;
    let decision = session.on_packet(3, "app", &tcp, 1, &mut scratch).unwrap();
    assert!(matches!(decision.egress, crate::Egress::Relay { .. }));
    let host = crate::tor::filter::arti_connect_host(
        session.tor_runtime().unwrap().dns(),
        std::net::IpAddr::from(dest),
    );
    assert_eq!(host.as_deref(), Some("name.onion"));

    tcp[24..40].copy_from_slice(&[
        0xfc, 0x00, 0x70, 0x72, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x63,
    ]);
    let decision = session.on_packet(3, "app", &tcp, 1, &mut scratch).unwrap();
    assert_eq!(decision.egress, crate::Egress::Drop);
}

fn aaaa_query(name: &str) -> Vec<u8> {
    let mut query = super::support::a_query(name);
    let end = query.len();
    query[end - 4] = 0;
    query[end - 3] = 28;
    query
}
