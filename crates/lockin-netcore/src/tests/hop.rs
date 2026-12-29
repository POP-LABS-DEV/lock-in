use std::net::{IpAddr, SocketAddr};

use boringtun::noise::{Tunn, TunnResult};

use super::support::{
    allow_unresolved, b64, import, ipv4_tcp, ipv4_udp, open, public_of, server_for,
};
use crate::error::Error;
use crate::hop::{UnwindDropReason, UnwindResult};
use crate::openvpn::{DataChannelCrypto, DataCipher};
use crate::{Egress, PacketDecision, PollSend, Session};

const CLIENT: [u8; 32] = [10; 32];
const SERVER: [u8; 32] = [11; 32];
const MID_CLIENT: [u8; 32] = [12; 32];
const MID_SERVER: [u8; 32] = [13; 32];
const EXIT_CLIENT: [u8; 32] = [14; 32];
const EXIT_SERVER: [u8; 32] = [15; 32];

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

fn import_pair(
    session: &mut Session,
    id: &str,
    client: [u8; 32],
    server: [u8; 32],
    endpoint: &str,
) {
    let text = wg_allowed(client, public_of(server), endpoint, Some("0.0.0.0/0"));
    import(session, id, &text, 1, None);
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

fn handshake_staged(
    session: &mut Session,
    index: usize,
    server: &mut Tunn,
    from: SocketAddr,
    now: i64,
) {
    let mut scratch = [0_u8; 2048];
    let sent = session
        .poll_staged_hop(index, now, &mut scratch)
        .unwrap_or_else(|error| panic!("poll staged hop: {error}"));
    let PollSend::Datagram { len, .. } = sent else {
        panic!("expected handshake initiation on staged hop");
    };
    let init = scratch[..len].to_vec();
    let mut server_buf = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut server_buf) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("server did not answer staged handshake: {other:?}"),
    };
    session
        .receive_staged_hop(index, from, &response, now, &mut scratch)
        .unwrap_or_else(|error| panic!("receive staged hop: {error}"));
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

fn peel(server: &mut Tunn, datagram: &[u8]) -> Vec<u8> {
    let mut buf = [0_u8; 4096];
    match server.decapsulate(None, datagram, &mut buf) {
        TunnResult::WriteToTunnelV4(packet, _) | TunnResult::WriteToTunnelV6(packet, _) => {
            packet.to_vec()
        }
        other => panic!("did not decapsulate: {other:?}"),
    }
}

fn seal_server(server: &mut Tunn, packet: &[u8]) -> Vec<u8> {
    let mut buf = [0_u8; 4096];
    match server.encapsulate(packet, &mut buf) {
        TunnResult::WriteToNetwork(bytes) => bytes.to_vec(),
        other => panic!("server failed to encapsulate: {other:?}"),
    }
}

fn wrap_carrier_udp(dest: SocketAddr, payload: &[u8]) -> Vec<u8> {
    let udp_len = 8usize + payload.len();
    let total = 20usize + udp_len;
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = 17; // UDP
    packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
    let ip = match dest.ip() {
        IpAddr::V4(v4) => v4.octets(),
        IpAddr::V6(_) => [127, 0, 0, 1],
    };
    packet[16..20].copy_from_slice(&ip);
    packet[20..22].copy_from_slice(&51820_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&dest.port().to_be_bytes());
    packet[24..26].copy_from_slice(&u16::try_from(udp_len).unwrap().to_be_bytes());
    packet[28..28 + payload.len()].copy_from_slice(payload);
    packet
}

