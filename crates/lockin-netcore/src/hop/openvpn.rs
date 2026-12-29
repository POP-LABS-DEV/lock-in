use std::net::SocketAddr;

use crate::error::{Error, Result};

/// An active OpenVPN hop in a cascaded chain.
pub struct OpenVpnHop {
    pub id: String,
    pub session: crate::openvpn::OpenVpnSession,
    pub remote_endpoint: SocketAddr,
    pub tcp: bool,
    pub is_broken: bool,
}

impl OpenVpnHop {
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        session: crate::openvpn::OpenVpnSession,
        remote_endpoint: SocketAddr,
        tcp: bool,
    ) -> Self {
        Self {
            id: id.into(),
            session,
            remote_endpoint,
            tcp,
            is_broken: false,
        }
    }

    pub fn encapsulate(&mut self, payload: &[u8]) -> Result<Vec<u8>> {
        if self.is_broken {
            return Err(Error::NoEndpoint);
        }
        self.session
            .encapsulate(payload)
            .map_err(|_| Error::BadPacket)
    }

    pub fn decapsulate(&mut self, carrier_bytes: &[u8]) -> Result<Vec<u8>> {
        if self.is_broken {
            return Err(Error::NoEndpoint);
        }
        let packets = self
            .session
            .decapsulate(carrier_bytes)
            .map_err(|_| Error::BadPacket)?;
        for pkt in packets {
            if let crate::openvpn::DecapsulatedPacket::IpPacket(bytes) = pkt {
                return Ok(bytes);
            }
        }
        Err(Error::BadPacket)
    }

    pub fn set_data_crypto(&mut self, crypto: crate::openvpn::DataChannelCrypto) {
        self.session.set_data_crypto(crypto);
    }

    #[must_use]
    pub fn is_ready(&self) -> bool {
        !self.is_broken && self.session.data_crypto.is_some()
    }
}
