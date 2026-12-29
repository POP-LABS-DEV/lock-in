//! TLS-Crypt-v2 Handshake Driver for OpenVPN.
//!
//! Drives the OpenVPN client-side handshake:
//! 1. Send P_CONTROL_HARD_RESET_CLIENT_V2
//! 2. Receive P_CONTROL_HARD_RESET_SERVER_V2
//! 3. Establish reliable control channel (ACK/retransmission)
//! 4. Exchange TLS handshake messages (ClientHello, ServerHello, etc.)
//! 5. Derive data channel keys from TLS master secret
//! 6. Call set_data_crypto() to mark Ready

use std::collections::VecDeque;
use std::io::{Cursor, Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::openvpn::{
    config::ParsedOvpnConfig,
    crypt::{CryptError, DecryptedControl, TlsAuth, TlsCryptKey, load_tls_crypt_v2_client_key},
    data_crypto::DataChannelCrypto,
    data_crypto::DataCipher,
    frame::{ControlPacket, DataPacketV2, FrameError, Opcode},
    key_schedule::{ClientKeySource, ServerKeySource, derive_key_block},
    reliable::{ReliableControlEngine, ReliableError},
    transport::{CarrierProto, TcpFramer, TransportError, UdpFramer},
};

use ring::rand::{SecureRandom, SystemRandom};
use thiserror::Error;
use zeroize::Zeroizing;

// OpenVPN's 256-byte key block mirrors `struct key2`: two 128-byte key
// records, each containing a 64-byte cipher slot followed by a 64-byte HMAC
// slot. For AEAD, the first 8 HMAC-slot bytes provide the implicit IV.
const OPENVPN_KEY_BLOCK_SERVER_OFFSET: usize = 128;
const OPENVPN_KEY_BLOCK_HMAC_OFFSET: usize = 64;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum HandshakeError {
    #[error("transport error: {0}")]
    Transport(#[from] TransportError),
    #[error("frame error: {0}")]
    Frame(#[from] FrameError),
    #[error("crypt error: {0}")]
    Crypt(#[from] crate::openvpn::crypt::CryptError),
    #[error("reliable error: {0}")]
    Reliable(#[from] ReliableError),
    #[error("data crypto error: {0}")]
    DataCrypto(#[from] crate::openvpn::data_crypto::DataCryptoError),
    #[error("TLS handshake failed: {0}")]
    TlsFailed(String),
    #[error("unexpected packet: {0}")]
    UnexpectedPacket(String),
    #[error("handshake timeout")]
    Timeout,
    #[error("no remote endpoint configured")]
    NoEndpoint,
}

/// Handshake state for the driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeState {
    /// Initial state, need to send HARD_RESET_CLIENT_V2
    NeedHardReset,
    /// Waiting for HARD_RESET_SERVER_V2
    WaitingHardResetServer,
    /// TLS handshake in progress (control channel established)
    TlsHandshake,
    /// TLS complete, exchanging key material and waiting for PUSH_REPLY
    WaitingPushReply,
    /// Data channel keys derived, ready
    Established,
    /// Failed
    Failed,
}

/// Outbound packet ready to send.
#[derive(Debug, Clone)]
pub struct OutboundPacket {
    pub bytes: Vec<u8>,
    pub endpoint: SocketAddr,
    pub is_control: bool,
}

/// Inbound packet result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboundResult {
    /// Handshake consumed the packet
    Consumed,
    /// Packet is a data channel packet (needs decryption by session)
    DataChannel,
    /// Packet should be ignored
    Ignored,
}

/// TLS-Crypt-v2 Handshake Driver.
pub struct HandshakeDriver {
    config: ParsedOvpnConfig,
    advertised_ciphers: Vec<String>,
    tls: Option<rustls::ClientConnection>,
    tls_auth: Option<TlsAuth>,
    tls_crypt: Option<TlsCryptKey>,
    tls_crypt_v2_wkc: Option<Vec<u8>>,
    reliable: ReliableControlEngine,
    state: HandshakeState,
    remote_endpoint: SocketAddr,
    carrier_proto: CarrierProto,
    tcp_framer: TcpFramer,
    udp_framer: UdpFramer,
    outbound_queue: VecDeque<OutboundPacket>,
    handshake_started_at: Option<Instant>,
    // Derived keys
    data_crypto: Option<DataChannelCrypto>,
    client_key_source: Option<ClientKeySource>,
    server_key_source: Option<ServerKeySource>,
    tls_application_buffer: Vec<u8>,
    session_id: [u8; 8],
    key_id: u8,
    pushed_tun: Option<PushedTun>,
}

impl HandshakeDriver {
    pub fn new(
        config: ParsedOvpnConfig,
        remote_endpoint: SocketAddr,
        carrier_proto: CarrierProto,
        _generation: u64,
        _hop_revision: u64,
    ) -> Result<Self, HandshakeError> {
        let session_id = generate_session_id()?;
        let key_id = 0; // Will be negotiated

        let mtu = config.mtu;
        let supported = ["AES-256-GCM", "CHACHA20-POLY1305"];
        let advertised_ciphers = if config.data_ciphers.is_empty() {
            supported
                .iter()
                .map(|cipher| (*cipher).to_owned())
                .collect()
        } else {
            config
                .data_ciphers
                .iter()
                .filter(|cipher| supported.contains(&cipher.as_str()))
                .cloned()
                .collect::<Vec<_>>()
        };
        if advertised_ciphers.is_empty() {
            return Err(HandshakeError::TlsFailed(
                "profile has no supported AEAD data cipher (AES-256-GCM or CHACHA20-POLY1305)"
                    .into(),
            ));
        }
        if config.tls_auth.is_some()
            && (config.tls_crypt.is_some() || config.tls_crypt_v2.is_some())
        {
            return Err(HandshakeError::TlsFailed(
                "tls-auth cannot be combined with tls-crypt".into(),
            ));
        }
        let tls_auth = config
            .tls_auth
            .as_deref()
            .map(|body| {
                TlsAuth::from_profile(body, config.key_direction, config.auth_digest.as_deref())
            })
            .transpose()?;
        let (tls_crypt, tls_crypt_v2_wkc) = if let Some(body) = config.tls_crypt_v2.as_deref() {
            let (key, wrapped) = load_tls_crypt_v2_client_key(body)?;
            (Some(key), Some(wrapped))
        } else {
            let key = config
                .tls_crypt
                .as_deref()
                .map(TlsCryptKey::from_hex)
                .transpose()?;
            (key, None)
        };

        let reliable = ReliableControlEngine::new(session_id);

        Ok(Self {
            config,
            advertised_ciphers,
            tls: None,
            tls_auth,
            tls_crypt,
            tls_crypt_v2_wkc,
            reliable,
            state: HandshakeState::NeedHardReset,
            remote_endpoint,
            carrier_proto,
            tcp_framer: TcpFramer::new(),
            udp_framer: UdpFramer::new(mtu),
            outbound_queue: VecDeque::new(),
            handshake_started_at: None,
            data_crypto: None,
            client_key_source: None,
            server_key_source: None,
            tls_application_buffer: Vec::new(),
            session_id,
            key_id,
            pushed_tun: None,
        })
    }

    /// Get the next outbound packet to send.
    pub fn poll_outbound(&mut self, now: Instant) -> Option<OutboundPacket> {
        if self
            .handshake_started_at
            .is_some_and(|start| now.saturating_duration_since(start) >= Duration::from_secs(60))
            && !matches!(
                self.state,
                HandshakeState::Established | HandshakeState::Failed
            )
        {
            self.state = HandshakeState::Failed;
            self.outbound_queue.clear();
            return None;
        }
        // Check retransmissions
        match self.reliable.check_retransmits(now) {
            Ok(resends) => {
                for pkt in resends {
                    self.queue_control_packet(pkt);
                }
            }
            Err(_) => {
                self.state = HandshakeState::Failed;
                self.outbound_queue.clear();
                return None;
            }
        }

        // Generate explicit ACKs if needed
        if let Some(ack_pkt) = self.reliable.generate_explicit_ack_if_needed(self.key_id) {
            self.queue_control_packet(ack_pkt);
        }

        // State machine: send initial HARD_RESET if needed
        match self.state {
            HandshakeState::NeedHardReset => {
                self.send_hard_reset_client_v2(now);
                self.state = HandshakeState::WaitingHardResetServer;
                self.handshake_started_at = Some(now);
            }
            HandshakeState::WaitingHardResetServer => {
                // Wait for server response
            }
            HandshakeState::TlsHandshake => self.drain_tls_output(now),
            HandshakeState::WaitingPushReply => {
                // Wait for PUSH_REPLY
            }
            HandshakeState::Established | HandshakeState::Failed => {}
        }

        self.outbound_queue.pop_front()
    }

    /// Process an inbound packet from the remote endpoint.
    pub fn process_inbound(
        &mut self,
        from: SocketAddr,
        bytes: &[u8],
        now: Instant,
    ) -> Result<InboundResult, HandshakeError> {
        // TCP is one connected stream. The Android carrier may report a
        // different resolved address than the one `start_session` stored.
        if self.carrier_proto == CarrierProto::Udp && from != self.remote_endpoint {
            return Ok(InboundResult::Ignored);
        }

        // Handle TCP framing
        let packets = match self.carrier_proto {
            CarrierProto::Udp => vec![bytes.to_vec()],
            CarrierProto::Tcp => {
                self.tcp_framer.push_bytes(bytes);
                let mut packets = Vec::new();
                while let Some(p) = self.tcp_framer.pop_packet() {
                    packets.push(p);
                }
                packets
            }
        };

        for packet_bytes in packets {
            // Try to unwrap TLS-Crypt if available
            // Data packets are not control packets and are not protected by
            // tls-crypt. Return them to the OpenVPN session for decryption.
            if let Ok((Opcode::DataV2, _)) = Opcode::parse_header(packet_bytes[0]) {
                return if self.state == HandshakeState::Established {
                    DataPacketV2::parse(&packet_bytes)?;
                    Ok(InboundResult::DataChannel)
                } else {
                    Ok(InboundResult::Ignored)
                };
            }

            let control_pkt = if let Some(tls_auth) = self.tls_auth.as_mut() {
                // tls-auth is checked before tls-crypt. OpenVPN does not combine them.
                match tls_auth.unwrap_control(&packet_bytes) {
                    Ok(inner) => ControlPacket::parse(&inner)?,
                    Err(
                        CryptError::HmacVerificationFailed
                        | CryptError::ReplayDetected(_)
                        | CryptError::BufferTooShort(_, _),
                    ) => continue,
                    Err(error) => return Err(error.into()),
                }
            } else if let Some(tls_crypt) = &self.tls_crypt {
                let decrypted = tls_crypt.unwrap_server_packet(&packet_bytes)?;
                // Feed to reliable engine
                decrypted_to_control_packet(decrypted)
            } else {
                // No TLS-Crypt, parse plain control packet
                ControlPacket::parse(&packet_bytes)?
            };

            // Handle based on state
            match self.state {
                HandshakeState::WaitingHardResetServer => {
                    let result = if control_pkt.opcode == Opcode::ControlHardResetServerV2 {
                        self.handle_hard_reset_server_v2(control_pkt.clone(), now)
                    } else {
                        Ok(())
                    };
                    if let Err(error) = result {
                        self.state = HandshakeState::Failed;
                        return Err(error);
                    }
                }
                HandshakeState::TlsHandshake | HandshakeState::WaitingPushReply => {
                    if let Err(error) = self.handle_tls_message(control_pkt.clone(), now) {
                        self.state = HandshakeState::Failed;
                        return Err(error);
                    }
                }
                HandshakeState::Established if is_data_v2(&control_pkt) => {
                    return Ok(InboundResult::DataChannel);
                }
                HandshakeState::Established => {}
                _ => {}
            }
        }

        Ok(InboundResult::Consumed)
    }

    /// Get the derived data channel crypto if handshake complete.
    pub fn take_data_crypto(&mut self) -> Option<DataChannelCrypto> {
        self.data_crypto.take()
    }

    /// Check if handshake is complete.
    pub fn is_established(&self) -> bool {
        matches!(self.state, HandshakeState::Established)
    }

    /// Check if handshake failed.
    pub fn is_failed(&self) -> bool {
        matches!(self.state, HandshakeState::Failed)
    }

    /// Get current handshake state.
    pub fn state(&self) -> HandshakeState {
        self.state
    }

    /// Tunnel shape from the last `PUSH_REPLY`, if one was parsed.
    #[must_use]
    pub fn pushed_tun(&self) -> Option<&PushedTun> {
        self.pushed_tun.as_ref()
    }

    /// Get remote endpoint.
    pub fn remote_endpoint(&self) -> SocketAddr {
        self.remote_endpoint
    }

    fn queue_control_packet(&mut self, pkt: ControlPacket) {
        let mut bytes = pkt.serialize();
        if let Some(tls_auth) = self.tls_auth.as_mut() {
            match tls_auth.wrap_control(&bytes, unix_time_secs()) {
                Ok(sealed) => bytes = sealed,
                Err(_) => {
                    self.state = HandshakeState::Failed;
                    self.outbound_queue.clear();
                    return;
                }
            }
        } else if let Some(tls_crypt) = &self.tls_crypt {
            bytes = tls_crypt.wrap_client_packet(
                pkt.opcode,
                pkt.key_id,
                &pkt.session_id,
                pkt.packet_id,
                &pkt.payload,
            );
        }
        if pkt.opcode == Opcode::ControlHardResetClientV3
            && let Some(wrapped_key) = &self.tls_crypt_v2_wkc
        {
            bytes.extend_from_slice(wrapped_key);
        }
        let framed = match self.carrier_proto {
            CarrierProto::Udp => self.udp_framer.frame_packet(&bytes).unwrap(),
            CarrierProto::Tcp => TcpFramer::frame_packet(&bytes).unwrap(),
        };
        self.outbound_queue.push_back(OutboundPacket {
            bytes: framed,
            endpoint: self.remote_endpoint,
            is_control: true,
        });
    }

    fn send_hard_reset_client_v2(&mut self, now: Instant) {
        let opcode = if self.tls_crypt_v2_wkc.is_some() {
            Opcode::ControlHardResetClientV3
        } else {
            Opcode::ControlHardResetClientV2
        };
        let pkt = self
            .reliable
            .enqueue_outbound(opcode, self.key_id, Vec::new(), now);
        self.queue_control_packet(pkt);
    }

    /// Soft reset. The TLS session stays up and a new key-method-2 exchange replaces the data keys.
    pub fn start_rekey(&mut self, now: Instant) -> Result<(), HandshakeError> {
        if self.state != HandshakeState::Established {
            return Err(HandshakeError::UnexpectedPacket(
                "rekey requires an established data channel".into(),
            ));
        }
        self.key_id = (self.key_id + 1) & 7;
        self.server_key_source = None;
        self.client_key_source = None;
        self.tls_application_buffer.clear();
        self.data_crypto = None;
        self.state = HandshakeState::WaitingPushReply;
        let reset = self.reliable.enqueue_outbound(
            Opcode::ControlSoftResetV1,
            self.key_id,
            Vec::new(),
            now,
        );
        self.queue_control_packet(reset);
        self.send_key_method2(now)?;
        Ok(())
    }

    fn handle_hard_reset_server_v2(
        &mut self,
        pkt: ControlPacket,
        now: Instant,
    ) -> Result<(), HandshakeError> {
        // The server reset carries its own session ID in the packet header and
        // echoes the client's ID in the remote-session-id field.
        if pkt.remote_session_id != Some(self.session_id) {
            return Err(HandshakeError::UnexpectedPacket(
                "session ID mismatch in HARD_RESET_SERVER_V2".into(),
            ));
        }

        self.reliable.establish_after_hard_reset(pkt.session_id);

        // Move to TLS handshake state
        self.start_tls()?;
        self.state = HandshakeState::TlsHandshake;
        self.drain_tls_output(now);
        Ok(())
    }

    fn start_tls(&mut self) -> Result<(), HandshakeError> {
        let ca = self.config.ca_cert.as_deref().ok_or_else(|| {
            HandshakeError::TlsFailed("an inline <ca> certificate is required".into())
        })?;
        let mut roots = rustls::RootCertStore::empty();
        let mut pem = Cursor::new(ca.as_bytes());
        let certs = rustls_pemfile::certs(&mut pem)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| HandshakeError::TlsFailed(format!("invalid CA PEM: {error}")))?;
        if certs.is_empty() {
            return Err(HandshakeError::TlsFailed(
                "CA PEM contains no certificates".into(),
            ));
        }
        for cert in certs {
            roots.add(cert).map_err(|error| {
                HandshakeError::TlsFailed(format!("invalid CA certificate: {error}"))
            })?;
        }
        let host = self
            .config
            .remotes
            .first()
            .ok_or(HandshakeError::NoEndpoint)?
            .host
            .clone();
        let server_name = if let Ok(address) = host.parse::<IpAddr>() {
            rustls::pki_types::ServerName::IpAddress(address.into())
        } else {
            rustls::pki_types::ServerName::try_from(host.clone()).map_err(|error| {
                HandshakeError::TlsFailed(format!("invalid TLS server name: {error}"))
            })?
        };
        let client_config = rustls::ClientConfig::builder().with_root_certificates(roots);
        let client_config = match (&self.config.client_cert, &self.config.client_key) {
            (Some(cert_pem), Some(key_pem)) => {
                let mut cert_reader = Cursor::new(cert_pem.as_bytes());
                let cert_chain = rustls_pemfile::certs(&mut cert_reader)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|error| {
                        HandshakeError::TlsFailed(format!(
                            "invalid client certificate PEM: {error}"
                        ))
                    })?;
                let mut key_reader = Cursor::new(key_pem.as_bytes());
                let key = rustls_pemfile::private_key(&mut key_reader)
                    .map_err(|error| {
                        HandshakeError::TlsFailed(format!("invalid client key PEM: {error}"))
                    })?
                    .ok_or_else(|| {
                        HandshakeError::TlsFailed("client key PEM contains no private key".into())
                    })?;
                client_config
                    .with_client_auth_cert(cert_chain, key)
                    .map_err(|error| {
                        HandshakeError::TlsFailed(format!("invalid client identity: {error}"))
                    })?
            }
            (None, None) => client_config.with_no_client_auth(),
            _ => {
                return Err(HandshakeError::TlsFailed(
                    "client certificate and private key must be configured together".into(),
                ));
            }
        };
        self.tls = Some(
            rustls::ClientConnection::new(Arc::new(client_config), server_name)
                .map_err(|error| HandshakeError::TlsFailed(error.to_string()))?,
        );
        Ok(())
    }

    fn handle_tls_message(
        &mut self,
        pkt: ControlPacket,
        now: Instant,
    ) -> Result<(), HandshakeError> {
        match pkt.opcode {
            Opcode::AckV1 => {
                self.reliable.handle_inbound(pkt);
                return Ok(());
            }
            Opcode::ControlHardResetServerV2 => {
                // Retransmitted server hard reset: re-ACK packet 0 without aborting TLS.
                if pkt.remote_session_id == Some(self.session_id) {
                    self.reliable.handle_inbound(ControlPacket {
                        opcode: Opcode::AckV1,
                        key_id: pkt.key_id,
                        session_id: pkt.session_id,
                        packet_id: 0,
                        acks: pkt.acks,
                        remote_session_id: pkt.remote_session_id,
                        payload: Vec::new(),
                    });
                }
                return Ok(());
            }
            Opcode::ControlV1 => {}
            _ => {
                return Err(HandshakeError::UnexpectedPacket(
                    "expected P_CONTROL_V1 TLS record".into(),
                ));
            }
        }
        self.reliable.handle_inbound(pkt);
        let (handshaking, application_data) = {
            let tls = self.tls.as_mut().ok_or_else(|| {
                HandshakeError::TlsFailed("TLS client was not initialized".into())
            })?;
            while let Some(payload) = self.reliable.pop_inbound_payload() {
                tls.read_tls(&mut Cursor::new(payload))
                    .map_err(|error| HandshakeError::TlsFailed(error.to_string()))?;
                tls.process_new_packets()
                    .map_err(|error| HandshakeError::TlsFailed(error.to_string()))?;
            }
            let mut application_data = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match tls.reader().read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => application_data.extend_from_slice(&chunk[..count]),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) => {
                        return Err(HandshakeError::TlsFailed(format!(
                            "TLS application read failed: {error}"
                        )));
                    }
                }
            }
            (tls.is_handshaking(), application_data)
        };
        if !application_data.is_empty() {
            self.tls_application_buffer
                .extend_from_slice(&application_data);
            self.consume_tls_application_data(now)?;
        }
        if handshaking {
            self.drain_tls_output(now);
        } else if self.state == HandshakeState::TlsHandshake {
            self.state = HandshakeState::WaitingPushReply;
            self.send_key_method2(now)?;
        }
        self.drain_tls_output(now);
        Ok(())
    }

    fn send_key_method2(&mut self, now: Instant) -> Result<(), HandshakeError> {
        let mut source = ClientKeySource {
            pre_master: [0; 48],
            random1: [0; 32],
            random2: [0; 32],
        };
        let rng = SystemRandom::new();
        for bytes in [
            &mut source.pre_master[..],
            &mut source.random1[..],
            &mut source.random2[..],
        ] {
            rng.fill(bytes)
                .map_err(|_| HandshakeError::TlsFailed("secure random generation failed".into()))?;
        }

        // This string is the OpenVPN client-options compatibility tuple.
        // Keep its tunnel MTU and protocol aligned with the imported profile.
        let proto = match self.carrier_proto {
            CarrierProto::Udp => "UDPv4",
            CarrierProto::Tcp => "TCPv4_CLIENT",
        };
        let tun_mtu = self.config.mtu;
        let link_mtu = tun_mtu.saturating_add(match self.carrier_proto {
            CarrierProto::Udp => 59,
            CarrierProto::Tcp => 61,
        });
        let preferred_cipher = &self.advertised_ciphers[0];
        let options = format!(
            "V4,dev-type tun,link-mtu {link_mtu},tun-mtu {tun_mtu},proto {proto},keydir 0,cipher {preferred_cipher},auth [null-digest],keysize 256,tls-client"
        );
        let peer_ciphers = self.advertised_ciphers.join(":");
        let peer_info = format!(
            "IV_VER=2.6.0\nIV_PLAT=android\nIV_PROTO=10\nIV_NCP=2\nIV_CIPHERS={peer_ciphers}\nIV_LZO=0\nIV_LZ4=0\n"
        );

        let mut message = Vec::with_capacity(512);
        message.extend_from_slice(&[0, 0, 0, 0, 2]);
        message.extend_from_slice(&source.pre_master);
        message.extend_from_slice(&source.random1);
        message.extend_from_slice(&source.random2);
        append_tls_string(&mut message, options.as_bytes())?;
        let (username, password) = auth_user_pass_fields(&self.config)?;
        append_tls_string(&mut message, &username)?;
        append_tls_string(&mut message, &password)?;
        append_tls_string(&mut message, peer_info.as_bytes())?;

        let tls = self
            .tls
            .as_mut()
            .ok_or_else(|| HandshakeError::TlsFailed("TLS client was not initialized".into()))?;
        tls.writer()
            .write_all(&message)
            .map_err(|error| HandshakeError::TlsFailed(error.to_string()))?;
        self.client_key_source = Some(source);
        self.drain_tls_output(now);
        Ok(())
    }

    fn consume_tls_application_data(&mut self, now: Instant) -> Result<(), HandshakeError> {
        if self.server_key_source.is_none() {
            let Some((server_source, consumed)) =
                parse_server_key_method2(&self.tls_application_buffer)?
            else {
                return Ok(());
            };
            self.tls_application_buffer.drain(..consumed);
            self.client_key_source.as_ref().ok_or_else(|| {
                HandshakeError::TlsFailed(
                    "server key material arrived before client exchange".into(),
                )
            })?;
            self.server_key_source = Some(server_source);

            // Ask the server to push tunnel parameters after key authentication.
            self.write_tls_application(b"PUSH_REQUEST\0", now)?;
        }

        while let Some(end) = self
            .tls_application_buffer
            .iter()
            .position(|byte| *byte == 0)
        {
            let message = self
                .tls_application_buffer
                .drain(..=end)
                .collect::<Vec<_>>();
            let text = std::str::from_utf8(&message[..message.len() - 1])
                .map_err(|error| HandshakeError::TlsFailed(error.to_string()))?;
            if text.starts_with("PUSH_REPLY,") {
                self.handle_push_reply(text)?;
                break;
            }
            if text.starts_with("AUTH_FAILED") {
                return Err(HandshakeError::TlsFailed(
                    "server rejected authentication".into(),
                ));
            }
        }
        Ok(())
    }

    fn write_tls_application(&mut self, bytes: &[u8], now: Instant) -> Result<(), HandshakeError> {
        let tls = self
            .tls
            .as_mut()
            .ok_or_else(|| HandshakeError::TlsFailed("TLS client was not initialized".into()))?;
        tls.writer()
            .write_all(bytes)
            .map_err(|error| HandshakeError::TlsFailed(error.to_string()))?;
        self.drain_tls_output(now);
        Ok(())
    }

    fn drain_tls_output(&mut self, now: Instant) {
        let Some(tls) = self.tls.as_mut() else { return };
        let mut bytes = Vec::new();
        if tls.write_tls(&mut bytes).is_err() || bytes.is_empty() {
            return;
        }
        let mtu_payload = self.config.mtu.saturating_sub(128).max(256);
        for chunk in bytes.chunks(mtu_payload) {
            let packet =
                self.reliable
                    .enqueue_outbound(Opcode::ControlV1, self.key_id, chunk.to_vec(), now);
            self.queue_control_packet(packet);
        }
    }

    fn handle_push_reply(&mut self, reply: &str) -> Result<(), HandshakeError> {
        self.pushed_tun = Some(parse_push_reply(reply));
        let mut peer_id = None;
        let mut cipher = None;
        let mut tls_ekm = false;
        for option in reply.split(',').skip(1) {
            let mut parts = option.splitn(2, char::is_whitespace);
            match parts.next().unwrap_or_default() {
                "peer-id" => {
                    peer_id = parts
                        .next()
                        .and_then(|value| value.trim().parse::<u32>().ok())
                }
                "cipher" => cipher = parts.next().map(str::trim).map(str::to_owned),
                "key-derivation" => {
                    tls_ekm = parts.next().is_some_and(|value| value.trim() == "tls-ekm")
                }
                "protocol-flags" => {
                    tls_ekm = parts
                        .next()
                        .is_some_and(|value| value.split_whitespace().any(|flag| flag == "tls-ekm"))
                }
                _ => {}
            }
        }
        let peer_id = peer_id.ok_or_else(|| {
            HandshakeError::TlsFailed(
                "server PUSH_REPLY omitted peer-id; P_DATA_V2 cannot be used".into(),
            )
        })?;
        if peer_id > 0x00ff_ffff {
            return Err(HandshakeError::TlsFailed(
                "server peer-id is outside the 24-bit range".into(),
            ));
        }
        let cipher = cipher.unwrap_or_else(|| self.advertised_ciphers[0].clone());
        if !self.advertised_ciphers.contains(&cipher) {
            return Err(HandshakeError::TlsFailed(format!(
                "server selected unadvertised data cipher: {cipher}"
            )));
        }
        let cipher = DataCipher::from_str_name(&cipher)
            .map_err(|error| HandshakeError::TlsFailed(error.to_string()))?;
        let key_block = Zeroizing::new(if tls_ekm {
            let tls = self.tls.as_ref().ok_or_else(|| {
                HandshakeError::TlsFailed("TLS client was not initialized".into())
            })?;
            tls.export_keying_material([0u8; 256], b"EXPORTER-OpenVPN-datakeys", None)
                .map_err(|error| {
                    HandshakeError::TlsFailed(format!("TLS exporter failed: {error}"))
                })?
        } else {
            let client = self.client_key_source.as_ref().ok_or_else(|| {
                HandshakeError::TlsFailed("client key material is missing".into())
            })?;
            let server = self.server_key_source.as_ref().ok_or_else(|| {
                HandshakeError::TlsFailed("server key material is missing".into())
            })?;
            let server_sid = self.reliable.remote_session_id().ok_or_else(|| {
                HandshakeError::TlsFailed("server control-channel session ID is missing".into())
            })?;
            derive_key_block(client, server, &self.session_id, &server_sid)
        });

        // OpenVPN key-method-2 stores two fixed-size key records. The client
        // record is used for client-to-server traffic; the server record is
        // used for server-to-client traffic. In AEAD mode the HMAC slot is
        // repurposed to hold the implicit IV.
        let (encrypt_key, decrypt_key, encrypt_iv, decrypt_iv) = data_key_material(&key_block);
        let mut peer = [0u8; 3];
        peer.copy_from_slice(&peer_id.to_be_bytes()[1..]);
        self.data_crypto = Some(DataChannelCrypto::new(
            cipher,
            self.key_id,
            peer,
            &encrypt_key,
            &decrypt_key,
            encrypt_iv,
            decrypt_iv,
        )?);
        self.client_key_source = None;
        self.server_key_source = None;
        self.state = HandshakeState::Established;
        Ok(())
    }
}

