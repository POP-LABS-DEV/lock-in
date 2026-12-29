use std::net::IpAddr;
use std::ops::Deref;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use lockin_proto::network::v1::{WireGuardConfig, WireGuardPeer};
use thiserror::Error;

use crate::error::Error;

const FORBIDDEN_DIRECTIVES: &[&str] =
    &["preup", "postup", "predown", "postdown", "table", "fwmark"];

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WgConfigError {
    #[error("forbidden directive: {0}")]
    ForbiddenDirective(String),
    #[error("missing interface section")]
    MissingInterface,
    #[error("missing private key")]
    MissingPrivateKey,
    #[error("invalid private key")]
    InvalidPrivateKey,
    #[error("missing public key")]
    MissingPublicKey,
    #[error("invalid public key")]
    InvalidPublicKey,
    #[error("invalid preshared key")]
    InvalidPresharedKey,
    #[error("missing endpoint")]
    MissingEndpoint,
    #[error("invalid endpoint: {0}")]
    InvalidEndpoint(String),
    #[error("invalid allowed ip: {0}")]
    InvalidAllowedIp(String),
    #[error("invalid mtu: {0}")]
    InvalidMtu(String),
    #[error("invalid keepalive: {0}")]
    InvalidKeepalive(String),
    #[error("no peers configured")]
    NoPeers,
    #[error("bad config")]
    BadConfig,
}