#[test]
fn test_two_hop_wireguard_roundtrip() {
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

    session.set_hops(&["entry", "exit"], 1_000).unwrap();
    assert_eq!(session.hop_ids(), ["entry", "exit"]);

    let entry_from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let exit_from: SocketAddr = "192.0.2.2:51820".parse().unwrap();
    let mut entry = server_for(CLIENT, SERVER);
    let mut exit = server_for(EXIT_CLIENT, EXIT_SERVER);

    handshake_hop(&mut session, 0, &mut entry, entry_from, 2_000);
    handshake_hop(&mut session, 1, &mut exit, exit_from, 2_000);

    // 1. Outbound traffic: TUN -> Exit -> Entry -> Physical
    let outbound_packet = ipv4_udp([203, 0, 113, 40], 9000, b"ping-2hop");
    let (decision, bytes) = drive(&mut session, 1, &outbound_packet, 3_000);
    let Egress::Upstream { endpoint, .. } = decision.egress else {
        panic!("expected upstream egress");
    };
    assert_eq!(endpoint, entry_from);

    // Entry peels outer hop
    let middle = peel(&mut entry, &bytes);
    let view = crate::packet::parse(&middle).expect("middle hop parsed");
    assert_eq!(view.dest, IpAddr::from([192, 0, 2, 2]));
    assert_eq!(view.dst_port, 51820);

    // Exit peels inner hop
    let final_payload = peel(&mut exit, view.payload);
    assert_eq!(final_payload, outbound_packet);

    // 2. Inbound reverse traffic: Exit -> Entry -> TUN unwinding
    let reply_tun_packet = ipv4_udp([10, 0, 0, 2], 9000, b"pong-2hop");
    let exit_carrier = seal_server(&mut exit, &reply_tun_packet);
    let wrapped_carrier = wrap_carrier_udp(exit_from, &exit_carrier);
    let entry_carrier = seal_server(&mut entry, &wrapped_carrier);

    let mut scratch = [0_u8; 4096];
    let unwind = session
        .unwind_hop_traffic(entry_from, &entry_carrier, 3_500, &mut scratch)
        .expect("unwind succeeds");
    assert_eq!(unwind, UnwindResult::TunPacket(reply_tun_packet));
}

#[test]
fn test_three_hop_wireguard_roundtrip() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    import_pair(&mut session, "entry", CLIENT, SERVER, "192.0.2.1:51820");
    import_pair(
        &mut session,
        "middle",
        MID_CLIENT,
        MID_SERVER,
        "192.0.2.2:51820",
    );
    import_pair(
        &mut session,
        "exit",
        EXIT_CLIENT,
        EXIT_SERVER,
        "192.0.2.3:51820",
    );

    session
        .set_hops(&["entry", "middle", "exit"], 1_000)
        .unwrap();
    assert_eq!(session.hop_ids(), ["entry", "middle", "exit"]);

    let entry_from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mid_from: SocketAddr = "192.0.2.2:51820".parse().unwrap();
    let exit_from: SocketAddr = "192.0.2.3:51820".parse().unwrap();

    let mut entry = server_for(CLIENT, SERVER);
    let mut mid = server_for(MID_CLIENT, MID_SERVER);
    let mut exit = server_for(EXIT_CLIENT, EXIT_SERVER);

    handshake_hop(&mut session, 0, &mut entry, entry_from, 2_000);
    handshake_hop(&mut session, 1, &mut mid, mid_from, 2_000);
    handshake_hop(&mut session, 2, &mut exit, exit_from, 2_000);

    // Outbound: TUN -> Exit -> Mid -> Entry
    let outbound_packet = ipv4_udp([203, 0, 113, 50], 8080, b"3hop_outbound");
    let (decision, bytes) = drive(&mut session, 1, &outbound_packet, 3_000);
    let Egress::Upstream { endpoint, .. } = decision.egress else {
        panic!("expected upstream egress");
    };
    assert_eq!(endpoint, entry_from);

    // Entry peels outermost layer
    let p_mid = peel(&mut entry, &bytes);
    let v_mid = crate::packet::parse(&p_mid).expect("mid hop parsed");
    assert_eq!(v_mid.dest, IpAddr::from([192, 0, 2, 2]));

    // Mid peels middle layer
    let p_exit = peel(&mut mid, v_mid.payload);
    let v_exit = crate::packet::parse(&p_exit).expect("exit hop parsed");
    assert_eq!(v_exit.dest, IpAddr::from([192, 0, 2, 3]));

    // Exit peels innermost layer to original payload
    let plain = peel(&mut exit, v_exit.payload);
    assert_eq!(plain, outbound_packet);

    // Inbound: Exit -> Mid -> Entry -> TUN unwinding
    let reply_packet = ipv4_udp([10, 0, 0, 2], 8080, b"3hop_inbound");
    let exit_sealed = seal_server(&mut exit, &reply_packet);
    let wrapped_exit = wrap_carrier_udp(exit_from, &exit_sealed);
    let mid_sealed = seal_server(&mut mid, &wrapped_exit);
    let wrapped_mid = wrap_carrier_udp(mid_from, &mid_sealed);
    let entry_sealed = seal_server(&mut entry, &wrapped_mid);

    let mut scratch = [0_u8; 4096];
    let unwind = session
        .unwind_hop_traffic(entry_from, &entry_sealed, 3_500, &mut scratch)
        .expect("unwind succeeds");
    assert_eq!(unwind, UnwindResult::TunPacket(reply_packet));
}

