//! In-process OpenVPN peer. No sockets.

use ring::rand::{SecureRandom, SystemRandom};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use super::data_crypto::{DataChannelCrypto, DataCipher};
use super::frame::{ControlPacket, DataPacketV2, Opcode};
use super::handshake::data_key_material;
use super::key_schedule::{ClientKeySource, ServerKeySource, derive_key_block};
#[cfg(test)]
use super::{DecapsulatedPacket, OpenVpnRuntime, OpenVpnStatus, parse_ovpn};
#[cfg(test)]
use crate::{Session, SessionConfig};
#[cfg(test)]
use lockin_proto::commitment::v1::NetworkProtections;
#[cfg(test)]
use lockin_proto::network::v1::{
    NetworkMode, NetworkPolicy, QuicHandling, ResolverPolicy, UnresolvedAction,
};
#[cfg(test)]
use std::time::Instant;

const PUSH: &[u8] = b"PUSH_REPLY,ifconfig 10.9.0.6 255.255.255.0,ifconfig-ipv6 fd00:107::2/64,dhcp-option DNS 10.9.0.1,tun-mtu 1400,peer-id 7,cipher AES-256-GCM\0";

/// Userspace OpenVPN peer for the namespace suite. Control stays in process;
/// the caller owns the UDP socket and the tunnel device.
pub struct MockServer {
    tls: rustls::ServerConnection,
    server_sid: [u8; 8],
    client_sid: [u8; 8],
    next_id: u32,
    key_id: u8,
    last_client_id: u32,
    app_buf: Vec<u8>,
    crypto: Option<DataChannelCrypto>,
    generation: u32,
}

/// What the fixture should do with one inbound datagram.
pub enum MockEvent {
    Reply(Vec<u8>),
    Tunnel(Vec<u8>),
}

impl Default for MockServer {
    fn default() -> Self {
        Self::new()
    }
}