/// Username and password bytes for key-method-2.
///
/// Certificate-only profiles send two empty strings. `auth-user-pass` without
/// both fields fails closed instead of offering a blank login.
pub fn auth_user_pass_fields(
    config: &ParsedOvpnConfig,
) -> Result<(Vec<u8>, Vec<u8>), HandshakeError> {
    if !config.auth_user_pass {
        return Ok((Vec::new(), Vec::new()));
    }
    let username = config.username.as_deref().filter(|value| !value.is_empty());
    let password = config.password.as_ref().filter(|value| !value.is_empty());
    let (Some(username), Some(password)) = (username, password) else {
        return Err(HandshakeError::TlsFailed(
            "auth-user-pass is set but credentials are missing".into(),
        ));
    };
    Ok((username.as_bytes().to_vec(), password.as_bytes().to_vec()))
}

/// Tunnel parameters carried in a `PUSH_REPLY`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushedTun {
    pub address: Option<String>,
    pub prefix: Option<u8>,
    pub ipv6_address: Option<String>,
    pub ipv6_prefix: Option<u8>,
    pub dns: Vec<String>,
    pub mtu: Option<usize>,
    pub ping_secs: Option<u32>,
    pub ping_restart_secs: Option<u32>,
}

impl PushedTun {
    /// Text `OpenVpnCoordinator.applyPushReply` already understands.
    #[must_use]
    pub fn as_push_reply(&self) -> String {
        let mut parts = Vec::new();
        if let Some(address) = &self.address {
            let peer = match self.prefix {
                Some(prefix) => mask_from_prefix(prefix),
                None => "255.255.255.252".to_owned(),
            };
            parts.push(format!("ifconfig {address} {peer}"));
        }
        if let (Some(address), Some(prefix)) = (&self.ipv6_address, self.ipv6_prefix) {
            parts.push(format!("ifconfig-ipv6 {address}/{prefix}"));
        }
        for dns in &self.dns {
            parts.push(format!("dhcp-option DNS {dns}"));
        }
        if let Some(mtu) = self.mtu {
            parts.push(format!("tun-mtu {mtu}"));
        }
        if let Some(ping) = self.ping_secs {
            parts.push(format!("ping {ping}"));
        }
        if let Some(restart) = self.ping_restart_secs {
            parts.push(format!("ping-restart {restart}"));
        }
        format!("PUSH_REPLY,{}", parts.join(","))
    }
}