#[test]
fn test_two_hop_heterogeneous_wireguard_openvpn() {
    let mut session = open(false);
    allow_unresolved(&mut session);

    import_pair(&mut session, "wg-entry", CLIENT, SERVER, "192.0.2.1:51820");
    let ovpn_text = "client\ndev tun\nproto udp\nremote 192.0.2.2 1194\ncipher AES-256-GCM\n";
    session
        .import_openvpn("ovpn-exit", "OpenVPN Exit", ovpn_text, 1_000)
        .unwrap();

    // Direct is not an encrypted overlay; chain is WG entry → OVPN exit only.
    session.set_hops(&["wg-entry", "ovpn-exit"], 1_000).unwrap();
    assert_eq!(session.hop_ids(), ["wg-entry", "ovpn-exit"]);

    let key = [0x55u8; 32];
    let iv = [0xAAu8; 8];
    let client_crypto =
        DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv).unwrap();
    session.set_hop_openvpn_crypto(1, client_crypto).unwrap();

    let mut server_crypto =
        DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv).unwrap();

    let entry_from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut entry = server_for(CLIENT, SERVER);
    handshake_hop(&mut session, 0, &mut entry, entry_from, 2_000);

    let outbound_packet = ipv4_udp([203, 0, 113, 60], 80, b"heterogeneous_outbound");
    let (decision, bytes) = drive(&mut session, 1, &outbound_packet, 3_000);
    let Egress::Upstream { endpoint, .. } = decision.egress else {
        panic!("expected upstream egress");
    };
    assert_eq!(endpoint, entry_from);

    let middle_raw = peel(&mut entry, &bytes);
    let view_mid = crate::packet::parse(&middle_raw).expect("middle parsed");
    assert_eq!(view_mid.dest, IpAddr::from([192, 0, 2, 2]));
    assert_eq!(view_mid.dst_port, 1194);

    let data_pkt = crate::openvpn::DataPacketV2::parse(view_mid.payload).expect("ovpn data v2");
    let decrypted_ip = server_crypto
        .decrypt_v2(&data_pkt)
        .expect("ovpn decapsulate");
    assert_eq!(decrypted_ip, outbound_packet);

    let reply_packet = ipv4_udp([10, 0, 0, 2], 80, b"heterogeneous_inbound");
    let ovpn_reply_pkt = server_crypto
        .encrypt_v2(&reply_packet)
        .expect("ovpn encrypt");
    let ovpn_reply_bytes = ovpn_reply_pkt.serialize();
    let mid_addr: SocketAddr = "192.0.2.2:1194".parse().unwrap();
    let wrapped_mid = wrap_carrier_udp(mid_addr, &ovpn_reply_bytes);
    let entry_carrier = seal_server(&mut entry, &wrapped_mid);

    let mut scratch = [0_u8; 4096];
    let unwind = session
        .unwind_hop_traffic(entry_from, &entry_carrier, 3_500, &mut scratch)
        .expect("unwind succeeds");
    assert_eq!(unwind, UnwindResult::TunPacket(reply_packet));
}

#[test]
fn test_direct_only_staged_chain_is_not_ready() {
    let mut session = open(false);
    session.stage_hops(&["direct"], 1_000).unwrap();
    assert!(!session.is_staged_ready(3_000));
    assert!(!session.verify_staged_chain(3_000));
}

#[test]
fn test_tor_and_direct_hops_refuse_identity_copy() {
    let mut tor = crate::hop::TorHop::new("tor", 1, [1; 8]);
    assert!(!tor.is_ready);
    tor.set_ready(true);
    assert!(!tor.is_ready);
    assert_eq!(tor.encapsulate(b"ip").unwrap_err(), Error::TorUnavailable);
    assert_eq!(tor.decapsulate(b"ip").unwrap_err(), Error::TorUnavailable);

    let mut direct = crate::hop::DirectHop::new("direct");
    assert!(!direct.is_ready);
    assert_eq!(direct.encapsulate(b"ip").unwrap_err(), Error::NoEndpoint);
    assert_eq!(direct.decapsulate(b"ip").unwrap_err(), Error::NoEndpoint);
}

