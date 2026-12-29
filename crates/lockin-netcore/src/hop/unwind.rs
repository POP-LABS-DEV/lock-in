use std::net::SocketAddr;

use crate::error::{Error, Result};
use crate::live::UpstreamRead;

use super::chain::HopChain;
use super::node::HopNode;
use super::packet::unwrap_udp;
use super::types::{HopProtocolType, UnwindDropReason, UnwindResult};

impl HopChain {
    /// Nested reverse traffic decapsulation and unwinding state machine.
    ///
    /// Verifies authenticated session IDs and generation tags across every cascaded layer.
    /// Enforces strict fail-closed security: any broken hop, MAC tamper, or tag mismatch
    /// causes traffic to be dropped immediately.
    pub fn unwind_reverse_traffic(
        &mut self,
        from: SocketAddr,
        datagram: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<UnwindResult> {
        if !self.is_healthy(now_unix_ms) {
            return Ok(UnwindResult::Dropped(UnwindDropReason::HopBroken));
        }
        if self.hops.is_empty() {
            return Ok(UnwindResult::Dropped(UnwindDropReason::IncompleteChain));
        }

        // Layer 0: Entry Hop decapsulation
        let mut inner_payload = match &mut self.hops[0] {
            HopNode::WireGuard(lt) => {
                let read = lt.receive(from, datagram, now_unix_ms, scratch)?;
                match read {
                    UpstreamRead::ToPeer { len, endpoint } => {
                        let buf = scratch.get(..len).ok_or(Error::ShortBuffer)?.to_vec();
                        return Ok(UnwindResult::ControlReply {
                            hop_index: 0,
                            datagram: buf,
                            endpoint,
                        });
                    }
                    UpstreamRead::None => return Ok(UnwindResult::Consumed),
                    UpstreamRead::ToTun { len } => {
                        scratch.get(..len).ok_or(Error::ShortBuffer)?.to_vec()
                    }
                }
            }
            HopNode::OpenVpn(ov) => match ov.decapsulate(datagram) {
                Ok(plain) => plain,
                Err(_) => {
                    return Ok(UnwindResult::Dropped(
                        UnwindDropReason::AuthenticationFailed,
                    ));
                }
            },
            HopNode::Tor(_) | HopNode::Direct(_) => {
                return Ok(UnwindResult::Dropped(UnwindDropReason::HopBroken));
            }
        };

        if self.hops.len() == 1 {
            return Ok(UnwindResult::TunPacket(inner_payload));
        }

        // Unwind through subsequent cascaded hops
        for idx in 1..self.hops.len() {
            let (endpoint, data) = match self.hops[idx - 1].protocol_type() {
                HopProtocolType::WireGuard => {
                    let (endpoint, udp_data) = match unwrap_udp(&inner_payload) {
                        Ok(res) => res,
                        Err(_) => {
                            return Ok(UnwindResult::Dropped(UnwindDropReason::MalformedPacket));
                        }
                    };

                    if let Some(expected) = self.hops[idx].endpoint() {
                        if endpoint != expected {
                            return Ok(UnwindResult::Dropped(UnwindDropReason::EndpointMismatch));
                        }
                    }
                    (endpoint, udp_data)
                }
                HopProtocolType::OpenVpn | HopProtocolType::Tor | HopProtocolType::Direct => {
                    let ep = self.hops[idx]
                        .endpoint()
                        .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 0)));
                    (ep, inner_payload)
                }
            };

            match &mut self.hops[idx] {
                HopNode::WireGuard(lt) => {
                    let read = lt.receive(endpoint, &data, now_unix_ms, scratch)?;
                    match read {
                        UpstreamRead::ToPeer { len, endpoint } => {
                            let buf = scratch.get(..len).ok_or(Error::ShortBuffer)?.to_vec();
                            return Ok(UnwindResult::ControlReply {
                                hop_index: idx,
                                datagram: buf,
                                endpoint,
                            });
                        }
                        UpstreamRead::None => return Ok(UnwindResult::Consumed),
                        UpstreamRead::ToTun { len } => {
                            inner_payload = scratch.get(..len).ok_or(Error::ShortBuffer)?.to_vec();
                        }
                    }
                }
                HopNode::OpenVpn(ov) => {
                    if ov.session.session_id != self.session_id {
                        return Ok(UnwindResult::Dropped(UnwindDropReason::InvalidSessionId));
                    }
                    if ov.session.state_machine.generation() != self.generation_tag {
                        return Ok(UnwindResult::Dropped(UnwindDropReason::GenerationMismatch));
                    }
                    match ov.decapsulate(&data) {
                        Ok(bytes) => inner_payload = bytes,
                        Err(_) => {
                            return Ok(UnwindResult::Dropped(
                                UnwindDropReason::AuthenticationFailed,
                            ));
                        }
                    }
                }
                HopNode::Tor(t) => {
                    if t.session_id != self.session_id {
                        return Ok(UnwindResult::Dropped(UnwindDropReason::InvalidSessionId));
                    }
                    if t.generation != self.generation_tag {
                        return Ok(UnwindResult::Dropped(UnwindDropReason::GenerationMismatch));
                    }
                    match t.decapsulate(&data) {
                        Ok(bytes) => inner_payload = bytes,
                        Err(_) => {
                            return Ok(UnwindResult::Dropped(
                                UnwindDropReason::AuthenticationFailed,
                            ));
                        }
                    }
                }
                HopNode::Direct(d) => match d.decapsulate(&data) {
                    Ok(bytes) => inner_payload = bytes,
                    Err(_) => {
                        return Ok(UnwindResult::Dropped(
                            UnwindDropReason::AuthenticationFailed,
                        ));
                    }
                },
            }
        }

        Ok(UnwindResult::TunPacket(inner_payload))
    }

    pub fn receive(
        &mut self,
        index: usize,
        from: SocketAddr,
        datagram: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<UpstreamRead> {
        let waiting = self.guard_waiting();
        let read = {
            let hop = self.hops.get_mut(index).ok_or(Error::UnknownTunnel)?;
            match hop {
                HopNode::WireGuard(lt) => lt.receive(from, datagram, now_unix_ms, scratch)?,
                HopNode::OpenVpn(ovpn) if waiting => match ovpn.decapsulate(datagram) {
                    Ok(bytes) => {
                        if scratch.len() < bytes.len() {
                            return Err(Error::ShortBuffer);
                        }
                        scratch[..bytes.len()].copy_from_slice(&bytes);
                        UpstreamRead::ToTun { len: bytes.len() }
                    }
                    Err(_) => UpstreamRead::None,
                },
                _ => UpstreamRead::None,
            }
        };
        if waiting {
            if let UpstreamRead::ToTun { len } = read {
                let frame = scratch.get(..len).unwrap_or(&[]).to_vec();
                self.deliver_guard_frame(&frame);
                return Ok(UpstreamRead::None);
            }
        }
        Ok(read)
    }
}