fn mask_from_prefix(prefix: u8) -> String {
    let bits = u32::MAX
        .checked_shl(32 - u32::from(prefix.min(32)))
        .unwrap_or(0);
    format!(
        "{}.{}.{}.{}",
        (bits >> 24) & 0xff,
        (bits >> 16) & 0xff,
        (bits >> 8) & 0xff,
        bits & 0xff
    )
}

/// Parses `ifconfig`, `dhcp-option DNS`, `tun-mtu`, `ping`, and `ping-restart`.
#[must_use]
pub fn parse_push_reply(reply: &str) -> PushedTun {
    let mut tun = PushedTun {
        address: None,
        prefix: None,
        ipv6_address: None,
        ipv6_prefix: None,
        dns: Vec::new(),
        mtu: None,
        ping_secs: None,
        ping_restart_secs: None,
    };
    let body = reply.strip_prefix("PUSH_REPLY,").unwrap_or(reply);
    for option in body.split(',') {
        let mut parts = option.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        match key {
            "ifconfig" => {
                let Some(address) = parts.next() else {
                    continue;
                };
                tun.address = Some(address.to_owned());
                tun.prefix = parts.next().map(prefix_from_ifconfig_peer);
            }
            "ifconfig-ipv6" => {
                let Some(token) = parts.next() else {
                    continue;
                };
                if let Some((address, prefix)) = token.split_once('/') {
                    tun.ipv6_address = Some(address.to_owned());
                    tun.ipv6_prefix = prefix.parse().ok();
                } else {
                    tun.ipv6_address = Some(token.to_owned());
                    tun.ipv6_prefix = parts.next().and_then(|value| {
                        if value.contains(':') {
                            None
                        } else {
                            value.parse().ok()
                        }
                    });
                }
            }
            "tun-mtu" => {
                if let Some(mtu) = parts.next().and_then(|value| value.parse().ok())
                    && (576..=1500).contains(&mtu)
                {
                    tun.mtu = Some(mtu);
                }
            }
            "dhcp-option" => {
                if parts
                    .next()
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("DNS"))
                    && let Some(dns) = parts.next()
                {
                    tun.dns.push(dns.to_owned());
                }
            }
            "ping" => tun.ping_secs = parts.next().and_then(|value| value.parse().ok()),
            "ping-restart" => {
                tun.ping_restart_secs = parts.next().and_then(|value| value.parse().ok());
            }
            _ => {}
        }
    }
    tun
}