#[test]
fn test_heterogeneous_unwind_fails_on_tampered_or_invalid_tag() {
    let mut session = open(false);
    allow_unresolved(&mut session);

    import_pair(&mut session, "wg-entry", CLIENT, SERVER, "192.0.2.1:51820");
    let ovpn_text = "client\ndev tun\nproto udp\nremote 192.0.2.2 1194\ncipher AES-256-GCM\n";
    session
        .import_openvpn("ovpn-exit", "OpenVPN Exit", ovpn_text, 1_000)
        .unwrap();
    session.set_hops(&["wg-entry", "ovpn-exit"], 1_000).unwrap();

    let key = [0x55u8; 32];
    let iv = [0xAAu8; 8];
    let client_crypto =
        DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv).unwrap();
    session.set_hop_openvpn_crypto(1, client_crypto).unwrap();

    let entry_from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut entry = server_for(CLIENT, SERVER);
    handshake_hop(&mut session, 0, &mut entry, entry_from, 2_000);

    let p_init = ipv4_udp([203, 0, 113, 60], 80, b"init");
    let (_, bytes_init) = drive(&mut session, 1, &p_init, 2_500);
    let _ = peel(&mut entry, &bytes_init);

    let tampered_ovpn_bytes = vec![0x30, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
    let mid_addr: SocketAddr = "192.0.2.2:1194".parse().unwrap();
    let wrapped = wrap_carrier_udp(mid_addr, &tampered_ovpn_bytes);
    let carrier = seal_server(&mut entry, &wrapped);

    let mut scratch = [0_u8; 4096];
    let unwind = session
        .unwind_hop_traffic(entry_from, &carrier, 3_000, &mut scratch)
        .expect("unwind runs");
    assert_eq!(
        unwind,
        UnwindResult::Dropped(UnwindDropReason::AuthenticationFailed)
    );
}

#[test]
fn test_make_before_break_transition() {
    let mut session = open(false);
    allow_unresolved(&mut session);

    import_pair(&mut session, "entry", CLIENT, SERVER, "192.0.2.1:51820");
    import_pair(
        &mut session,
        "mid",
        MID_CLIENT,
        MID_SERVER,
        "192.0.2.2:51820",
    );
    import_pair(
        &mut session,
        "exit",
        EXIT_CLIENT,
        EXIT_SERVER,
        "192.0.2.3:51820",
    );

    // 1. Initial 2-hop active chain ["entry", "exit"]
    session.set_hops(&["entry", "exit"], 1_000).unwrap();
    assert_eq!(session.hop_ids(), ["entry", "exit"]);

    let entry_from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mid_from: SocketAddr = "192.0.2.2:51820".parse().unwrap();
    let exit_from: SocketAddr = "192.0.2.3:51820".parse().unwrap();

    let mut entry = server_for(CLIENT, SERVER);
    let mut exit = server_for(EXIT_CLIENT, EXIT_SERVER);

    handshake_hop(&mut session, 0, &mut entry, entry_from, 2_000);
    handshake_hop(&mut session, 1, &mut exit, exit_from, 2_000);

    // Verify 2-hop active chain is transmitting
    // Ordinary hop traffic. 203.0.113.10 is the configured DNS sink and is refused locally.
    let p1 = ipv4_udp([203, 0, 113, 11], 80, b"active_2hop");
    let (d1, bytes1) = drive(&mut session, 1, &p1, 2_500);
    assert!(matches!(d1.egress, Egress::Upstream { .. }));
    let peeled_mid = peel(&mut entry, &bytes1);
    let view_entry = crate::packet::parse(&peeled_mid).unwrap();
    let peeled = peel(&mut exit, view_entry.payload);
    assert_eq!(peeled, p1);

    // 2. Stage newly requested 3-hop chain ["entry", "mid", "exit"]
    session
        .stage_hops(&["entry", "mid", "exit"], 3_000)
        .unwrap();
    assert_eq!(
        session.staged_hop_ids(),
        Some(vec![
            "entry".to_string(),
            "mid".to_string(),
            "exit".to_string()
        ])
    );
    // Active chain remains unchanged!
    assert_eq!(session.hop_ids(), ["entry", "exit"]);

    // Active chain continues servicing traffic while staged chain establishes!
    let (d_ongoing, bytes_ongoing) = drive(&mut session, 1, &p1, 3_100);
    assert!(matches!(d_ongoing.egress, Egress::Upstream { .. }));
    let peeled_mid_ongoing = peel(&mut entry, &bytes_ongoing);
    let view_entry_ongoing = crate::packet::parse(&peeled_mid_ongoing).unwrap();
    let peeled_ongoing = peel(&mut exit, view_entry_ongoing.payload);
    assert_eq!(peeled_ongoing, p1);

    // Staged chain is not verified yet
    assert!(!session.is_staged_ready(3_100));
    assert_eq!(session.commit_staged_hops().unwrap_err(), Error::BadConfig);

    // Complete handshakes on staged chain
    let mut staged_entry = server_for(CLIENT, SERVER);
    let mut staged_mid = server_for(MID_CLIENT, MID_SERVER);
    let mut staged_exit = server_for(EXIT_CLIENT, EXIT_SERVER);

    handshake_staged(&mut session, 0, &mut staged_entry, entry_from, 3_200);
    handshake_staged(&mut session, 1, &mut staged_mid, mid_from, 3_200);
    handshake_staged(&mut session, 2, &mut staged_exit, exit_from, 3_200);

    // Staged chain is ready and verified
    assert!(session.verify_staged_chain(3_300));

    // 3. Atomically commit the transition
    session.commit_staged_hops().unwrap();
    assert_eq!(session.staged_hop_ids(), None);
    assert_eq!(session.hop_ids(), ["entry", "mid", "exit"]);

    // 4. Traffic now flows seamlessly over the 3-hop chain!
    let p_new = ipv4_udp([203, 0, 113, 20], 80, b"new_3hop");
    let (d_new, bytes_new) = drive(&mut session, 1, &p_new, 3_500);
    assert!(matches!(d_new.egress, Egress::Upstream { .. }));

    let p_mid_new = peel(&mut staged_entry, &bytes_new);
    let v_mid = crate::packet::parse(&p_mid_new).unwrap();
    let p_exit_new = peel(&mut staged_mid, v_mid.payload);
    let v_exit = crate::packet::parse(&p_exit_new).unwrap();
    let final_plain = peel(&mut staged_exit, v_exit.payload);
    assert_eq!(final_plain, p_new);
}

