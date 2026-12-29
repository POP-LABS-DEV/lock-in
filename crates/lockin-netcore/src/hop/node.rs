use std::net::SocketAddr;

use crate::live::LiveTunnel;

use super::direct::DirectHop;
use super::openvpn::OpenVpnHop;
use super::tor::TorHop;
use super::types::HopProtocolType;

/// One hop node in a heterogeneous multi-hop chain.
pub(crate) enum HopNode {
    WireGuard(LiveTunnel),
    OpenVpn(OpenVpnHop),
    Tor(TorHop),
    Direct(DirectHop),
}

impl HopNode {
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::WireGuard(lt) => &lt.id,
            Self::OpenVpn(ov) => &ov.id,
            Self::Tor(t) => &t.id,
            Self::Direct(d) => &d.id,
        }
    }

    #[must_use]
    pub fn protocol_type(&self) -> HopProtocolType {
        match self {
            Self::WireGuard(_) => HopProtocolType::WireGuard,
            Self::OpenVpn(_) => HopProtocolType::OpenVpn,
            Self::Tor(_) => HopProtocolType::Tor,
            Self::Direct(_) => HopProtocolType::Direct,
        }
    }

    #[must_use]
    pub fn endpoint(&self) -> Option<SocketAddr> {
        match self {
            Self::WireGuard(lt) => lt.endpoint(),
            Self::OpenVpn(ov) => Some(ov.remote_endpoint),
            // Tor has no SOCKS endpoint until Arti; do not advertise 127.0.0.1:9050.
            Self::Tor(_) => None,
            Self::Direct(_) => None,
        }
    }

    #[must_use]
    pub fn is_ready(&self, now_unix_ms: i64) -> bool {
        match self {
            Self::WireGuard(lt) => lt.handshake_live(now_unix_ms),
            Self::OpenVpn(ov) => ov.is_ready(),
            Self::Tor(t) => !t.is_broken && t.is_ready,
            Self::Direct(d) => !d.is_broken && d.is_ready,
        }
    }

    #[must_use]
    pub fn is_broken(&self, now_unix_ms: i64) -> bool {
        match self {
            Self::WireGuard(lt) => {
                let last = lt.last_handshake();
                last > 0 && now_unix_ms.saturating_sub(last) > crate::live::STALE_MS
            }
            Self::OpenVpn(ov) => ov.is_broken,
            Self::Tor(t) => t.is_broken,
            Self::Direct(d) => d.is_broken,
        }
    }

    pub fn mark_broken(&mut self) {
        match self {
            Self::WireGuard(_) => {}
            Self::OpenVpn(ov) => ov.is_broken = true,
            Self::Tor(t) => t.is_broken = true,
            Self::Direct(d) => d.is_broken = true,
        }
    }

    pub(crate) fn as_wireguard_mut(&mut self) -> Option<&mut LiveTunnel> {
        match self {
            Self::WireGuard(lt) => Some(lt),
            _ => None,
        }
    }

    pub fn as_openvpn_mut(&mut self) -> Option<&mut OpenVpnHop> {
        match self {
            Self::OpenVpn(ov) => Some(ov),
            _ => None,
        }
    }

    pub fn as_tor(&self) -> Option<&TorHop> {
        match self {
            Self::Tor(hop) => Some(hop),
            _ => None,
        }
    }

    pub fn as_tor_mut(&mut self) -> Option<&mut TorHop> {
        match self {
            Self::Tor(hop) => Some(hop),
            _ => None,
        }
    }

    pub fn as_direct_mut(&mut self) -> Option<&mut DirectHop> {
        match self {
            Self::Direct(d) => Some(d),
            _ => None,
        }
    }
}