fn prefix_from_ifconfig_peer(token: &str) -> u8 {
    let Ok(ip) = token.parse::<std::net::Ipv4Addr>() else {
        return 30;
    };
    let bits = u32::from(ip);
    let inverse = !bits;
    if inverse & inverse.wrapping_add(1) == 0 {
        return u8::try_from(bits.count_ones()).unwrap_or(32);
    }
    30
}

fn append_tls_string(output: &mut Vec<u8>, value: &[u8]) -> Result<(), HandshakeError> {
    let length = value
        .len()
        .checked_add(1)
        .ok_or_else(|| HandshakeError::TlsFailed("TLS control string length overflow".into()))?;
    let length = u16::try_from(length)
        .map_err(|_| HandshakeError::TlsFailed("TLS control string is too long".into()))?;
    output.extend_from_slice(&length.to_be_bytes());
    output.extend_from_slice(value);
    output.push(0);
    Ok(())
}

pub(crate) fn data_key_material(key_block: &[u8; 256]) -> ([u8; 32], [u8; 32], [u8; 8], [u8; 8]) {
    let client_key = key_block[..32].try_into().expect("32-byte client key slot");
    let server_key = key_block
        [OPENVPN_KEY_BLOCK_SERVER_OFFSET..OPENVPN_KEY_BLOCK_SERVER_OFFSET + 32]
        .try_into()
        .expect("32-byte server key slot");
    let client_iv = key_block[OPENVPN_KEY_BLOCK_HMAC_OFFSET..OPENVPN_KEY_BLOCK_HMAC_OFFSET + 8]
        .try_into()
        .expect("8-byte client implicit IV slot");
    let server_hmac_offset = OPENVPN_KEY_BLOCK_SERVER_OFFSET + OPENVPN_KEY_BLOCK_HMAC_OFFSET;
    let server_iv = key_block[server_hmac_offset..server_hmac_offset + 8]
        .try_into()
        .expect("8-byte server implicit IV slot");
    (client_key, server_key, client_iv, server_iv)
}