#[test]
fn test_make_before_break_abort_leaves_active_chain() {
    let mut session = open(false);
    allow_unresolved(&mut session);

    import_pair(&mut session, "entry", CLIENT, SERVER, "192.0.2.1:51820");
    import_pair(
        &mut session,
        "exit",
        EXIT_CLIENT,
        EXIT_SERVER,
        "192.0.2.3:51820",
    );

    session.set_hops(&["entry", "exit"], 1_000).unwrap();
    assert_eq!(session.hop_ids(), ["entry", "exit"]);

    // Stage new chain but abort
    session.stage_hops(&["entry", "exit"], 2_000).unwrap();
    assert!(session.staged_hop_ids().is_some());

    session.abort_staged_hops();
    assert_eq!(session.staged_hop_ids(), None);
    assert_eq!(session.hop_ids(), ["entry", "exit"]);
}

#[test]
fn test_strict_fail_closed_on_broken_hop() {
    let mut session = open(false);
    allow_unresolved(&mut session);

    import_pair(&mut session, "entry", CLIENT, SERVER, "192.0.2.1:51820");
    import_pair(
        &mut session,
        "mid",
        MID_CLIENT,
        MID_SERVER,
        "192.0.2.2:51820",
    );
    import_pair(
        &mut session,
        "exit",
        EXIT_CLIENT,
        EXIT_SERVER,
        "192.0.2.3:51820",
    );

    session.set_hops(&["entry", "mid", "exit"], 1_000).unwrap();

    let entry_from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mid_from: SocketAddr = "192.0.2.2:51820".parse().unwrap();
    let exit_from: SocketAddr = "192.0.2.3:51820".parse().unwrap();

    let mut entry = server_for(CLIENT, SERVER);
    let mut mid = server_for(MID_CLIENT, MID_SERVER);
    let mut exit = server_for(EXIT_CLIENT, EXIT_SERVER);

    handshake_hop(&mut session, 0, &mut entry, entry_from, 2_000);
    handshake_hop(&mut session, 1, &mut mid, mid_from, 2_000);
    handshake_hop(&mut session, 2, &mut exit, exit_from, 2_000);

    // Break middle hop!
    session.break_hop(1).unwrap();

    // Outbound traffic must be dropped immediately without leaking
    let packet = ipv4_udp([203, 0, 113, 99], 80, b"should_drop");
    let (decision, bytes) = drive(&mut session, 1, &packet, 3_000);
    assert_eq!(decision.egress, Egress::Drop);
    assert_eq!(bytes, [] as [u8; 0]);

    // Inbound traffic must also be dropped fail-closed
    let dummy_carrier = [0u8; 100];
    let mut scratch = [0_u8; 2048];
    let unwind = session
        .unwind_hop_traffic(entry_from, &dummy_carrier, 3_500, &mut scratch)
        .expect("unwind runs");
    assert_eq!(unwind, UnwindResult::Dropped(UnwindDropReason::HopBroken));
}