impl From<WgConfigError> for Error {
    fn from(_: WgConfigError) -> Self {
        Error::BadConfig
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WgConfig {
    pub private_key: Vec<u8>,
    pub addresses: Vec<String>,
    pub dns: Vec<String>,
    pub mtu: u16,
    pub peers: Vec<WgPeer>,
    proto: WireGuardConfig,
}

impl Deref for WgConfig {
    type Target = WireGuardConfig;
    fn deref(&self) -> &Self::Target {
        &self.proto
    }
}

impl From<WgConfig> for WireGuardConfig {
    fn from(c: WgConfig) -> Self {
        c.proto
    }
}

impl From<&WgConfig> for WireGuardConfig {
    fn from(c: &WgConfig) -> Self {
        c.proto.clone()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgPeer {
    pub public_key: Vec<u8>,
    pub preshared_key: Vec<u8>,
    pub endpoint: String,
    pub endpoint_host: String,
    pub endpoint_port: u16,
    pub allowed_ips: Vec<String>,
    pub persistent_keepalive_seconds: u16,
}

impl From<WgPeer> for WireGuardPeer {
    fn from(p: WgPeer) -> Self {
        WireGuardPeer {
            public_key: p.public_key,
            preshared_key: p.preshared_key,
            endpoint: p.endpoint,
            allowed_ips: p.allowed_ips,
            persistent_keepalive_seconds: i32::from(p.persistent_keepalive_seconds),
        }
    }
}

impl From<&WgPeer> for WireGuardPeer {
    fn from(p: &WgPeer) -> Self {
        WireGuardPeer {
            public_key: p.public_key.clone(),
            preshared_key: p.preshared_key.clone(),
            endpoint: p.endpoint.clone(),
            allowed_ips: p.allowed_ips.clone(),
            persistent_keepalive_seconds: i32::from(p.persistent_keepalive_seconds),
        }
    }
}

/// Parses and validates one wg-quick configuration.
///
/// # Errors
///
/// Returns [`WgConfigError`] if the config contains forbidden directives,
/// invalid keys, bad CIDR addresses, or invalid endpoint formats.
pub fn parse_wg_quick(text: &str) -> std::result::Result<WgConfig, WgConfigError> {
    let mut in_interface = false;
    let mut private_key = None;
    let mut addresses = Vec::new();
    let mut dns = Vec::new();
    let mut mtu: u16 = 0;
    let mut peers = Vec::new();
    let mut peer: Option<PeerDraft> = None;

    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(section) = section(line) {
            if let Some(done) = peer.take() {
                peers.push(done.finish()?);
            }
            match section {
                "Interface" => in_interface = true,
                "Peer" => {
                    if !in_interface {
                        return Err(WgConfigError::MissingInterface);
                    }
                    peer = Some(PeerDraft::default());
                }
                _ => return Err(WgConfigError::BadConfig),
            }
            continue;
        }
        let (key, value) = split_kv(line)?;
        if is_forbidden_directive(key) {
            return Err(WgConfigError::ForbiddenDirective(key.to_string()));
        }
        if let Some(draft) = peer.as_mut() {
            draft.set(key, value)?;
        } else if in_interface {
            match key {
                "PrivateKey" => {
                    private_key = Some(decode_key_strict(value, true)?.to_vec());
                }
                "Address" => push_csv(&mut addresses, value),
                "DNS" => push_csv(&mut dns, value),
                "MTU" => {
                    mtu = value
                        .parse()
                        .map_err(|_| WgConfigError::InvalidMtu(value.to_string()))?;
                }
                _ => {}
            }
        } else {
            return Err(WgConfigError::BadConfig);
        }
    }
    if let Some(done) = peer.take() {
        peers.push(done.finish()?);
    }
    if peers.is_empty() {
        return Err(WgConfigError::NoPeers);
    }
    let private_key = private_key.ok_or(WgConfigError::MissingPrivateKey)?;

    let proto = WireGuardConfig {
        private_key: private_key.clone(),
        addresses: addresses.clone(),
        dns: dns.clone(),
        mtu: i32::from(mtu),
        peers: peers.iter().map(WireGuardPeer::from).collect(),
    };

    Ok(WgConfig {
        private_key,
        addresses,
        dns,
        mtu,
        peers,
        proto,
    })
}

#[derive(Default)]
struct PeerDraft {
    public_key: Option<[u8; 32]>,
    preshared_key: Vec<u8>,
    endpoint: Option<(String, String, u16)>,
    allowed_ips: Vec<String>,
    keepalive: u16,
}

impl PeerDraft {
    fn set(&mut self, key: &str, value: &str) -> std::result::Result<(), WgConfigError> {
        match key {
            "PublicKey" => self.public_key = Some(decode_key_strict(value, false)?),
            "PresharedKey" => self.preshared_key = decode_psk_strict(value)?,
            "Endpoint" => self.endpoint = Some(parse_endpoint(value)?),
            "AllowedIPs" => {
                for part in value.split(',') {
                    let part = part.trim();
                    if !part.is_empty() {
                        validate_cidr(part)?;
                        self.allowed_ips.push(part.to_owned());
                    }
                }
            }
            "PersistentKeepalive" => {
                self.keepalive = value
                    .parse()
                    .map_err(|_| WgConfigError::InvalidKeepalive(value.to_string()))?;
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(self) -> std::result::Result<WgPeer, WgConfigError> {
        let public_key = self
            .public_key
            .ok_or(WgConfigError::MissingPublicKey)?
            .to_vec();
        let (endpoint, endpoint_host, endpoint_port) =
            self.endpoint.ok_or(WgConfigError::MissingEndpoint)?;
        Ok(WgPeer {
            public_key,
            preshared_key: self.preshared_key,
            endpoint,
            endpoint_host,
            endpoint_port,
            allowed_ips: self.allowed_ips,
            persistent_keepalive_seconds: self.keepalive,
        })
    }
}

fn is_forbidden_directive(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    FORBIDDEN_DIRECTIVES.contains(&lower.as_str())
}

fn section(line: &str) -> Option<&str> {
    let line = line.trim();
    if line.starts_with('[') && line.ends_with(']') {
        Some(line[1..line.len() - 1].trim())
    } else {
        None
    }
}

fn split_kv(line: &str) -> std::result::Result<(&str, &str), WgConfigError> {
    let (key, value) = line.split_once('=').ok_or(WgConfigError::BadConfig)?;
    let value = value.trim();
    if value.is_empty() {
        return Err(WgConfigError::BadConfig);
    }
    Ok((key.trim(), value))
}

fn strip_comment(line: &str) -> &str {
    match line.find(" #") {
        Some(index) => &line[..index],
        None if line.trim_start().starts_with('#') => "",
        None => line,
    }
}

fn push_csv(out: &mut Vec<String>, value: &str) {
    for part in value.split(',') {
        let part = part.trim();
        if !part.is_empty() {
            out.push(part.to_owned());
        }
    }
}

fn decode_key_strict(
    value: &str,
    is_private: bool,
) -> std::result::Result<[u8; 32], WgConfigError> {
    let text = value.trim();
    if text.len() != 44 {
        return Err(if is_private {
            WgConfigError::InvalidPrivateKey
        } else {
            WgConfigError::InvalidPublicKey
        });
    }
    let bytes = STANDARD
        .decode(text)
        .or_else(|_| STANDARD_NO_PAD.decode(text))
        .map_err(|_| {
            if is_private {
                WgConfigError::InvalidPrivateKey
            } else {
                WgConfigError::InvalidPublicKey
            }
        })?;
    bytes.try_into().map_err(|_| {
        if is_private {
            WgConfigError::InvalidPrivateKey
        } else {
            WgConfigError::InvalidPublicKey
        }
    })
}

fn decode_psk_strict(value: &str) -> std::result::Result<Vec<u8>, WgConfigError> {
    let text = value.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.len() != 44 {
        return Err(WgConfigError::InvalidPresharedKey);
    }
    let bytes = STANDARD
        .decode(text)
        .or_else(|_| STANDARD_NO_PAD.decode(text))
        .map_err(|_| WgConfigError::InvalidPresharedKey)?;
    if bytes.len() != 32 {
        return Err(WgConfigError::InvalidPresharedKey);
    }
    Ok(bytes)
}

fn validate_cidr(text: &str) -> std::result::Result<(), WgConfigError> {
    let text = text.trim();
    let (ip_str, prefix_str) = text
        .split_once('/')
        .ok_or_else(|| WgConfigError::InvalidAllowedIp(text.to_string()))?;
    let ip: IpAddr = ip_str
        .trim()
        .parse()
        .map_err(|_| WgConfigError::InvalidAllowedIp(text.to_string()))?;
    let prefix: u8 = prefix_str
        .trim()
        .parse()
        .map_err(|_| WgConfigError::InvalidAllowedIp(text.to_string()))?;
    let max = if ip.is_ipv4() { 32 } else { 128 };
    if prefix > max {
        return Err(WgConfigError::InvalidAllowedIp(text.to_string()));
    }
    Ok(())
}

fn parse_endpoint(raw: &str) -> std::result::Result<(String, String, u16), WgConfigError> {
    let raw = raw.trim();
    let (host, port_str) = if let Some(rest) = raw.strip_prefix('[') {
        let (host, after) = rest
            .split_once(']')
            .ok_or_else(|| WgConfigError::InvalidEndpoint(raw.to_string()))?;
        let port_str = after
            .strip_prefix(':')
            .ok_or_else(|| WgConfigError::InvalidEndpoint(raw.to_string()))?;
        (host, port_str)
    } else {
        let (host, port_str) = raw
            .rsplit_once(':')
            .ok_or_else(|| WgConfigError::InvalidEndpoint(raw.to_string()))?;
        (host, port_str)
    };
    let host = host.trim();
    if host.is_empty() {
        return Err(WgConfigError::InvalidEndpoint(raw.to_string()));
    }
    let port: u16 = port_str
        .trim()
        .parse()
        .map_err(|_| WgConfigError::InvalidEndpoint(raw.to_string()))?;
    if port == 0 {
        return Err(WgConfigError::InvalidEndpoint(raw.to_string()));
    }
    Ok((raw.to_string(), host.to_string(), port))
}
