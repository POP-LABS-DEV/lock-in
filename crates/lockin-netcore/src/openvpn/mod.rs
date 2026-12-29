//! OpenVPN Protocol Adapter implementation for Lock-In (Milestone P5).
//!
//! Provides pure safe Rust packet framing, UDP/TCP transport drivers, TLS-Crypt-v2 obfuscation,
//! AEAD data channel cryptography, Android Keystore credential signing callbacks, and
//! connection state coordination.

#![allow(clippy::pedantic)]

pub mod config;
pub mod crypt;
pub mod data_crypto;
pub mod frame;
pub mod handshake;
pub mod key_schedule;
pub mod keystore;
pub mod reliable;
pub mod state;
pub mod transport;

#[cfg(any(test, feature = "test-support"))]
pub mod mock_server;

pub use config::{
    AuthSecret, ConfigError, ParsedOvpnConfig, RemoteEndpoint, parse_ovpn, parse_ovpn_zip,
};
pub use crypt::{
    CryptError, DecryptedControl, TlsCryptDirectionKey, TlsCryptKey, TlsCryptV2ClientKey,
    aes_256_ctr_crypt,
};
pub use data_crypto::{
    DataChannelCrypto, DataCipher, DataCryptoError, compute_aead_aad_v2, derive_aead_nonce,
};
pub use frame::{AntiReplayWindow, ControlPacket, DataPacketV2, FrameError, Opcode};
pub use handshake::{
    HandshakeDriver, HandshakeError, HandshakeState, InboundResult, OutboundPacket, PushedTun,
    parse_push_reply,
};
pub use key_schedule::{ClientKeySource, ServerKeySource, derive_key_block};
pub use keystore::{KeystoreError, KeystoreSigner, MockKeystoreSigner};
pub use reliable::{ReliableControlEngine, ReliableError};
pub use state::{OpenVpnState, OpenVpnStateMachine};
pub use transport::{CarrierProto, TcpFramer, TransportError, UdpFramer};

use ring::rand::SecureRandom;
use std::net::ToSocketAddrs;
use thiserror::Error;

/// Socket protection callback type for `OpenVPN`.
pub type SocketProtectCallback = std::sync::Arc<dyn Fn(i32) -> bool + Send + Sync>;

/// Socket protection callback for `OpenVPN`.
static SOCKET_PROTECT: std::sync::RwLock<Option<SocketProtectCallback>> =
    std::sync::RwLock::new(None);

/// Sets the socket protection callback for `OpenVPN`.
pub fn set_socket_protect(callback: SocketProtectCallback) {
    if let Ok(mut guard) = SOCKET_PROTECT.write() {
        *guard = Some(callback);
    }
}

/// Clears the socket protection callback for OpenVPN.
pub fn clear_socket_protect() {
    if let Ok(mut guard) = SOCKET_PROTECT.write() {
        *guard = None;
    }
}

