use crate::error::{Error, Result};
use crate::live::{PollSend, Seal};

use super::node::HopNode;
use super::packet::{tcp_payload, tcp_segment, wrap_udp};
use super::tor::TorHop;
use super::types::HopProtocolType;

/// A complete cascaded multi-hop chain with authenticated session and generation pinning.
pub struct HopChain {
    pub(crate) hops: Vec<HopNode>,
    pub generation_tag: u64,
    pub session_id: [u8; 8],
    pub is_verified: bool,
    pub is_broken: bool,
}

impl HopChain {
    #[must_use]
    pub(crate) fn new(hops: Vec<HopNode>, generation_tag: u64, session_id: [u8; 8]) -> Self {
        Self {
            hops,
            generation_tag,
            session_id,
            is_verified: false,
            is_broken: false,
        }
    }

    #[must_use]
    pub fn hop_ids(&self) -> Vec<String> {
        self.hops.iter().map(|h| h.id().to_owned()).collect()
    }

    #[must_use]
    pub fn is_healthy(&self, now_unix_ms: i64) -> bool {
        if self.is_broken || self.hops.is_empty() {
            return false;
        }
        for hop in &self.hops {
            if hop.is_broken(now_unix_ms) {
                return false;
            }
        }
        true
    }

    #[must_use]
    pub fn is_ready(&self, now_unix_ms: i64) -> bool {
        if !self.is_healthy(now_unix_ms) {
            return false;
        }
        for hop in &self.hops {
            if !hop.is_ready(now_unix_ms) {
                return false;
            }
        }
        true
    }

    pub fn mark_hop_broken(&mut self, index: usize) {
        if let Some(hop) = self.hops.get_mut(index) {
            hop.mark_broken();
        }
        self.is_broken = true;
    }

    /// Outbound encapsulation: seals from innermost (exit) hop outwards to entry hop.
    ///
    /// Enforces strict fail-closed security: if any hop is broken or not ready,
    /// traffic drops immediately without leaking through a shortened chain.
    pub(crate) fn seal(
        &mut self,
        packet: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
        side: &mut Vec<u8>,
    ) -> Result<Seal> {
        if !self.is_ready(now_unix_ms) {
            return Ok(Seal::NotReady);
        }
        let Some(last) = self.hops.len().checked_sub(1) else {
            return Err(Error::NoEndpoint);
        };

        if last == 0 {
            return match &mut self.hops[0] {
                HopNode::WireGuard(lt) => lt.encapsulate(packet, now_unix_ms, scratch),
                HopNode::OpenVpn(ov) => {
                    let enc = ov.encapsulate(packet)?;
                    if scratch.len() < enc.len() {
                        return Err(Error::ShortBuffer);
                    }
                    scratch[..enc.len()].copy_from_slice(&enc);
                    Ok(Seal::Data {
                        len: enc.len(),
                        endpoint: ov.remote_endpoint,
                    })
                }
                HopNode::Tor(t) => {
                    t.encapsulate(packet)?;
                    Err(Error::TorUnavailable)
                }
                HopNode::Direct(d) => {
                    d.encapsulate(packet)?;
                    Err(Error::NoEndpoint)
                }
            };
        }

        // 1. Seal innermost (Exit) hop
        let mut current_bytes = match &mut self.hops[last] {
            HopNode::WireGuard(lt) => {
                let sealed = lt.encapsulate(packet, now_unix_ms, scratch)?;
                let Seal::Data { len, endpoint: _ } = sealed else {
                    return Ok(Seal::NotReady);
                };
                scratch.get(..len).ok_or(Error::ShortBuffer)?.to_vec()
            }
            HopNode::OpenVpn(ov) => ov.encapsulate(packet)?,
            // Fail closed: Tor/Direct encapsulate never identity-copies.
            HopNode::Tor(t) => t.encapsulate(packet)?,
            HopNode::Direct(d) => d.encapsulate(packet)?,
        };
        let mut current_endpoint = self.hops[last].endpoint().ok_or(Error::NoEndpoint)?;

        // 2. Cascade backwards through intermediate hops towards Hop 0
        for index in (0..last).rev() {
            let to_encapsulate = match self.hops[index + 1].protocol_type() {
                HopProtocolType::Direct | HopProtocolType::Tor => current_bytes,
                HopProtocolType::WireGuard | HopProtocolType::OpenVpn => {
                    side.clear();
                    side.extend_from_slice(&current_bytes);
                    wrap_udp(current_endpoint, side)?
                }
            };

            if index == 0 {
                // Outermost (Entry) hop writes directly into scratch
                return match &mut self.hops[0] {
                    HopNode::WireGuard(lt) => lt.encapsulate(&to_encapsulate, now_unix_ms, scratch),
                    HopNode::OpenVpn(ov) => {
                        let enc = ov.encapsulate(&to_encapsulate)?;
                        if scratch.len() < enc.len() {
                            return Err(Error::ShortBuffer);
                        }
                        scratch[..enc.len()].copy_from_slice(&enc);
                        Ok(Seal::Data {
                            len: enc.len(),
                            endpoint: ov.remote_endpoint,
                        })
                    }
                    HopNode::Tor(_) | HopNode::Direct(_) => Err(Error::NoEndpoint),
                };
            }

            // Intermediate hop
            match &mut self.hops[index] {
                HopNode::WireGuard(lt) => {
                    let sealed = lt.encapsulate(&to_encapsulate, now_unix_ms, scratch)?;
                    let Seal::Data { len, endpoint } = sealed else {
                        return Ok(Seal::NotReady);
                    };
                    current_bytes = scratch.get(..len).ok_or(Error::ShortBuffer)?.to_vec();
                    current_endpoint = endpoint;
                }
                HopNode::OpenVpn(ov) => {
                    current_bytes = ov.encapsulate(&to_encapsulate)?;
                    current_endpoint = ov.remote_endpoint;
                }
                HopNode::Tor(t) => {
                    current_bytes = t.encapsulate(&to_encapsulate)?;
                }
                HopNode::Direct(d) => {
                    current_bytes = d.encapsulate(&to_encapsulate)?;
                }
            }
        }

        Err(Error::NoEndpoint)
    }

