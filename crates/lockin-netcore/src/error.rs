use crate::openvpn::OpenVpnError;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("device public key must be 32 bytes")]
    BadDeviceKey,
    #[error("tunnel signature did not verify")]
    BadSignature,
    #[error("upstream change needs a grant")]
    MissingGrant,
    #[error("upstream grant does not match this tunnel")]
    GrantMismatch,
    #[error("upstream grant is outside its window")]
    GrantWindow,
    #[error("unknown tunnel")]
    UnknownTunnel,
    #[error("tunnel id is already imported")]
    DuplicateTunnel,
    #[error("wireguard config was rejected")]
    BadConfig,
    #[error("packet could not be read")]
    BadPacket,
    #[error("dns message could not be read")]
    BadDns,
    #[error("scratch buffer is too small")]
    ShortBuffer,
    #[error("peer has no endpoint")]
    NoEndpoint,
    /// Tor upstream is not Ready (bootstrapping, failed, missing, or pluggable transport).
    #[error("tor upstream is unavailable")]
    TorUnavailable,
    /// `WireGuard` and `OpenVPN` UDP speak UDP. Arti only carries TCP.
    #[error("udp over tor is unavailable")]
    UdpOverTor,
    /// `OpenVPN` error.
    #[error("openvpn: {0}")]
    OpenVpn(#[from] OpenVpnError),
}