/// Protects a raw socket file descriptor via the registered OpenVPN callback, if any.
#[must_use]
pub fn protect_socket(fd: i32) -> bool {
    let cb = SOCKET_PROTECT
        .read()
        .ok()
        .and_then(|guard| guard.as_ref().map(std::sync::Arc::clone));
    cb.is_some_and(|f| f(fd))
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OpenVpnError {
    #[error("config error: {0}")]
    Config(#[from] ConfigError),
    #[error("frame error: {0}")]
    Frame(#[from] FrameError),
    #[error("crypt error: {0}")]
    Crypt(#[from] CryptError),
    #[error("data crypto error: {0}")]
    DataCrypto(#[from] DataCryptoError),
    #[error("transport error: {0}")]
    Transport(#[from] TransportError),
    #[error("reliable transport error: {0}")]
    Reliable(#[from] ReliableError),
    #[error("keystore error: {0}")]
    Keystore(#[from] KeystoreError),
    #[error("handshake error: {0}")]
    Handshake(#[from] HandshakeError),
    #[error("session not in established state")]
    NotEstablished,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecapsulatedPacket {
    IpPacket(Vec<u8>),
    Control(ControlPacket),
    Ignored,
}

/// An active OpenVPN session engine handling encryption, framing, and reliable transport.
pub struct OpenVpnSession {
    pub config: ParsedOvpnConfig,
    pub state_machine: OpenVpnStateMachine,
    pub reliable: ReliableControlEngine,
    pub tls_crypt: Option<TlsCryptKey>,
    pub data_crypto: Option<DataChannelCrypto>,
    pub tcp_framer: TcpFramer,
    pub session_id: [u8; 8],
    pub key_id: u8,
}

impl OpenVpnSession {
    pub fn new(
        config: ParsedOvpnConfig,
        generation: u64,
        hop_revision: u64,
        session_id: [u8; 8],
    ) -> Self {
        let reliable = ReliableControlEngine::new(session_id);
        let state_machine = OpenVpnStateMachine::new(generation, hop_revision);
        let tls_crypt = config
            .tls_crypt
            .as_deref()
            .and_then(|c| TlsCryptKey::from_hex(c).ok());

        Self {
            config,
            state_machine,
            reliable,
            tls_crypt,
            data_crypto: None,
            tcp_framer: TcpFramer::new(),
            session_id,
            key_id: 0,
        }
    }

    pub fn set_data_crypto(&mut self, crypto: DataChannelCrypto) {
        self.data_crypto = Some(crypto);
        if matches!(
            self.state_machine.state(),
            OpenVpnState::Resolving
                | OpenVpnState::Connecting
                | OpenVpnState::Handshaking
                | OpenVpnState::Authenticating
                | OpenVpnState::Reconnecting
        ) {
            let _ = self.state_machine.on_authenticated();
        }
    }

    /// Encapsulates a raw outbound IPv4/IPv6 packet into an OpenVPN carrier packet.
    ///
    /// For TCP carriers, prepends the 16-bit big-endian length prefix.
    /// Connecting, handshaking, and failed states refuse the packet.
    pub fn encapsulate(&mut self, ip_packet: &[u8]) -> Result<Vec<u8>, OpenVpnError> {
        if matches!(
            self.state_machine.state(),
            OpenVpnState::Resolving
                | OpenVpnState::Connecting
                | OpenVpnState::Handshaking
                | OpenVpnState::Authenticating
                | OpenVpnState::Reconnecting
                | OpenVpnState::Failed
        ) {
            return Err(OpenVpnError::NotEstablished);
        }
        let crypto = self
            .data_crypto
            .as_mut()
            .ok_or(OpenVpnError::NotEstablished)?;
        let data_pkt = crypto.encrypt_v2(ip_packet)?;
        let serialized = data_pkt.serialize();

        match self.config.proto {
            CarrierProto::Udp => Ok(serialized),
            CarrierProto::Tcp => Ok(TcpFramer::frame_packet(&serialized)?),
        }
    }

    /// Decapsulates an incoming carrier buffer.
    ///
    /// If TCP, handles packet slicing and framing. If UDP, parses datagram directly.
    pub fn decapsulate(
        &mut self,
        carrier_bytes: &[u8],
    ) -> Result<Vec<DecapsulatedPacket>, OpenVpnError> {
        match self.config.proto {
            CarrierProto::Udp => {
                let pkt = self.process_single_packet(carrier_bytes)?;
                Ok(vec![pkt])
            }
            CarrierProto::Tcp => {
                self.tcp_framer.push_bytes(carrier_bytes);
                let mut packets = Vec::new();
                while let Some(packet_bytes) = self.tcp_framer.pop_packet() {
                    let pkt = self.process_single_packet(&packet_bytes)?;
                    packets.push(pkt);
                }
                Ok(packets)
            }
        }
    }

    fn process_single_packet(&mut self, bytes: &[u8]) -> Result<DecapsulatedPacket, OpenVpnError> {
        if bytes.is_empty() {
            return Ok(DecapsulatedPacket::Ignored);
        }

        // If TLS-Crypt is active and this is a control packet, unwrap first
        let (opcode, _) = Opcode::parse_header(bytes[0])?;
        match opcode {
            Opcode::DataV2 => {
                if let Some(ref mut crypto) = self.data_crypto {
                    let data_pkt = DataPacketV2::parse(bytes)?;
                    let plaintext_ip = crypto.decrypt_v2(&data_pkt)?;
                    Ok(DecapsulatedPacket::IpPacket(plaintext_ip))
                } else {
                    Ok(DecapsulatedPacket::Ignored)
                }
            }
            _ => {
                // Control or ACK packet
                let ctrl_pkt = if let Some(ref crypt) = self.tls_crypt {
                    let dec = crypt.unwrap_server_packet(bytes)?;
                    ControlPacket {
                        opcode: dec.opcode,
                        key_id: dec.key_id,
                        session_id: dec.session_id,
                        packet_id: dec.packet_id,
                        acks: Vec::new(),
                        remote_session_id: None,
                        payload: dec.payload,
                    }
                } else {
                    ControlPacket::parse(bytes)?
                };

                self.reliable.handle_inbound(ctrl_pkt.clone());
                Ok(DecapsulatedPacket::Control(ctrl_pkt))
            }
        }
    }
}

/// Lifecycle status of the embedded OpenVPN client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenVpnStatus {
    Stopped,
    Connecting,
    Ready,
    Failed,
}

/// OpenVPN runtime managing a single upstream session.
pub struct OpenVpnRuntime {
    config: Option<ParsedOvpnConfig>,
    status: OpenVpnStatus,
    generation: u64,
    hop_revision: u64,
    session: Option<OpenVpnSession>,
    remote_endpoint: Option<std::net::SocketAddr>,
    data_crypto_ready: bool,
    data_dir: Option<std::path::PathBuf>,
    /// TLS-Crypt-v2 handshake driver.
    handshake: Option<HandshakeDriver>,
    /// Pending outbound handshake packets.
    outbound_handshake: Vec<OutboundPacket>,
    pushed_tun: Option<PushedTun>,
}

impl OpenVpnRuntime {
    pub fn new(generation: u64, hop_revision: u64) -> Self {
        Self {
            config: None,
            status: OpenVpnStatus::Stopped,
            generation,
            hop_revision,
            session: None,
            remote_endpoint: None,
            data_crypto_ready: false,
            data_dir: None,
            handshake: None,
            outbound_handshake: Vec::new(),
            pushed_tun: None,
        }
    }

    pub fn set_config(&mut self, config: ParsedOvpnConfig) {
        self.config = Some(config);
        self.status = OpenVpnStatus::Stopped;
        self.session = None;
        self.data_crypto_ready = false;
        self.handshake = None;
        self.outbound_handshake.clear();
        self.pushed_tun = None;
    }

    pub fn set_data_dir(&mut self, path: impl Into<std::path::PathBuf>) {
        self.data_dir = Some(path.into());
        self.publish_files();
    }

    pub fn data_dir(&self) -> Option<&std::path::Path> {
        self.data_dir.as_deref()
    }

    pub fn start_bootstrap(&mut self) {
        if self.status == OpenVpnStatus::Stopped || self.status == OpenVpnStatus::Failed {
            self.status = OpenVpnStatus::Connecting;
        }
    }

    pub fn config(&self) -> Option<&ParsedOvpnConfig> {
        self.config.as_ref()
    }

    pub fn status(&self) -> OpenVpnStatus {
        self.status
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.status, OpenVpnStatus::Ready) && self.data_crypto_ready
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn hop_revision(&self) -> u64 {
        self.hop_revision
    }

    pub fn remote_endpoint(&self) -> Option<std::net::SocketAddr> {
        self.remote_endpoint
    }

    pub fn set_remote_endpoint(&mut self, endpoint: std::net::SocketAddr) {
        self.remote_endpoint = Some(endpoint);
    }

    /// Creates and initializes the OpenVpnSession and handshake driver from the stored config.
    /// Resolves the remote endpoint hostname synchronously.
    pub fn start_session(&mut self) -> Result<(), OpenVpnError> {
        let Some(config) = self.config.clone() else {
            return Err(OpenVpnError::Config(ConfigError::MissingRequired(
                "no config set".into(),
            )));
        };
        let remote =
            config
                .remotes
                .first()
                .ok_or(OpenVpnError::Config(ConfigError::MissingRequired(
                    "no remote endpoint".into(),
                )))?;

        // Resolve remote hostname synchronously
        let addr_str = format!("{}:{}", remote.host, remote.port);
        let resolved = addr_str
            .to_socket_addrs()
            .map_err(|e| {
                OpenVpnError::Config(ConfigError::InvalidArgument(
                    "remote".into(),
                    format!("DNS resolution failed: {e}"),
                ))
            })?
            .next()
            .ok_or(OpenVpnError::Config(ConfigError::InvalidArgument(
                "remote".into(),
                "no addresses resolved".into(),
            )))?;

        let carrier_proto = config.proto;
        self.remote_endpoint = Some(resolved);

        // Create session (for data channel encryption once keys are derived)
        let mut session_bytes = [0u8; 8];
        let _ = ring::rand::SystemRandom::new().fill(&mut session_bytes);
        if session_bytes == [0; 8] {
            session_bytes = [0x5A; 8];
        }
        let mut session = OpenVpnSession::new(
            config.clone(),
            self.generation,
            self.hop_revision,
            session_bytes,
        );
        session.state_machine.on_resolved(resolved);
        self.session = Some(session);

        // Create and start handshake driver
        let handshake = HandshakeDriver::new(
            config,
            resolved,
            carrier_proto,
            self.generation,
            self.hop_revision,
        )?;
        self.handshake = Some(handshake);
        self.status = OpenVpnStatus::Connecting;
        self.publish_files();
        Ok(())
    }

    /// Drives the handshake: processes timeouts, retransmissions, and generates outbound packets.
    /// Call this from the main poll loop.
    pub fn poll_handshake(&mut self, now: std::time::Instant) -> Result<(), OpenVpnError> {
        self.consume_roam_request();
        let status_before = self.status;
        let had_push = self.pushed_tun.is_some();
        if let Some(handshake) = &mut self.handshake {
            // Drain outbound handshake packets
            while let Some(pkt) = handshake.poll_outbound(now) {
                self.outbound_handshake.push(pkt);
            }

            // Check handshake state
            match handshake.state() {
                HandshakeState::Established => {
                    self.pushed_tun = handshake.pushed_tun().cloned();
                    if let Some(crypto) = handshake.take_data_crypto()
                        && let Some(session) = &mut self.session
                    {
                        session.set_data_crypto(crypto);
                        self.data_crypto_ready = true;
                        self.status = OpenVpnStatus::Ready;
                    }
                }
                HandshakeState::Failed => {
                    self.status = OpenVpnStatus::Failed;
                    self.data_crypto_ready = false;
                }
                _ => {}
            }
        }
        if self.status != status_before || self.pushed_tun.is_some() != had_push {
            self.publish_files();
        }
        Ok(())
    }

    /// Get the next outbound handshake packet to send.
    pub fn take_outbound_handshake(&mut self) -> Option<OutboundPacket> {
        if self.outbound_handshake.is_empty() {
            None
        } else {
            Some(self.outbound_handshake.remove(0))
        }
    }

    /// Drops the live handshake and starts a new one. The data channel is not Ready until it finishes.
    pub fn restart_handshake(&mut self) -> Result<(), OpenVpnError> {
        self.data_crypto_ready = false;
        self.handshake = None;
        self.outbound_handshake.clear();
        self.pushed_tun = None;
        self.session = None;
        self.status = OpenVpnStatus::Connecting;
        self.start_session()
    }

    /// Asks the peer for a new data-channel key. The current key stays until the new one is installed.
    pub fn begin_rekey(&mut self, now: std::time::Instant) -> Result<(), OpenVpnError> {
        let queued = {
            let handshake = self
                .handshake
                .as_mut()
                .ok_or(OpenVpnError::NotEstablished)?;
            handshake.start_rekey(now)?;
            let mut queued = Vec::new();
            while let Some(pkt) = handshake.poll_outbound(now) {
                queued.push(pkt);
            }
            queued
        };
        self.outbound_handshake.extend(queued);
        Ok(())
    }

    /// Process an inbound packet (both handshake and data channel).
    /// Returns true if the packet was a handshake packet (consumed), false if data channel.
    pub fn process_inbound(
        &mut self,
        from: std::net::SocketAddr,
        bytes: &[u8],
        now: std::time::Instant,
    ) -> Result<bool, OpenVpnError> {
        if let Some(handshake) = &mut self.handshake {
            let result = handshake.process_inbound(from, bytes, now)?;
            match result {
                InboundResult::Consumed => return Ok(true),
                InboundResult::DataChannel => return Ok(false),
                InboundResult::Ignored => return Ok(false),
            }
        }
        Ok(false)
    }

    /// Try to take the derived data channel crypto from handshake.
    pub fn try_take_data_crypto(&mut self) -> Option<DataChannelCrypto> {
        if let Some(handshake) = &mut self.handshake
            && handshake.is_established()
        {
            return handshake.take_data_crypto();
        }
        None
    }

    pub fn session_mut(&mut self) -> Option<&mut OpenVpnSession> {
        self.session.as_mut()
    }

    pub fn session(&self) -> Option<&OpenVpnSession> {
        self.session.as_ref()
    }

    pub fn set_data_crypto(&mut self, crypto: DataChannelCrypto) {
        if let Some(session) = &mut self.session {
            session.set_data_crypto(crypto);
            self.data_crypto_ready = true;
            self.status = OpenVpnStatus::Ready;
        }
    }

    pub fn set_data_crypto_ready(&mut self, ready: bool) {
        self.data_crypto_ready = ready;
        if ready {
            self.status = OpenVpnStatus::Ready;
        }
        self.publish_files();
    }

    pub fn set_status(&mut self, status: OpenVpnStatus) {
        self.status = status;
        self.publish_files();
    }

    /// Records a `PUSH_REPLY` without marking the data channel ready.
    pub fn note_push_reply(&mut self, reply: &str) {
        self.pushed_tun = Some(parse_push_reply(reply));
        self.publish_files();
    }

    fn consume_roam_request(&mut self) {
        let Some(dir) = self.data_dir.clone() else {
            return;
        };
        let path = dir.join("roam");
        if !path.is_file() {
            return;
        }
        let _ = std::fs::remove_file(&path);
        if self.restart_handshake().is_err() {
            self.mark_failed();
        }
    }

    fn publish_files(&self) {
        let Some(dir) = &self.data_dir else {
            return;
        };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let status = match self.status {
            OpenVpnStatus::Stopped => "stopped",
            OpenVpnStatus::Connecting => "connecting",
            OpenVpnStatus::Ready => "ready",
            OpenVpnStatus::Failed => "failed",
        };
        let _ = std::fs::write(dir.join("status.txt"), status);
        if let Some(tun) = &self.pushed_tun {
            let _ = std::fs::write(dir.join("push-reply.txt"), tun.as_push_reply());
        }
    }

    pub fn mark_failed(&mut self) {
        self.status = OpenVpnStatus::Failed;
        self.data_crypto_ready = false;
        if let Some(session) = &mut self.session {
            let _ = session.state_machine.on_failure("openvpn failed", 0);
        }
    }

    /// Negotiated `PUSH_REPLY` shape, once the handshake is established.
    #[must_use]
    pub fn pushed_tun(&self) -> Option<&PushedTun> {
        self.pushed_tun.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_openvpn_session_encapsulation_udp() {
        let ovpn = "client\ndev tun\nproto udp\nremote 1.2.3.4 1194\n";
        let config = parse_ovpn(ovpn).unwrap();
        let mut session = OpenVpnSession::new(config, 1, 1, [1; 8]);

        // Attach data crypto
        let key = [0x55u8; 32];
        let iv = [0xAAu8; 8];
        let crypto =
            DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv)
                .unwrap();
        session.set_data_crypto(crypto);

        let ip_payload = b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n";
        let encapsulated = session.encapsulate(ip_payload).expect("encapsulate ok");
        assert!(!encapsulated.is_empty());

        let decapsulated = session.decapsulate(&encapsulated).expect("decapsulate ok");
        assert_eq!(decapsulated.len(), 1);
        match &decapsulated[0] {
            DecapsulatedPacket::IpPacket(p) => assert_eq!(p, ip_payload),
            other => panic!("expected IP packet, got {:?}", other),
        }
    }

    #[test]
    fn test_openvpn_session_encapsulation_tcp() {
        let ovpn = "client\ndev tun\nproto tcp\nremote 1.2.3.4 443\n";
        let config = parse_ovpn(ovpn).unwrap();
        let mut session = OpenVpnSession::new(config, 1, 1, [1; 8]);

        let key = [0x77u8; 32];
        let iv = [0x88u8; 8];
        let crypto = DataChannelCrypto::new(
            DataCipher::ChaCha20Poly1305,
            0,
            [4, 5, 6],
            &key,
            &key,
            iv,
            iv,
        )
        .unwrap();
        session.set_data_crypto(crypto);

        let ip_payload = b"TCP Tunneled packet";
        let encapsulated = session.encapsulate(ip_payload).unwrap();
        // First 2 bytes are length prefix
        let len = u16::from_be_bytes([encapsulated[0], encapsulated[1]]) as usize;
        assert_eq!(len, encapsulated.len() - 2);

        let decapsulated = session.decapsulate(&encapsulated).unwrap();
        assert_eq!(decapsulated.len(), 1);
        match &decapsulated[0] {
            DecapsulatedPacket::IpPacket(p) => assert_eq!(p, ip_payload),
            other => panic!("expected IP packet, got {:?}", other),
        }
    }

    #[test]
    fn test_openvpn_runtime_lifecycle() {
        let mut runtime = OpenVpnRuntime::new(1, 1);
        assert_eq!(runtime.status(), OpenVpnStatus::Stopped);
        assert!(!runtime.is_ready());

        let ovpn = "client\ndev tun\nproto udp\nremote 1.2.3.4 1194\n";
        let config = parse_ovpn(ovpn).unwrap();
        runtime.set_config(config);
        runtime.start_session().expect("start session");
        assert_eq!(runtime.status(), OpenVpnStatus::Connecting);
        assert!(!runtime.is_ready());

        let key = [0x55u8; 32];
        let iv = [0xAAu8; 8];
        let crypto =
            DataChannelCrypto::new(DataCipher::Aes256Gcm, 0, [1, 2, 3], &key, &key, iv, iv)
                .unwrap();
        runtime.set_data_crypto(crypto);
        assert_eq!(runtime.status(), OpenVpnStatus::Ready);
        assert!(runtime.is_ready());
    }

    #[test]
    fn connecting_refuses_plaintext() {
        let mut runtime = OpenVpnRuntime::new(1, 1);
        let ovpn = "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n";
        runtime.set_config(parse_ovpn(ovpn).unwrap());
        runtime.start_session().expect("start");
        assert_eq!(runtime.status(), OpenVpnStatus::Connecting);
        let error = runtime
            .session_mut()
            .unwrap()
            .encapsulate(b"ping")
            .unwrap_err();
        assert_eq!(error, OpenVpnError::NotEstablished);
    }

    #[test]
    fn push_reply_updates_tun_while_encapsulate_waits_for_keys() {
        let mut runtime = OpenVpnRuntime::new(1, 1);
        let ovpn = "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n";
        runtime.set_config(parse_ovpn(ovpn).unwrap());
        runtime.start_session().expect("start");
        let waiting = runtime
            .session_mut()
            .unwrap()
            .encapsulate(b"ping")
            .unwrap_err();
        assert_eq!(waiting, OpenVpnError::NotEstablished);
        runtime.note_push_reply(
            "PUSH_REPLY,ifconfig 10.9.0.2 255.255.255.0,dhcp-option DNS 10.9.0.1,tun-mtu 1400",
        );
        let tun = runtime.pushed_tun().expect("push reply");
        assert_eq!(tun.address.as_deref(), Some("10.9.0.2"));
        assert_eq!(tun.prefix, Some(24));
        assert_eq!(tun.dns, vec!["10.9.0.1".to_string()]);
        assert_eq!(tun.mtu, Some(1400));
        assert_eq!(runtime.status(), OpenVpnStatus::Connecting);
        let still_waiting = runtime
            .session_mut()
            .unwrap()
            .encapsulate(b"ping")
            .unwrap_err();
        assert_eq!(still_waiting, OpenVpnError::NotEstablished);
    }
}