    pub fn poll(&mut self, index: usize, now_unix_ms: i64, scratch: &mut [u8]) -> Result<PollSend> {
        let hop = self.hops.get_mut(index).ok_or(Error::UnknownTunnel)?;
        match hop {
            HopNode::WireGuard(lt) => lt.poll(now_unix_ms, scratch),
            _ => Ok(PollSend::Idle),
        }
    }

    /// Drive the outer Tor guard through the inner hops.
    ///
    /// While an inner hop is still handshaking, this returns that hop's next
    /// datagram. Once every inner WireGuard or OpenVPN hop is ready, the guard
    /// task's outbound segment is encapsulated by those hops. A dropped inner
    /// hop tears the guard down and does not send on the clearnet.
    pub(crate) fn poll_guard(&mut self, now_unix_ms: i64, scratch: &mut [u8]) -> Result<PollSend> {
        if self.tor_over_tor() {
            return self.feed_outer_guard_to_inner();
        }
        if !self.tor_outer() {
            return Ok(PollSend::Idle);
        }
        let inners_ready = self
            .hops
            .iter()
            .skip(1)
            .all(|hop| hop.is_ready(now_unix_ms));
        if !inners_ready {
            let armed = self
                .hops
                .first()
                .and_then(HopNode::as_tor)
                .is_some_and(TorHop::inner_ready);
            if armed {
                if let Some(tor) = self.hops.first_mut().and_then(HopNode::as_tor_mut) {
                    tor.teardown();
                }
            }
            let pending = self
                .hops
                .iter()
                .skip(1)
                .position(|hop| !hop.is_ready(now_unix_ms));
            if let Some(offset) = pending {
                return self.poll(offset.saturating_add(1), now_unix_ms, scratch);
            }
            return Ok(PollSend::Idle);
        }
        if let Some(tor) = self.hops.first_mut().and_then(HopNode::as_tor_mut) {
            tor.set_inner_ready(true);
        }
        let segment = self
            .hops
            .first_mut()
            .and_then(HopNode::as_tor_mut)
            .and_then(TorHop::take_guard_segment);
        let Some(segment) = segment else {
            return Ok(PollSend::Idle);
        };
        match self.encapsulate_guard(&segment, now_unix_ms, scratch) {
            Ok(PollSend::Idle) => {
                self.requeue_guard(segment);
                Ok(PollSend::Idle)
            }
            Ok(sent) => Ok(sent),
            Err(error) => {
                self.requeue_guard(segment);
                Err(error)
            }
        }
    }

    pub(crate) fn tor_outer(&self) -> bool {
        matches!(self.hops.first(), Some(HopNode::Tor(_)))
    }

    pub(crate) fn tor_over_tor(&self) -> bool {
        self.hops.len() == 2
            && matches!(self.hops.first(), Some(HopNode::Tor(_)))
            && matches!(self.hops.get(1), Some(HopNode::Tor(_)))
    }

    pub(crate) fn vpn_over_tor(&self) -> bool {
        self.hops.len() == 2
            && matches!(self.hops.first(), Some(HopNode::OpenVpn(_)))
            && matches!(self.hops.get(1), Some(HopNode::Tor(_)))
    }