impl MockServer {
    #[must_use]
    pub fn new() -> Self {
        let mut certs = Cursor::new(include_str!("mock_server.crt"));
        let chain = rustls_pemfile::certs(&mut certs)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let key =
            rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
                include_bytes!("mock_server_key.der").as_slice(),
            ));
        let config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .unwrap();
        let mut server_sid = [0u8; 8];
        SystemRandom::new().fill(&mut server_sid).unwrap();
        Self {
            tls: rustls::ServerConnection::new(Arc::new(config)).unwrap(),
            server_sid,
            client_sid: [0; 8],
            next_id: 1,
            key_id: 0,
            last_client_id: 0,
            app_buf: Vec::new(),
            crypto: None,
            generation: 0,
        }
    }

    /// Client profile that trusts this fixture.
    #[must_use]
    pub fn client_profile(remote: &str) -> String {
        format!(
            "client\ndev tun\nproto udp\nremote {remote} 1194\ncipher AES-256-GCM\n<ca>\n{}\n</ca>\n",
            include_str!("mock_ca.crt")
        )
    }

    /// Seal one plaintext IP packet toward the client.
    pub fn seal(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        let crypto = self.crypto.as_mut()?;
        crypto.encrypt_v2(packet).ok().map(|pkt| pkt.serialize())
    }

    /// Handle one datagram from the client.
    pub fn ingest(&mut self, bytes: &[u8]) -> Vec<MockEvent> {
        if bytes.is_empty() {
            return Vec::new();
        }
        if let Ok((Opcode::DataV2, _)) = Opcode::parse_header(bytes[0]) {
            let Some(crypto) = self.crypto.as_mut() else {
                return Vec::new();
            };
            let Ok(packet) = DataPacketV2::parse(bytes) else {
                return Vec::new();
            };
            return crypto
                .decrypt_v2(&packet)
                .ok()
                .map(MockEvent::Tunnel)
                .into_iter()
                .collect();
        }
        self.handle(bytes)
            .unwrap_or_default()
            .into_iter()
            .map(MockEvent::Reply)
            .collect()
    }

    fn handle(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        if bytes.is_empty() {
            return Ok(Vec::new());
        }
        let pkt = ControlPacket::parse(bytes).map_err(|error| error.to_string())?;
        match pkt.opcode {
            Opcode::ControlHardResetClientV2 | Opcode::ControlHardResetClientV3 => {
                self.client_sid = pkt.session_id;
                self.last_client_id = pkt.packet_id;
                Ok(vec![self.hard_reset()])
            }
            Opcode::ControlV1 => {
                self.key_id = pkt.key_id;
                self.last_client_id = pkt.packet_id;
                self.read_tls(&pkt.payload)?;
                let app = self.read_app()?;
                self.note_app(&app)?;
                let flight = self.write_tls()?;
                if flight.is_empty() {
                    Ok(Vec::new())
                } else {
                    Ok(vec![self.control(flight)])
                }
            }
            _ => Ok(Vec::new()),
        }
    }

    fn hard_reset(&self) -> Vec<u8> {
        let mut pkt = ControlPacket::new(Opcode::ControlHardResetServerV2, 0, self.server_sid, 0);
        pkt.acks = vec![self.last_client_id];
        pkt.remote_session_id = Some(self.client_sid);
        pkt.serialize()
    }

    fn control(&mut self, payload: Vec<u8>) -> Vec<u8> {
        let packet_id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        let mut pkt =
            ControlPacket::new(Opcode::ControlV1, self.key_id, self.server_sid, packet_id);
        pkt.payload = payload;
        pkt.acks = vec![self.last_client_id];
        pkt.remote_session_id = Some(self.client_sid);
        pkt.serialize()
    }

    fn read_tls(&mut self, payload: &[u8]) -> Result<(), String> {
        let mut cursor = Cursor::new(payload);
        while (cursor.position() as usize) < payload.len() {
            let read = self
                .tls
                .read_tls(&mut cursor)
                .map_err(|error| error.to_string())?;
            if read == 0 {
                break;
            }
            self.tls
                .process_new_packets()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn read_app(&mut self) -> Result<Vec<u8>, String> {
        let mut app = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match self.tls.reader().read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => app.extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(app)
    }

    fn write_tls(&mut self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        while self.tls.wants_write() {
            let wrote = self
                .tls
                .write_tls(&mut out)
                .map_err(|error| error.to_string())?;
            if wrote == 0 {
                break;
            }
        }
        Ok(out)
    }

    fn note_app(&mut self, incoming: &[u8]) -> Result<(), String> {
        self.app_buf.extend_from_slice(incoming);
        loop {
            if self.app_buf.len() >= 5 && self.app_buf[..4] == [0, 0, 0, 0] && self.app_buf[4] == 2
            {
                let Some((source, consumed)) = take_client_key(&self.app_buf) else {
                    return Ok(());
                };
                self.app_buf.drain(..consumed);
                self.reply_key_method(source)?;
                continue;
            }
            if let Some(end) = self.app_buf.iter().position(|byte| *byte == 0) {
                self.app_buf.drain(..=end);
                continue;
            }
            return Ok(());
        }
    }

    fn reply_key_method(&mut self, client: ClientKeySource) -> Result<(), String> {
        let mut random1 = [0u8; 32];
        let mut random2 = [0u8; 32];
        let rng = SystemRandom::new();
        rng.fill(&mut random1)
            .map_err(|_| "random failed".to_owned())?;
        rng.fill(&mut random2)
            .map_err(|_| "random failed".to_owned())?;
        let server = ServerKeySource { random1, random2 };
        self.tls
            .writer()
            .write_all(&server_key_message(&server))
            .map_err(|error| error.to_string())?;
        self.tls
            .writer()
            .write_all(PUSH)
            .map_err(|error| error.to_string())?;
        let block = derive_key_block(&client, &server, &self.client_sid, &self.server_sid);
        let (client_key, server_key, client_iv, server_iv) = data_key_material(&block);
        self.crypto = Some(
            DataChannelCrypto::new(
                DataCipher::Aes256Gcm,
                self.key_id,
                [0, 0, 7],
                &server_key,
                &client_key,
                server_iv,
                client_iv,
            )
            .map_err(|error| error.to_string())?,
        );
        self.generation += 1;
        Ok(())
    }

    #[cfg(test)]
    fn encrypt(&mut self, packet: &[u8]) -> Vec<u8> {
        self.crypto
            .as_mut()
            .unwrap()
            .encrypt_v2(packet)
            .unwrap()
            .serialize()
    }

    #[cfg(test)]
    fn decrypt(&mut self, bytes: &[u8]) -> Vec<u8> {
        let packet = DataPacketV2::parse(bytes).unwrap();
        self.crypto.as_mut().unwrap().decrypt_v2(&packet).unwrap()
    }
}

fn server_key_message(server: &ServerKeySource) -> Vec<u8> {
    let mut message = vec![0, 0, 0, 0, 2];
    message.extend_from_slice(&server.random1);
    message.extend_from_slice(&server.random2);
    for _ in 0..4 {
        message.extend_from_slice(&1u16.to_be_bytes());
        message.push(0);
    }
    message
}

fn take_client_key(bytes: &[u8]) -> Option<(ClientKeySource, usize)> {
    if bytes.len() < 117 + 2 || bytes[..4] != [0, 0, 0, 0] || bytes[4] != 2 {
        return None;
    }
    let mut pre_master = [0u8; 48];
    pre_master.copy_from_slice(&bytes[5..53]);
    let mut random1 = [0u8; 32];
    random1.copy_from_slice(&bytes[53..85]);
    let mut random2 = [0u8; 32];
    random2.copy_from_slice(&bytes[85..117]);
    let mut offset = 117;
    for _ in 0..4 {
        if offset + 2 > bytes.len() {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([bytes[offset], bytes[offset + 1]]));
        offset += 2 + length;
        if offset > bytes.len() {
            return None;
        }
    }
    Some((
        ClientKeySource {
            pre_master,
            random1,
            random2,
        },
        offset,
    ))
}

#[cfg(test)]
fn profile() -> String {
    format!(
        "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n<ca>\n{}\n</ca>\n",
        include_str!("mock_ca.crt")
    )
}

#[cfg(test)]
fn pump(runtime: &mut OpenVpnRuntime, server: &mut MockServer, until: u32) {
    let now = Instant::now();
    let from = "192.0.2.1:1194".parse().unwrap();
    for _ in 0..80 {
        runtime.poll_handshake(now).unwrap();
        if runtime.status() == OpenVpnStatus::Failed {
            panic!("handshake failed");
        }
        let mut sent = false;
        while let Some(packet) = runtime.take_outbound_handshake() {
            sent = true;
            let replies = server
                .handle(&packet.bytes)
                .unwrap_or_else(|error| panic!("{error}"));
            for reply in replies {
                runtime
                    .process_inbound(from, &reply, now)
                    .unwrap_or_else(|error| panic!("{error}"));
            }
        }
        if server.generation >= until && runtime.is_ready() && !sent {
            return;
        }
    }
    panic!(
        "did not reach generation {until}: status {:?} generation {}",
        runtime.status(),
        server.generation
    );
}

#[test]
fn mock_server_reaches_ready_moves_a_packet_and_rekeys() {
    let mut runtime = OpenVpnRuntime::new(1, 1);
    runtime.set_config(parse_ovpn(&profile()).unwrap());
    runtime.start_session().unwrap();
    let mut server = MockServer::new();
    pump(&mut runtime, &mut server, 1);
    assert!(runtime.is_ready());
    let tun = runtime.pushed_tun().unwrap();
    assert_eq!(tun.address.as_deref(), Some("10.9.0.6"));
    assert_eq!(tun.ipv6_address.as_deref(), Some("fd00:107::2"));
    assert_eq!(tun.ipv6_prefix, Some(64));
    let plain = [
        0x45, 0, 0, 20, 0, 0, 0, 0, 64, 1, 0, 0, 192, 0, 2, 1, 10, 9, 0, 6,
    ];
    let encapsulated = runtime.session_mut().unwrap().encapsulate(&plain).unwrap();
    assert_eq!(server.decrypt(&encapsulated), plain);
    let from_server = server.encrypt(&plain);
    let decoded = runtime
        .session_mut()
        .unwrap()
        .decapsulate(&from_server)
        .unwrap();
    match &decoded[0] {
        DecapsulatedPacket::IpPacket(ip) => assert_eq!(ip, &plain),
        other => panic!("expected an IP packet, got {other:?}"),
    }
    let now = Instant::now();
    runtime.begin_rekey(now).unwrap();
    pump(&mut runtime, &mut server, 2);
    assert!(runtime.is_ready());
    let fresh = server.encrypt(&plain);
    let decoded = runtime.session_mut().unwrap().decapsulate(&fresh).unwrap();
    assert!(matches!(decoded[0], DecapsulatedPacket::IpPacket(_)));
    assert!(
        runtime
            .session_mut()
            .unwrap()
            .decapsulate(&from_server)
            .is_err()
    );
}

#[test]
fn roam_file_restarts_the_handshake() {
    let dir = std::env::temp_dir().join(format!("lockin-ovpn-roam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut runtime = OpenVpnRuntime::new(1, 1);
    runtime.set_data_dir(&dir);
    runtime.set_config(parse_ovpn("client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n").unwrap());
    runtime.start_session().unwrap();
    runtime.poll_handshake(Instant::now()).unwrap();
    let first = runtime.take_outbound_handshake().unwrap();
    while runtime.take_outbound_handshake().is_some() {}
    runtime.set_data_crypto_ready(true);
    assert!(runtime.is_ready());
    std::fs::write(dir.join("roam"), "1").unwrap();
    runtime.poll_handshake(Instant::now()).unwrap();
    assert_eq!(runtime.status(), OpenVpnStatus::Connecting);
    assert!(!runtime.is_ready());
    let second = runtime.take_outbound_handshake().unwrap();
    assert_ne!(first.bytes, second.bytes);
    assert!(!dir.join("roam").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(test)]
fn open_session() -> Session {
    Session::open(SessionConfig {
        device_public_key: [9; 32],
        protections: NetworkProtections::default(),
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

#[test]
fn reload_openvpn_restores_auth_and_refuses_a_missing_secret() {
    let with_secret = "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\nauth-user-pass\n<lockin-auth>\nalice\nsecret\n</lockin-auth>\n";
    let mut session = open_session();
    session
        .import_openvpn("ovpn", "OpenVPN", with_secret, 1)
        .unwrap();
    session.reload_active("ovpn", 1).unwrap();
    let runtime = session.openvpn_runtime().unwrap();
    assert_eq!(runtime.status(), OpenVpnStatus::Connecting);
    assert_eq!(runtime.config().unwrap().username.as_deref(), Some("alice"));
    assert!(runtime.config().unwrap().password.is_some());

    let mut missing = open_session();
    missing
        .import_openvpn(
            "ovpn",
            "OpenVPN",
            "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\nauth-user-pass\n",
            1,
        )
        .unwrap();
    assert!(missing.reload_active("ovpn", 1).is_err());
    assert!(missing.openvpn_runtime().is_none());

    let mut cert = open_session();
    cert.import_openvpn(
        "ovpn",
        "OpenVPN",
        "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n",
        1,
    )
    .unwrap();
    cert.reload_active("ovpn", 1).unwrap();
    assert_eq!(
        cert.openvpn_runtime().unwrap().status(),
        OpenVpnStatus::Connecting
    );
}
