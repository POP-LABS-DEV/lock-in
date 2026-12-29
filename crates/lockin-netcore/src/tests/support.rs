use base64::Engine;
use std::fmt::Write;

use base64::engine::general_purpose::STANDARD;
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use lockin_proto::commitment::v1::{
    Grant, GrantScope, NetworkProtections, UpstreamChangeGrant, grant_scope,
};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::network::v1::{
    NetworkMode, NetworkPolicy, QuicHandling, ResolverPolicy, TunnelSignature, UnresolvedAction,
    WireGuardConfig,
};
use ring::signature::{Ed25519KeyPair, KeyPair};

use crate::quic::craft_client_initial;
use crate::wgquick::parse_wg_quick;
use crate::{PollSend, Session, SessionConfig, config_sha256};

const SEED: [u8; 32] = [9; 32];

pub(crate) fn device_key() -> [u8; 32] {
    let pair = Ed25519KeyPair::from_seed_unchecked(&SEED).unwrap();
    pair.public_key().as_ref().try_into().unwrap()
}

pub(crate) fn sign(config: &WireGuardConfig) -> TunnelSignature {
    let pair = Ed25519KeyPair::from_seed_unchecked(&SEED).unwrap();
    let digest = config_sha256(config).unwrap();
    let signature = pair.sign(&digest);
    TunnelSignature {
        device_public_key: pair.public_key().as_ref().to_vec(),
        config_sha256: digest.to_vec(),
        signature: signature.as_ref().to_vec(),
        signed_at_unix_ms: 1,
    }
}

pub(crate) fn grant(id: &str, start: i64, end: i64) -> Grant {
    Grant {
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::UpstreamChange(UpstreamChangeGrant {
                upstream_id: id.to_owned(),
            })),
        }),
        starts_at_unix_ms: start,
        ends_at_unix_ms: end,
        ..Grant::default()
    }
}

pub(crate) fn open(guard: bool) -> Session {
    Session::open(SessionConfig {
        device_public_key: device_key(),
        protections: NetworkProtections {
            guard_upstreams: guard,
            ..NetworkProtections::default()
        },
        policy: NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            unresolved: i32::from(UnresolvedAction::Inspect),
            quic: i32::from(QuicHandling::ParseInitial),
            resolver: Some(ResolverPolicy {
                sinkhole_address: "203.0.113.10".to_owned(),
                max_ttl_seconds: 30,
                ..ResolverPolicy::default()
            }),
            ..NetworkPolicy::default()
        },
    })
}

pub(crate) fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub(crate) fn public_of(secret: [u8; 32]) -> [u8; 32] {
    PublicKey::from(&StaticSecret::from(secret)).to_bytes()
}

pub(crate) fn wg_text(private: [u8; 32], peers: &[([u8; 32], &str, i32)]) -> String {
    let mut text = format!(
        "[Interface]\nPrivateKey = {}\nAddress = 10.0.0.2/32\nMTU = 1280\n",
        b64(&private)
    );
    for (public, endpoint, keepalive) in peers {
        let _ = write!(
            text,
            "\n[Peer]\nPublicKey = {}\nEndpoint = {endpoint}\nAllowedIPs = 0.0.0.0/0\nPersistentKeepalive = {keepalive}\n",
            b64(public)
        );
    }
    text
}

pub(crate) fn import(session: &mut Session, id: &str, text: &str, now: i64, grant: Option<&Grant>) {
    let config = parse_wg_quick(text).unwrap();
    session
        .import_wg_quick(id, id, text, sign(&config), now, grant)
        .unwrap();
}