fn outer_tor(session: &Session) -> &crate::hop::TorHop {
    session
        .active_chain
        .as_ref()
        .and_then(|chain| chain.hops.first())
        .and_then(crate::hop::HopNode::as_tor)
        .expect("outer tor hop")
}

#[test]
fn tor_is_only_the_outer_hop_over_an_inner_tunnel() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    session.import_tor("tor", "Tor", 1).unwrap();
    session.import_tor("tor-b", "Tor B", 1).unwrap();
    import_pair(&mut session, "wg", CLIENT, SERVER, "192.0.2.1:51820");

    assert_eq!(session.set_hops(&["tor"], 1), Err(Error::TorUnavailable));
    assert_eq!(session.set_hops(&["wg", "tor"], 1), Err(Error::UdpOverTor));
    assert_eq!(
        session.set_hops(&["tor", "direct"], 1),
        Err(Error::TorUnavailable)
    );
    assert_eq!(session.hop_ids(), Vec::<String>::new());

    session.set_hops(&["tor", "wg"], 1).unwrap();
    assert_eq!(session.hop_ids(), ["tor", "wg"]);
    assert!(!session.active_chain.as_ref().unwrap().is_ready(1));
    assert!(!outer_tor(&session).is_ready);
    assert_eq!(outer_tor(&session).underlay_dials(), 0);
}

#[test]
fn tor_outer_wireguard_exchanges_guard_bytes_without_a_host_socket() {
    use crate::tor::arti_engine::{bootstrap_reply, guard_open_frame, user_frame};

    let mut session = open(false);
    allow_unresolved(&mut session);
    session.import_tor("tor", "Tor", 1_000).unwrap();
    import_pair(&mut session, "wg", CLIENT, SERVER, "192.0.2.1:51820");
    session.set_hops(&["tor", "wg"], 1_000).unwrap();
    assert!(!session.active_chain.as_ref().unwrap().is_ready(1_000));

    let from: SocketAddr = "192.0.2.1:51820".parse().unwrap();
    let mut server = server_for(CLIENT, SERVER);
    let mut scratch = [0_u8; 2048];

    let sent = session.poll(2_000, &mut scratch).unwrap();
    let PollSend::Datagram { len, .. } = sent else {
        panic!("expected inner handshake");
    };
    let init = scratch[..len].to_vec();
    let mut server_buf = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut server_buf) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("server did not answer the handshake: {other:?}"),
    };
    session
        .receive_upstream(from, &response, 2_000, &mut scratch)
        .unwrap();
    assert!(!outer_tor(&session).is_ready);

    let sent = session.poll(2_100, &mut scratch).unwrap();
    let PollSend::Datagram { len, endpoint } = sent else {
        panic!("expected guard segment");
    };
    assert_eq!(endpoint, from);
    let sealed = scratch[..len].to_vec();
    let plain = peel(&mut server, &sealed);
    let view = crate::packet::parse(&plain).expect("guard tcp segment");
    let guard = guard_open_frame("192.0.2.1:443".parse().unwrap());
    assert_eq!(view.payload, guard.as_slice());

    let reply = ipv4_tcp([192, 0, 2, 1], 443, &bootstrap_reply());
    let carrier = seal_server(&mut server, &reply);
    session
        .receive_upstream(from, &carrier, 2_200, &mut scratch)
        .unwrap();

    assert_eq!(outer_tor(&session).guard_received(), bootstrap_reply());
    assert!(outer_tor(&session).is_ready);
    assert!(session.active_chain.as_ref().unwrap().is_ready(2_200));
    assert_eq!(outer_tor(&session).underlay_dials(), 0);

    let user = ipv4_tcp([203, 0, 113, 9], 80, b"GET /");
    let decision = session
        .on_packet(1, "app", &user, 2_300, &mut scratch)
        .unwrap();
    let Egress::Upstream { len, endpoint } = decision.egress else {
        panic!("user tcp should leave through the inner hop");
    };
    assert_eq!(endpoint, from);
    let plain = peel(&mut server, &scratch[..len]);
    let view = crate::packet::parse(&plain).expect("user tcp segment");
    assert_eq!(view.payload, user_frame(b"GET /").as_slice());
}

