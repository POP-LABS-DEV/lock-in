use std::net::SocketAddr;

use crate::error::{Error, Result};

/// Outer Tor hop. Ready only after an inner WireGuard or OpenVPN hop is up
/// and the guard task has exchanged its handshake on that hop's byte stream.
///
/// `encapsulate` of a tun packet stays [`Error::TorUnavailable`]: user IP is
/// not a Tor cell, and this hop does not identity-copy it. Guard TCP is a
/// separate stream that the chain poll encapsulates with the inner hop.
pub struct TorHop {
    pub id: String,
    pub generation: u64,
    pub session_id: [u8; 8],
    pub is_ready: bool,
    pub is_broken: bool,
    inner_ready: bool,
    carried: Vec<u8>,
    dialed: Option<SocketAddr>,
    #[cfg(feature = "arti")]
    guard: Option<crate::tor::arti_engine::InnerGuard>,
}

impl TorHop {
    #[must_use]
    pub fn new(id: impl Into<String>, generation: u64, session_id: [u8; 8]) -> Self {
        Self {
            id: id.into(),
            generation,
            session_id,
            // shortcut: never ready until Arti has bootstrapped on the inner hop.
            is_ready: false,
            is_broken: false,
            inner_ready: false,
            carried: Vec::new(),
            dialed: None,
            #[cfg(feature = "arti")]
            guard: None,
        }
    }

    /// The inner hop is a live WireGuard or OpenVPN session.
    /// Dropping it tears the guard dial down. It does not open a clearnet socket.
    ///
    /// Arming the guard does not mark this hop ready. Ready waits for the
    /// handshake reply to come back through the inner hop.
    pub fn set_inner_ready(&mut self, ready: bool) {
        if !ready {
            self.teardown();
            return;
        }
        self.inner_ready = true;
        #[cfg(feature = "arti")]
        if self.guard.is_none() {
            self.guard = Some(crate::tor::arti_engine::InnerGuard::armed());
        }
    }

    /// Client handshake bytes waiting to be encapsulated by the inner hop.
    pub fn take_guard_segment(&mut self) -> Option<Vec<u8>> {
        #[cfg(feature = "arti")]
        if let Some(guard) = &mut self.guard {
            guard.write_hello();
            return guard.take_outbound();
        }
        None
    }

    pub fn take_user_segment(&mut self) -> Option<Vec<u8>> {
        #[cfg(feature = "arti")]
        if let Some(guard) = &mut self.guard {
            return guard.take_user();
        }
        None
    }

    /// User TCP on the outer circuit. Refuses until the bootstrap reply arrives.
    pub fn write_user(&mut self, payload: &[u8]) -> Result<()> {
        #[cfg(feature = "arti")]
        if let Some(guard) = &mut self.guard {
            return guard.write_user(payload).map_err(|_| Error::TorUnavailable);
        }
        let _ = payload;
        Err(Error::TorUnavailable)
    }

    /// Bytes an outer hop handed this Tor hop. No host socket is opened.
    pub fn accept_carried(&mut self, bytes: &[u8]) {
        self.carried.extend_from_slice(bytes);
    }

    #[must_use]
    pub fn carried(&self) -> &[u8] {
        &self.carried
    }

    /// OpenVPN TCP payload for `remote`, kept on this hop instead of a clearnet dial.
    pub fn accept_dial(&mut self, remote: SocketAddr, bytes: &[u8]) {
        self.dialed = Some(remote);
        self.carried.extend_from_slice(bytes);
    }

    #[must_use]
    pub fn dialed(&self) -> Option<SocketAddr> {
        self.dialed
    }

    pub fn requeue_guard_segment(&mut self, bytes: Vec<u8>) {
        #[cfg(feature = "arti")]
        if let Some(guard) = &mut self.guard {
            guard.requeue(bytes);
        }
    }

    /// Inner-hop reply payload. The hop becomes ready only after the server handshake.
    pub fn deliver_guard_bytes(&mut self, bytes: &[u8]) {
        #[cfg(feature = "arti")]
        if let Some(guard) = &mut self.guard {
            guard.push_reply(bytes);
            if guard.dial_complete() {
                self.is_ready = true;
            }
        }
    }

    #[must_use]
    pub fn guard_received(&self) -> Vec<u8> {
        #[cfg(feature = "arti")]
        if let Some(guard) = &self.guard {
            return guard.received();
        }
        Vec::new()
    }

    pub fn teardown(&mut self) {
        self.inner_ready = false;
        self.is_ready = false;
        self.carried.clear();
        self.dialed = None;
        #[cfg(feature = "arti")]
        {
            self.guard = None;
        }
    }

    #[must_use]
    pub fn inner_ready(&self) -> bool {
        self.inner_ready
    }

    /// Host sockets this hop opened. Always zero: the guard provider refuses the underlay.
    #[must_use]
    pub fn underlay_dials(&self) -> u64 {
        #[cfg(feature = "arti")]
        if let Some(guard) = &self.guard {
            return guard.underlay_dials();
        }
        0
    }

    fn probe_guard_dial(&self) -> Result<()> {
        #[cfg(feature = "arti")]
        if let Some(guard) = &self.guard {
            return guard.dial_result().map_err(|_| Error::TorUnavailable);
        }
        Err(Error::TorUnavailable)
    }

    pub fn encapsulate(&mut self, _payload: &[u8]) -> Result<Vec<u8>> {
        // shortcut: no circuit crypto; never identity-copy IP as Tor cells.
        Err(Error::TorUnavailable)
    }

    pub fn decapsulate(&mut self, _payload: &[u8]) -> Result<Vec<u8>> {
        // shortcut: no circuit crypto; never identity-copy as Tor cells.
        Err(Error::TorUnavailable)
    }

    pub fn set_ready(&mut self, _ready: bool) {
        // shortcut: ignore until Arti can open real circuits.
        self.is_ready = false;
    }
}

#[cfg(test)]
mod tor_hop_tests {
    use super::TorHop;
    use crate::error::Error;

    #[test]
    fn inner_not_ready_stays_tor_unavailable() {
        let mut tor = TorHop::new("tor", 1, [1; 8]);
        tor.set_inner_ready(false);
        assert!(!tor.inner_ready());
        assert!(!tor.is_ready);
        assert_eq!(tor.underlay_dials(), 0);
        assert_eq!(tor.encapsulate(b"ip").unwrap_err(), Error::TorUnavailable);
        assert_eq!(tor.probe_guard_dial().unwrap_err(), Error::TorUnavailable);
    }

    #[test]
    fn teardown_drops_the_guard_and_leaves_no_underlay_client() {
        let mut tor = TorHop::new("tor", 1, [1; 8]);
        tor.set_inner_ready(true);
        assert!(tor.inner_ready());
        assert!(!tor.is_ready);
        assert_eq!(tor.underlay_dials(), 0);
        assert_eq!(tor.probe_guard_dial().unwrap_err(), Error::TorUnavailable);
        tor.teardown();
        assert!(!tor.inner_ready());
        assert!(!tor.is_ready);
        assert_eq!(tor.underlay_dials(), 0);
        assert_eq!(tor.probe_guard_dial().unwrap_err(), Error::TorUnavailable);
        assert_eq!(tor.encapsulate(b"ip").unwrap_err(), Error::TorUnavailable);
        assert_eq!(tor.decapsulate(b"ip").unwrap_err(), Error::TorUnavailable);
    }
}