    pub(crate) fn outer_tor_ready(&self) -> bool {
        self.hops
            .first()
            .and_then(HopNode::as_tor)
            .is_some_and(|tor| tor.is_ready)
    }

    /// User TCP stays on the outer circuit. Guard records are a different queue.
    pub(crate) fn queue_user(&mut self, payload: &[u8]) -> Result<()> {
        self.hops
            .first_mut()
            .and_then(HopNode::as_tor_mut)
            .ok_or(Error::TorUnavailable)?
            .write_user(payload)
    }

    pub(crate) fn encapsulate_user(
        &mut self,
        payload: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PollSend> {
        self.queue_user(payload)?;
        let segment = self
            .hops
            .first_mut()
            .and_then(HopNode::as_tor_mut)
            .and_then(TorHop::take_user_segment);
        let Some(segment) = segment else {
            return Ok(PollSend::Idle);
        };
        self.encapsulate_guard(&segment, now_unix_ms, scratch)
    }

    fn feed_outer_guard_to_inner(&mut self) -> Result<PollSend> {
        if let Some(tor) = self.hops.first_mut().and_then(HopNode::as_tor_mut) {
            tor.set_inner_ready(true);
        }
        let segment = self
            .hops
            .first_mut()
            .and_then(HopNode::as_tor_mut)
            .and_then(TorHop::take_guard_segment);
        if let Some(segment) = segment
            && let Some(inner) = self.hops.get_mut(1).and_then(HopNode::as_tor_mut)
        {
            inner.accept_carried(&segment);
        }
        Ok(PollSend::Idle)
    }

    pub(crate) fn poll_openvpn_through_tor(&mut self) -> Result<PollSend> {
        let HopNode::OpenVpn(ovpn) = &mut self.hops[0] else {
            return Ok(PollSend::Idle);
        };
        if !ovpn.tcp {
            return Err(Error::UdpOverTor);
        }
        let remote = ovpn.remote_endpoint;
        let bytes = match ovpn.encapsulate(b"carrier") {
            Ok(bytes) => bytes,
            Err(_) => return Ok(PollSend::Idle),
        };
        if let Some(tor) = self.hops.get_mut(1).and_then(HopNode::as_tor_mut) {
            tor.accept_dial(remote, &bytes);
        }
        Ok(PollSend::Idle)
    }

    pub(in crate::hop) fn guard_waiting(&self) -> bool {
        self.hops
            .first()
            .and_then(HopNode::as_tor)
            .is_some_and(|tor| !tor.is_ready && !tor.is_broken)
    }

    fn requeue_guard(&mut self, bytes: Vec<u8>) {
        if let Some(tor) = self.hops.first_mut().and_then(HopNode::as_tor_mut) {
            tor.requeue_guard_segment(bytes);
        }
    }

    /// Encapsulate one guard TCP segment with every hop after the outer Tor hop.
    /// The last of those hops is the datagram that leaves toward the peer.
    fn encapsulate_guard(
        &mut self,
        segment: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PollSend> {
        let mut payload = tcp_segment(segment);
        let mut endpoint = None;
        let last = self.hops.len().saturating_sub(1);
        for index in 1..=last {
            match &mut self.hops[index] {
                HopNode::WireGuard(tunnel) => {
                    match tunnel.encapsulate(&payload, now_unix_ms, scratch)? {
                        Seal::Data {
                            len,
                            endpoint: peer,
                        } => {
                            payload = scratch[..len].to_vec();
                            endpoint = Some(peer);
                        }
                        Seal::NotReady | Seal::NoRoute => return Ok(PollSend::Idle),
                    }
                }
                HopNode::OpenVpn(ovpn) => {
                    payload = ovpn.encapsulate(&payload)?;
                    endpoint = Some(ovpn.remote_endpoint);
                }
                HopNode::Tor(_) | HopNode::Direct(_) => return Err(Error::TorUnavailable),
            }
        }
        if let Some(endpoint) = endpoint {
            if scratch.len() < payload.len() {
                return Err(Error::ShortBuffer);
            }
            scratch[..payload.len()].copy_from_slice(&payload);
            return Ok(PollSend::Datagram {
                len: payload.len(),
                endpoint,
            });
        }
        Ok(PollSend::Idle)
    }

    pub(in crate::hop) fn deliver_guard_frame(&mut self, frame: &[u8]) {
        let Some(payload) = tcp_payload(frame) else {
            return;
        };
        let payload = payload.to_vec();
        if let Some(tor) = self.hops.first_mut().and_then(HopNode::as_tor_mut) {
            tor.deliver_guard_bytes(&payload);
        }
    }
}