#[test]
fn tor_outer_openvpn_exchanges_guard_bytes_and_drops_with_the_inner_hop() {
    use crate::tor::arti_engine::{bootstrap_reply, guard_open_frame};

    let mut session = open(false);
    allow_unresolved(&mut session);
    session.import_tor("tor", "Tor", 1_000).unwrap();
    let text = "client\ndev tun\nproto udp\nremote 192.0.2.2 1194\ncipher AES-256-GCM\n";
    session
        .import_openvpn("ovpn", "OpenVPN", text, 1_000)
        .unwrap();
    session.set_hops(&["tor", "ovpn"], 1_000).unwrap();

    let key = [0x55_u8; 32];
    let iv = [0xAA_u8; 8];
    let client_crypto =
        DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv).unwrap();
    session.set_hop_openvpn_crypto(1, client_crypto).unwrap();
    let mut server_crypto =
        DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv).unwrap();

    let mut scratch = [0_u8; 2048];
    let sent = session.poll(2_000, &mut scratch).unwrap();
    let PollSend::Datagram { len, endpoint } = sent else {
        panic!("expected guard segment");
    };
    let remote: SocketAddr = "192.0.2.2:1194".parse().unwrap();
    assert_eq!(endpoint, remote);
    let data_pkt = crate::openvpn::DataPacketV2::parse(&scratch[..len]).expect("ovpn data");
    let plain = server_crypto.decrypt_v2(&data_pkt).expect("ovpn decrypt");
    let view = crate::packet::parse(&plain).expect("guard tcp segment");
    assert_eq!(
        view.payload,
        guard_open_frame("192.0.2.1:443".parse().unwrap()).as_slice()
    );

    let reply = ipv4_tcp([192, 0, 2, 2], 1194, &bootstrap_reply());
    let encrypted = server_crypto
        .encrypt_v2(&reply)
        .expect("ovpn encrypt")
        .serialize();
    session
        .receive_upstream(remote, &encrypted, 2_100, &mut scratch)
        .unwrap();
    assert_eq!(outer_tor(&session).guard_received(), bootstrap_reply());
    assert!(outer_tor(&session).is_ready);
    assert!(session.active_chain.as_ref().unwrap().is_ready(2_100));
    assert_eq!(outer_tor(&session).underlay_dials(), 0);

    session
        .active_chain
        .as_mut()
        .expect("chain")
        .mark_hop_broken(1);
    let sent = session.poll(2_200, &mut scratch).unwrap();
    assert!(matches!(sent, PollSend::Idle));
    assert!(!outer_tor(&session).is_ready);
    assert!(!outer_tor(&session).inner_ready());
    assert_eq!(outer_tor(&session).guard_received(), Vec::<u8>::new());
    assert_eq!(outer_tor(&session).underlay_dials(), 0);
}

