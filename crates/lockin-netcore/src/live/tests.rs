use std::net::IpAddr;

use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use lockin_proto::network::v1::{WireGuardConfig, WireGuardPeer};

use super::{LiveTunnel, Seal};

const CLIENT: [u8; 32] = [4; 32];
const WIDE: [u8; 32] = [5; 32];
const NARROW: [u8; 32] = [6; 32];
const NOW: i64 = 5_000;

#[test]
fn longer_allowed_prefix_encapsulates_ahead_of_the_active_peer() {
    let (mut tunnel, _) = LiveTunnel::open("a", &config(), NOW, 0).unwrap();
    assert_eq!(tunnel.active_index(), 0);
    let mut wide = server(WIDE);
    let mut narrow = server(NARROW);
    finish(&mut tunnel.peers[0].tunn, &mut wide);
    finish(&mut tunnel.peers[1].tunn, &mut narrow);

    let mut scratch = [0_u8; 2048];
    let wide_packet = ipv4([198, 51, 100, 8], b"wide");
    let narrow_packet = ipv4([203, 0, 113, 9], b"narrow");
    let (wide_at, wide_bytes) = sealed(&mut tunnel, &wide_packet, &mut scratch);
    assert_eq!(wide_at, "192.0.2.1:51820".parse().unwrap());
    assert_eq!(peel(&mut wide, &wide_bytes), wide_packet);
    let (narrow_at, narrow_bytes) = sealed(&mut tunnel, &narrow_packet, &mut scratch);
    assert_eq!(narrow_at, "192.0.2.2:51820".parse().unwrap());
    assert_eq!(peel(&mut narrow, &narrow_bytes), narrow_packet);
    assert_eq!(tunnel.active_index(), 0);
}

fn config() -> WireGuardConfig {
    WireGuardConfig {
        private_key: CLIENT.to_vec(),
        addresses: vec!["10.0.0.2/32".to_owned()],
        dns: Vec::new(),
        mtu: 1280,
        peers: vec![
            peer(WIDE, "192.0.2.1:51820", "0.0.0.0/0"),
            peer(NARROW, "192.0.2.2:51820", "203.0.113.0/24"),
        ],
    }
}

fn peer(secret: [u8; 32], endpoint: &str, allowed: &str) -> WireGuardPeer {
    WireGuardPeer {
        public_key: public_of(secret).to_vec(),
        preshared_key: Vec::new(),
        endpoint: endpoint.to_owned(),
        allowed_ips: vec![allowed.to_owned()],
        persistent_keepalive_seconds: 0,
    }
}

fn public_of(secret: [u8; 32]) -> [u8; 32] {
    PublicKey::from(&StaticSecret::from(secret)).to_bytes()
}

fn server(secret: [u8; 32]) -> Tunn {
    Tunn::new(
        StaticSecret::from(secret),
        PublicKey::from(public_of(CLIENT)),
        None,
        None,
        9,
        None,
    )
}

fn finish(tunn: &mut Tunn, server: &mut Tunn) {
    let mut scratch = [0_u8; 2048];
    let init = match tunn.format_handshake_initiation(&mut scratch, false) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("initiation: {other:?}"),
    };
    let mut server_buf = [0_u8; 2048];
    let response = match server.decapsulate(None, &init, &mut server_buf) {
        TunnResult::WriteToNetwork(buf) => buf.to_vec(),
        other => panic!("response: {other:?}"),
    };
    match tunn.decapsulate(Some(IpAddr::from([192, 0, 2, 1])), &response, &mut scratch) {
        TunnResult::WriteToNetwork(_) => {}
        other => panic!("client finish: {other:?}"),
    }
}

fn sealed(
    tunnel: &mut LiveTunnel,
    packet: &[u8],
    scratch: &mut [u8],
) -> (std::net::SocketAddr, Vec<u8>) {
    let Seal::Data { len, endpoint } = tunnel.encapsulate(packet, NOW, scratch).unwrap() else {
        panic!("packet was not encapsulated");
    };
    (endpoint, scratch[..len].to_vec())
}

fn peel(server: &mut Tunn, datagram: &[u8]) -> Vec<u8> {
    let mut buf = [0_u8; 2048];
    match server.decapsulate(None, datagram, &mut buf) {
        TunnResult::WriteToTunnelV4(packet, _) | TunnResult::WriteToTunnelV6(packet, _) => {
            packet.to_vec()
        }
        other => panic!("peer did not accept the packet: {other:?}"),
    }
}

fn ipv4(dst: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let total = 28 + payload.len();
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
    packet[16..20].copy_from_slice(&dst);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&9_u16.to_be_bytes());
    packet[24..26].copy_from_slice(&u16::try_from(8 + payload.len()).unwrap().to_be_bytes());
    packet[28..].copy_from_slice(payload);
    packet
}