fn parse_server_key_method2(
    bytes: &[u8],
) -> Result<Option<(ServerKeySource, usize)>, HandshakeError> {
    const FIXED: usize = 5 + 64;
    if bytes.len() < FIXED + 2 {
        return Ok(None);
    }
    if bytes[..4] != [0, 0, 0, 0] || bytes[4] != 2 {
        return Err(HandshakeError::UnexpectedPacket(
            "server sent an unsupported OpenVPN key method".into(),
        ));
    }
    let mut random1 = [0u8; 32];
    random1.copy_from_slice(&bytes[5..37]);
    let mut random2 = [0u8; 32];
    random2.copy_from_slice(&bytes[37..69]);
    let mut offset = FIXED;
    for _ in 0..4 {
        let Some(length_bytes) = bytes.get(offset..offset + 2) else {
            return Ok(None);
        };
        let length = usize::from(u16::from_be_bytes([length_bytes[0], length_bytes[1]]));
        offset += 2;
        let Some(value) = bytes.get(offset..offset + length) else {
            return Ok(None);
        };
        if length > 0 && value.last() != Some(&0) {
            return Err(HandshakeError::UnexpectedPacket(
                "server key-method string is not NUL terminated".into(),
            ));
        }
        offset += length;
    }
    Ok(Some((ServerKeySource { random1, random2 }, offset)))
}