#[test]
fn tor_over_tor_keeps_user_bytes_off_the_inner_stream() {
    use crate::tor::arti_engine::{bootstrap_reply, guard_open_frame};

    let mut session = open(false);
    allow_unresolved(&mut session);
    session.import_tor("tor", "Tor", 1).unwrap();
    session.import_tor("tor-b", "Tor B", 1).unwrap();
    session.set_hops(&["tor", "tor-b"], 1).unwrap();
    let mut scratch = [0_u8; 64];
    let sent = session.poll(2_000, &mut scratch).unwrap();
    assert!(matches!(sent, PollSend::Idle));
    let guard = guard_open_frame("192.0.2.1:443".parse().unwrap());
    {
        let inner = session
            .active_chain
            .as_ref()
            .unwrap()
            .hops
            .get(1)
            .and_then(crate::hop::HopNode::as_tor)
            .unwrap();
        assert_eq!(inner.carried(), guard.as_slice());
        assert_eq!(inner.underlay_dials(), 0);
    }
    session
        .active_chain
        .as_mut()
        .unwrap()
        .hops
        .first_mut()
        .and_then(crate::hop::HopNode::as_tor_mut)
        .unwrap()
        .deliver_guard_bytes(&bootstrap_reply());
    session
        .active_chain
        .as_mut()
        .unwrap()
        .hops
        .first_mut()
        .and_then(crate::hop::HopNode::as_tor_mut)
        .unwrap()
        .write_user(b"GET /")
        .unwrap();
    let inner = session
        .active_chain
        .as_ref()
        .unwrap()
        .hops
        .get(1)
        .and_then(crate::hop::HopNode::as_tor)
        .unwrap();
    assert!(!inner.carried().windows(5).any(|window| window == b"GET /"));
    assert_eq!(outer_tor(&session).underlay_dials(), 0);
}

#[test]
fn openvpn_tcp_over_tor_does_not_dial_the_peer() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    let udp = "client\ndev tun\nproto udp\nremote 192.0.2.2 1194\ncipher AES-256-GCM\n";
    session.import_openvpn("udp", "UDP", udp, 1).unwrap();
    session.import_tor("tor", "Tor", 1).unwrap();
    assert_eq!(session.set_hops(&["udp", "tor"], 1), Err(Error::UdpOverTor));
    let tcp = "client\ndev tun\nproto tcp\nremote 192.0.2.2 443\ncipher AES-256-GCM\n";
    session.import_openvpn("tcp", "TCP", tcp, 1).unwrap();
    session.set_hops(&["tcp", "tor"], 1).unwrap();
    let key = [0x55_u8; 32];
    let iv = [0xAA_u8; 8];
    let crypto =
        DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv).unwrap();
    session.set_hop_openvpn_crypto(0, crypto).unwrap();
    let mut scratch = [0_u8; 2048];
    let sent = session.poll(2_000, &mut scratch).unwrap();
    assert!(matches!(sent, PollSend::Idle));
    let remote: SocketAddr = "192.0.2.2:443".parse().unwrap();
    let inner = session
        .active_chain
        .as_ref()
        .unwrap()
        .hops
        .get(1)
        .and_then(crate::hop::HopNode::as_tor)
        .unwrap();
    assert_eq!(inner.dialed(), Some(remote));
    assert_ne!(inner.carried().len(), 0);
    assert_eq!(inner.underlay_dials(), 0);
}

#[test]
fn single_hop_openvpn_seals_ciphertext_into_scratch_and_routes_through_tunnel() {
    let mut session = open(false);
    allow_unresolved(&mut session);
    let ovpn = "client\ndev tun\nproto udp\nremote 192.0.2.2 1194\ncipher AES-256-GCM\n";
    session.import_openvpn("ovpn", "OVPN", ovpn, 1).unwrap();
    session.set_hops(&["ovpn"], 1).unwrap();

    let key = [0x42_u8; 32];
    let iv = [0x24_u8; 8];
    let client_crypto =
        DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv).unwrap();
    let mut server_crypto =
        DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv).unwrap();
    session.set_hop_openvpn_crypto(0, client_crypto).unwrap();

    let packet = ipv4_udp([198, 51, 100, 5], 443, b"hello-openvpn");
    let mut scratch = [0_u8; 2048];
    let decision = session
        .on_packet(10, "com.example", &packet, 2_000, &mut scratch)
        .unwrap();
    assert_eq!(
        decision.outcome,
        lockin_proto::network::v1::FlowOutcome::Allowed
    );
    let Egress::Upstream { len, endpoint } = decision.egress else {
        panic!(
            "single-hop OpenVPN must route through Egress::Upstream, got {:?}",
            decision.egress
        );
    };
    assert_eq!(endpoint, "192.0.2.2:1194".parse::<SocketAddr>().unwrap());
    assert!(len > packet.len());
    // Verify scratch actually contains the encrypted OpenVPN packet (not zeros!)
    // and decrypts back to the original IP packet.
    let parsed = crate::openvpn::DataPacketV2::parse(&scratch[..len]).unwrap();
    let decrypted = server_crypto.decrypt_v2(&parsed).unwrap();
    assert_eq!(decrypted.as_slice(), packet.as_slice());
}