pub(crate) fn a_query(name: &str) -> Vec<u8> {
    let mut out = vec![
        0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    for label in name.split('.') {
        let bytes = label.as_bytes();
        out.push(u8::try_from(bytes.len()).unwrap());
        out.extend_from_slice(bytes);
    }
    out.push(0);
    out.extend_from_slice(&1_u16.to_be_bytes());
    out.extend_from_slice(&1_u16.to_be_bytes());
    out
}

pub(crate) fn a_response(name: &str, ip: [u8; 4], ttl: u32) -> Vec<u8> {
    let mut msg = a_query(name);
    msg[2] = 0x81;
    msg[3] = 0x80;
    msg[7] = 1;
    msg.extend_from_slice(&[0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01]);
    msg.extend_from_slice(&ttl.to_be_bytes());
    msg.extend_from_slice(&4_u16.to_be_bytes());
    msg.extend_from_slice(&ip);
    msg
}

pub(crate) fn ipv4_udp(dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
    let total = 28 + payload.len();
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = 17;
    packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
    packet[16..20].copy_from_slice(&dst);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&dport.to_be_bytes());
    packet[24..26].copy_from_slice(&u16::try_from(8 + payload.len()).unwrap().to_be_bytes());
    packet[28..].copy_from_slice(payload);
    packet
}

pub(crate) fn ipv4_tcp(dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
    let total = 40 + payload.len();
    let mut packet = vec![0_u8; total];
    packet[0] = 0x45;
    packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
    packet[8] = 64;
    packet[9] = 6;
    packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
    packet[16..20].copy_from_slice(&dst);
    packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
    packet[22..24].copy_from_slice(&dport.to_be_bytes());
    packet[32] = 0x50;
    packet[40..].copy_from_slice(payload);
    packet
}

pub(crate) fn tls_hello(sni: &str) -> Vec<u8> {
    let name = sni.as_bytes();
    let sni_body = 5 + name.len();
    let ext_total = 4 + sni_body;
    let mut body = Vec::new();
    body.extend_from_slice(&0x0303_u16.to_be_bytes());
    body.extend_from_slice(&[0x11; 32]);
    body.push(0);
    body.extend_from_slice(&2_u16.to_be_bytes());
    body.extend_from_slice(&0x1301_u16.to_be_bytes());
    body.push(1);
    body.push(0);
    body.extend_from_slice(&u16::try_from(ext_total).unwrap().to_be_bytes());
    body.extend_from_slice(&0_u16.to_be_bytes());
    body.extend_from_slice(&u16::try_from(sni_body).unwrap().to_be_bytes());
    body.extend_from_slice(&u16::try_from(sni_body - 2).unwrap().to_be_bytes());
    body.push(0);
    body.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
    body.extend_from_slice(name);
    let mut handshake = vec![0x01];
    let len = u32::try_from(body.len()).unwrap().to_be_bytes();
    handshake.extend_from_slice(&len[1..]);
    handshake.extend_from_slice(&body);
    let mut record = vec![0x16, 0x03, 0x01];
    record.extend_from_slice(&u16::try_from(handshake.len()).unwrap().to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

pub(crate) fn udp_quic(sni: &str, dst: [u8; 4]) -> Vec<u8> {
    let initial = craft_client_initial(&[0x83, 0x94, 0xc8, 0xf0, 0x3e, 0x51, 0x57, 0x08], sni);
    ipv4_udp(dst, 443, &initial)
}

pub(crate) fn assert_copy<T: Copy>() {}

pub(crate) fn server_for(client_secret: [u8; 32], server_secret: [u8; 32]) -> Tunn {
    Tunn::new(
        StaticSecret::from(server_secret),
        PublicKey::from(public_of(client_secret)),
        None,
        None,
        9,
        None,
    )
}

pub(crate) fn handshake(
    session: &mut Session,
    server: &mut Tunn,
    from: std::net::SocketAddr,
    now: i64,
) {
    let mut scratch = [0_u8; 2048];
    let sent = session.poll(now, &mut scratch).unwrap();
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
        .receive_upstream(from, &response, now, &mut scratch)
        .unwrap();
}

pub(crate) fn selector(key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: "lockin.builtin.apps".to_owned(),
        kind: "app".to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}

pub(crate) fn allow_unresolved(session: &mut Session) {
    let mut policy = session.policy().clone();
    policy.unresolved = i32::from(UnresolvedAction::Allow);
    session.set_policy(policy);
}