fn unix_time_secs() -> u32 {
    u32::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    )
    .unwrap_or(u32::MAX)
}

/// Generate random session ID.
fn generate_session_id() -> Result<[u8; 8], HandshakeError> {
    let mut bytes = [0u8; 8];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| HandshakeError::TlsFailed("secure random generation failed".into()))?;
    Ok(bytes)
}

/// Check if payload is a PUSH_REPLY directive at an exact protocol boundary.
/// Check if control packet is DataV2.
fn is_data_v2(pkt: &ControlPacket) -> bool {
    pkt.opcode == Opcode::DataV2
}

/// Convert DecryptedControl to ControlPacket for reliable engine.
fn decrypted_to_control_packet(dec: DecryptedControl) -> ControlPacket {
    let mut pkt = ControlPacket::new(dec.opcode, dec.key_id, dec.session_id, dec.packet_id);
    pkt.payload = dec.payload;
    pkt
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::openvpn::config::parse_ovpn;

    #[test]
    fn aead_material_uses_openvpn_key2_cipher_and_hmac_slots() {
        let mut key_block = [0u8; 256];
        for (index, byte) in key_block.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let (client_key, server_key, client_iv, server_iv) = data_key_material(&key_block);
        assert_eq!(client_key, key_block[..32]);
        assert_eq!(server_key, key_block[128..160]);
        assert_eq!(client_iv, key_block[64..72]);
        assert_eq!(server_iv, key_block[192..200]);
    }

    #[test]
    fn auth_user_pass_refuses_a_blank_login() {
        let ovpn = "client\ndev tun\nremote 192.0.2.1 1194\nauth-user-pass\n";
        let mut config = parse_ovpn(ovpn).unwrap();
        let missing = auth_user_pass_fields(&config).unwrap_err();
        assert!(missing.to_string().contains("credentials are missing"));
        config.set_user_pass("ada", "secret");
        let (user, pass) = auth_user_pass_fields(&config).unwrap();
        assert_eq!(user, b"ada");
        assert_eq!(pass, b"secret");
        assert_eq!(format!("{:?}", config.password), "Some(AuthSecret(***))");
    }

    #[test]
    fn push_reply_records_tun_shape() {
        let tun = parse_push_reply(
            "PUSH_REPLY,ifconfig 10.8.0.2 255.255.255.0,dhcp-option DNS 10.8.0.1,tun-mtu 1400,ping 10,ping-restart 60,peer-id 3",
        );
        assert_eq!(tun.address.as_deref(), Some("10.8.0.2"));
        assert_eq!(tun.prefix, Some(24));
        assert_eq!(tun.dns, vec!["10.8.0.1".to_string()]);
        assert_eq!(tun.mtu, Some(1400));
        assert_eq!(tun.ping_secs, Some(10));
        assert_eq!(tun.ping_restart_secs, Some(60));
        assert_eq!(tun.ipv6_address, None);
        let v6 = parse_push_reply(
            "PUSH_REPLY,ifconfig 10.8.0.2 255.255.255.0,ifconfig-ipv6 fd00:107::2/64 fd00:107::1",
        );
        assert_eq!(v6.ipv6_address.as_deref(), Some("fd00:107::2"));
        assert_eq!(v6.ipv6_prefix, Some(64));
        assert!(v6.as_push_reply().contains("ifconfig-ipv6 fd00:107::2/64"));
        let separate = parse_push_reply("PUSH_REPLY,ifconfig-ipv6 fd00:107::2 64");
        assert_eq!(separate.ipv6_prefix, Some(64));
    }

    #[test]
    fn empty_tls_string_includes_its_nul_terminator() {
        let mut encoded = Vec::new();
        append_tls_string(&mut encoded, b"").unwrap();
        assert_eq!(encoded, [0, 1, 0]);
    }

    #[test]
    fn test_handshake_driver_creation() {
        let ovpn = "client\ndev tun\nproto udp\nremote 1.2.3.4 1194\n";
        let config = parse_ovpn(ovpn).unwrap();
        let endpoint: SocketAddr = "1.2.3.4:1194".parse().unwrap();

        let driver = HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1);
        assert!(driver.is_ok());
        let driver = driver.unwrap();
        assert_eq!(driver.state(), HandshakeState::NeedHardReset);
    }

    #[test]
    fn test_hard_reset_client_v2_sent() {
        let ovpn = "client\ndev tun\nproto udp\nremote 1.2.3.4 1194\n";
        let config = parse_ovpn(ovpn).unwrap();
        let endpoint: SocketAddr = "1.2.3.4:1194".parse().unwrap();

        let mut driver = HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1).unwrap();
        let outbound = driver.poll_outbound(Instant::now());
        assert!(outbound.is_some());
        let outbound = outbound.unwrap();
        assert!(outbound.is_control);
        assert_eq!(driver.state(), HandshakeState::WaitingHardResetServer);
    }

    #[test]
    fn tls_crypt_v2_hard_reset_appends_the_wrapped_key() {
        let mut server = [0u8; 128];
        server[..32].fill(0x11);
        server[64..96].fill(0x33);
        let mut client = [0u8; 256];
        client[..32].fill(0xA1);
        client[64..96].fill(0xA2);
        client[128..160].fill(0xB1);
        client[192..224].fill(0xB2);
        let wrapped =
            crate::openvpn::crypt::wrap_tls_crypt_v2_client_key(&server, &client, b"meta").unwrap();
        let mut file = client.to_vec();
        file.extend_from_slice(&wrapped);
        let pem = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &file);
        let ovpn = format!(
            "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n<tls-crypt-v2>\n-----BEGIN OpenVPN tls-crypt-v2 client key-----\n{pem}\n-----END OpenVPN tls-crypt-v2 client key-----\n</tls-crypt-v2>\n"
        );
        let config = parse_ovpn(&ovpn).unwrap();
        let endpoint: SocketAddr = "192.0.2.1:1194".parse().unwrap();
        let mut driver = HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1).unwrap();
        let outbound = driver.poll_outbound(Instant::now()).unwrap();
        let bytes = &outbound.bytes;
        let (opcode, _) = Opcode::parse_header(bytes[0]).unwrap();
        assert_eq!(opcode, Opcode::ControlHardResetClientV3);
        assert!(bytes.ends_with(&wrapped));
    }

    fn static_key_block(bytes: &[u8; 256]) -> String {
        let mut text = String::from("-----BEGIN OpenVPN Static key V1-----\n");
        for (index, byte) in bytes.iter().enumerate() {
            text.push_str(&format!("{byte:02x}"));
            if index % 16 == 15 {
                text.push('\n');
            }
        }
        text.push_str("-----END OpenVPN Static key V1-----\n");
        text
    }

    #[test]
    fn tls_auth_stays_fail_closed() {
        let endpoint: SocketAddr = "192.0.2.1:1194".parse().unwrap();
        for body in ["AAAA", &"ab".repeat(32)] {
            let ovpn = format!(
                "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n<tls-auth>\n{body}\n</tls-auth>\n"
            );
            let config = parse_ovpn(&ovpn).unwrap();
            match HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1) {
                Err(error) => {
                    let message = error.to_string();
                    assert!(message.contains("tls-auth"), "{message}");
                    assert!(!message.contains("not implemented"), "{message}");
                }
                Ok(_) => panic!("truncated tls-auth key should fail closed"),
            }
        }
    }

    #[test]
    fn tls_auth_profile_leaves_need_hard_reset() {
        let mut raw = [0u8; 256];
        for (index, byte) in raw.iter_mut().enumerate() {
            *byte = (index.wrapping_mul(3)) as u8;
        }
        let block = static_key_block(&raw);
        let ovpn = format!(
            "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\nkey-direction 1\nauth SHA256\n<tls-auth>\n{block}</tls-auth>\n"
        );
        let config = parse_ovpn(&ovpn).unwrap();
        let endpoint: SocketAddr = "192.0.2.1:1194".parse().unwrap();
        let mut driver = HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1).unwrap();
        assert_eq!(driver.state(), HandshakeState::NeedHardReset);
        let outbound = driver.poll_outbound(Instant::now()).unwrap();
        assert_eq!(driver.state(), HandshakeState::WaitingHardResetServer);
        let (opcode, _) = Opcode::parse_header(outbound.bytes[0]).unwrap();
        assert_eq!(opcode, Opcode::ControlHardResetClientV2);
        let mut peer =
            crate::openvpn::crypt::TlsAuth::from_profile(&block, Some(0), Some("SHA256")).unwrap();
        let inner = peer.unwrap_control(&outbound.bytes).unwrap();
        let parsed = ControlPacket::parse(&inner).unwrap();
        assert_eq!(parsed.opcode, Opcode::ControlHardResetClientV2);
        assert_eq!(parsed.session_id, driver.session_id);

        let mut tampered = outbound.bytes.clone();
        tampered[9] ^= 0xff;
        let result = driver
            .process_inbound(endpoint, &tampered, Instant::now())
            .unwrap();
        assert_eq!(result, InboundResult::Consumed);
        assert_eq!(driver.state(), HandshakeState::WaitingHardResetServer);
    }

    #[test]
    fn tls_auth_with_tls_crypt_fails_closed() {
        let block = static_key_block(&[0x5a; 256]);
        let ovpn = format!(
            "client\ndev tun\nproto udp\nremote 192.0.2.1 1194\n<tls-auth>\n{block}</tls-auth>\n<tls-crypt>\n{block}</tls-crypt>\n"
        );
        let config = parse_ovpn(&ovpn).unwrap();
        let endpoint: SocketAddr = "192.0.2.1:1194".parse().unwrap();
        match HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1) {
            Err(error) => {
                let message = error.to_string();
                assert!(message.contains("tls-auth"), "{message}");
                assert!(message.contains("tls-crypt"), "{message}");
            }
            Ok(_) => panic!("tls-auth with tls-crypt should fail closed"),
        }
    }

    #[test]
    fn test_handshake_timeout() {
        let ovpn = "client\ndev tun\nproto udp\nremote 1.2.3.4 1194\n";
        let config = parse_ovpn(ovpn).unwrap();
        let endpoint: SocketAddr = "1.2.3.4:1194".parse().unwrap();

        let mut driver = HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1).unwrap();
        let started = Instant::now();
        driver.poll_outbound(started);
        let timeout = started + Duration::from_secs(60);
        assert!(driver.poll_outbound(timeout).is_none());
        assert_eq!(driver.state(), HandshakeState::Failed);
    }

    #[test]
    fn test_server_key_method2_message_parses_all_length_prefixed_strings() {
        let mut message = vec![0, 0, 0, 0, 2];
        message.extend_from_slice(&[1; 32]);
        message.extend_from_slice(&[2; 32]);
        append_tls_string(&mut message, b"V4,options").unwrap();
        append_tls_string(&mut message, b"").unwrap();
        append_tls_string(&mut message, b"").unwrap();
        append_tls_string(&mut message, b"IV_VER=2.6.0").unwrap();

        let (server, consumed) = parse_server_key_method2(&message).unwrap().unwrap();
        assert_eq!(server.random1, [1; 32]);
        assert_eq!(server.random2, [2; 32]);
        assert_eq!(consumed, message.len());
    }

    #[test]
    fn test_server_key_method2_parser_waits_for_fragmented_message() {
        let mut message = vec![0, 0, 0, 0, 2];
        message.extend_from_slice(&[1; 32]);
        message.extend_from_slice(&[2; 32]);
        append_tls_string(&mut message, b"options").unwrap();
        append_tls_string(&mut message, b"").unwrap();
        append_tls_string(&mut message, b"").unwrap();
        append_tls_string(&mut message, b"peerinfo").unwrap();

        assert!(
            parse_server_key_method2(&message[..message.len() - 1])
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn hard_reset_client_retransmits_when_unacknowledged() {
        let ovpn = "client\ndev tun\nproto udp\nremote 1.2.3.4 1194\n";
        let config = parse_ovpn(ovpn).unwrap();
        let endpoint: SocketAddr = "1.2.3.4:1194".parse().unwrap();

        let mut driver = HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1).unwrap();
        let started = Instant::now();
        let first = driver.poll_outbound(started).expect("initial hard reset");
        assert!(first.is_control);
        assert_eq!(driver.state(), HandshakeState::WaitingHardResetServer);

        // Before the retransmit interval, nothing is queued.
        assert!(
            driver
                .poll_outbound(started + Duration::from_millis(500))
                .is_none()
        );

        // After the 2s retransmit timeout, the hard reset is retransmitted.
        let retry = driver
            .poll_outbound(started + Duration::from_secs(3))
            .expect("hard reset must retransmit when unacknowledged");
        assert!(retry.is_control);
        let (opcode, _) = Opcode::parse_header(retry.bytes[0]).unwrap();
        assert_eq!(opcode, Opcode::ControlHardResetClientV2);
    }

    #[test]
    fn tls_handshake_tolerates_ack_v1_packets() {
        let ca = include_str!("mock_ca.crt");
        let ovpn = format!("client\ndev tun\nproto udp\nremote 1.2.3.4 1194\n<ca>\n{ca}\n</ca>\n");
        let config = parse_ovpn(&ovpn).unwrap();
        let endpoint: SocketAddr = "1.2.3.4:1194".parse().unwrap();

        let mut driver = HandshakeDriver::new(config, endpoint, CarrierProto::Udp, 1, 1).unwrap();
        let now = Instant::now();
        let _ = driver.poll_outbound(now).unwrap();

        // Simulate a server HARD_RESET_SERVER_V2 acknowledging packet 0.
        let server_sid = [0xAA; 8];
        let mut server_reset =
            ControlPacket::new(Opcode::ControlHardResetServerV2, 0, server_sid, 0);
        server_reset.acks = vec![0];
        server_reset.remote_session_id = Some(driver.session_id);
        let res = driver
            .process_inbound(endpoint, &server_reset.serialize(), now)
            .unwrap();
        assert_eq!(res, InboundResult::Consumed);
        assert_eq!(driver.state(), HandshakeState::TlsHandshake);

        // Now deliver an ACK_V1 packet during TlsHandshake — must NOT fail with UnexpectedPacket.
        let mut ack = ControlPacket::new(Opcode::AckV1, 0, server_sid, 0);
        ack.acks = vec![1];
        ack.remote_session_id = Some(driver.session_id);
        let ack_res = driver
            .process_inbound(endpoint, &ack.serialize(), now)
            .unwrap();
        assert_eq!(ack_res, InboundResult::Consumed);
        assert_eq!(driver.state(), HandshakeState::TlsHandshake);
    }

    #[test]
    fn socket_protect_callback_can_be_replaced_across_restarts() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let first_hits = Arc::new(AtomicUsize::new(0));
        let second_hits = Arc::new(AtomicUsize::new(0));

        let c1 = Arc::clone(&first_hits);
        crate::openvpn::set_socket_protect(Arc::new(move |_fd| {
            c1.fetch_add(1, Ordering::SeqCst);
            true
        }));
        assert!(crate::openvpn::protect_socket(10));
        assert_eq!(first_hits.load(Ordering::SeqCst), 1);

        crate::openvpn::clear_socket_protect();
        assert!(!crate::openvpn::protect_socket(10));

        let c2 = Arc::clone(&second_hits);
        crate::openvpn::set_socket_protect(Arc::new(move |_fd| {
            c2.fetch_add(1, Ordering::SeqCst);
            true
        }));
        assert!(crate::openvpn::protect_socket(11));
        assert_eq!(first_hits.load(Ordering::SeqCst), 1);
        assert_eq!(second_hits.load(Ordering::SeqCst), 1);

        crate::openvpn::clear_socket_protect();
    }
}
