use std::net::SocketAddr;

use crate::error::{Error, Result};
use crate::live::{LiveTunnel, PollSend, Seal, UpstreamRead};
use crate::session::Session;

use super::chain::HopChain;
use super::node::HopNode;
use super::packet::seal;
use super::types::UnwindResult;

impl Session {
    /// `ids` is outer hop first. Empty clears the hop chain and uses the active tunnel.
    ///
    /// # Errors
    ///
    /// [`Error::BadConfig`] for an empty id, a repeated id, or a tunnel with no config.
    /// [`Error::TorUnavailable`] when Tor is alone, is not the outer hop, or appears twice.
    /// [`Error::UnknownTunnel`] when an id was not imported.
    /// [`Error::BadSignature`] when the stored signature does not verify.
    pub fn set_hops(&mut self, ids: &[&str], now_unix_ms: i64) -> Result<()> {
        if ids.is_empty() {
            self.hop_ids.clear();
            self.hop_live.clear();
            self.active_chain = None;
            self.staged_chain = None;
            self.policy_changed();
            return Ok(());
        }
        let chain = self.build_hop_chain(ids, now_unix_ms)?;
        self.hop_ids = chain.hop_ids();
        self.hop_live.clear();
        self.active_chain = Some(chain);
        self.staged_chain = None;
        self.policy_changed();
        Ok(())
    }

    /// Stages a newly requested hop chain for Make-Before-Break transition.
    ///
    /// Leaves the currently active chain in place while the staged chain establishes.
    ///
    /// # Errors
    ///
    /// [`Error::BadConfig`] for invalid or duplicate IDs.
    /// [`Error::UnknownTunnel`] if an ID was not imported.
    pub fn stage_hops(&mut self, ids: &[&str], now_unix_ms: i64) -> Result<()> {
        let chain = self.build_hop_chain(ids, now_unix_ms)?;
        self.staged_chain = Some(chain);
        Ok(())
    }

    #[must_use]
    pub fn staged_hop_ids(&self) -> Option<Vec<String>> {
        self.staged_chain.as_ref().map(HopChain::hop_ids)
    }

    #[must_use]
    pub fn is_staged_ready(&self, now_unix_ms: i64) -> bool {
        self.staged_chain
            .as_ref()
            .is_some_and(|c| c.is_ready(now_unix_ms))
    }

    /// Verifies end-to-end readiness of the staged hop chain.
    pub fn verify_staged_chain(&mut self, now_unix_ms: i64) -> bool {
        if let Some(chain) = &mut self.staged_chain {
            if chain.is_ready(now_unix_ms) {
                chain.is_verified = true;
                return true;
            }
        }
        false
    }

    /// Atomically commits the staged hop chain, replacing the active chain.
    ///
    /// # Errors
    ///
    /// Returns [`Error::BadConfig`] if no staged chain exists or if it has not been verified.
    pub fn commit_staged_hops(&mut self) -> Result<()> {
        if !self.staged_chain.as_ref().is_some_and(|c| c.is_verified) {
            return Err(Error::BadConfig);
        }
        let chain = self.staged_chain.take().unwrap();
        self.hop_ids = chain.hop_ids();
        self.hop_live.clear();
        self.active_chain = Some(chain);
        self.policy_changed();
        Ok(())
    }

    /// Aborts and discards the staged hop chain without affecting the active chain.
    pub fn abort_staged_hops(&mut self) {
        self.staged_chain = None;
    }

    /// Marks a hop in the active chain as broken, triggering immediate strict fail-closed drop.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NoEndpoint`] if no active hop chain exists.
    pub fn break_hop(&mut self, index: usize) -> Result<()> {
        let chain = self.active_chain.as_mut().ok_or(Error::NoEndpoint)?;
        chain.mark_hop_broken(index);
        self.policy_changed();
        Ok(())
    }

    /// Configures OpenVPN data crypto for a hop in the active chain.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownTunnel`] if index is out of bounds or not an OpenVPN hop.
    pub fn set_hop_openvpn_crypto(
        &mut self,
        index: usize,
        crypto: crate::openvpn::DataChannelCrypto,
    ) -> Result<()> {
        let chain = self.active_chain.as_mut().ok_or(Error::NoEndpoint)?;
        let hop = chain.hops.get_mut(index).ok_or(Error::UnknownTunnel)?;
        if let HopNode::OpenVpn(ov) = hop {
            ov.set_data_crypto(crypto);
            Ok(())
        } else {
            Err(Error::UnknownTunnel)
        }
    }

    /// Configures OpenVPN data crypto for a hop in the staged chain.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownTunnel`] if index is out of bounds or not an OpenVPN hop.
    pub fn set_staged_hop_openvpn_crypto(
        &mut self,
        index: usize,
        crypto: crate::openvpn::DataChannelCrypto,
    ) -> Result<()> {
        let chain = self.staged_chain.as_mut().ok_or(Error::NoEndpoint)?;
        let hop = chain.hops.get_mut(index).ok_or(Error::UnknownTunnel)?;
        if let HopNode::OpenVpn(ov) = hop {
            ov.set_data_crypto(crypto);
            Ok(())
        } else {
            Err(Error::UnknownTunnel)
        }
    }

    /// Marks a Tor hop in the active chain ready.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownTunnel`] if not a Tor hop.
    pub fn set_hop_tor_ready(&mut self, index: usize, ready: bool) -> Result<()> {
        let chain = self.active_chain.as_mut().ok_or(Error::NoEndpoint)?;
        let hop = chain.hops.get_mut(index).ok_or(Error::UnknownTunnel)?;
        if let HopNode::Tor(t) = hop {
            t.set_ready(ready);
            Ok(())
        } else {
            Err(Error::UnknownTunnel)
        }
    }

    /// Marks a Tor hop in the staged chain ready.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownTunnel`] if not a Tor hop.
    pub fn set_staged_hop_tor_ready(&mut self, index: usize, ready: bool) -> Result<()> {
        let chain = self.staged_chain.as_mut().ok_or(Error::NoEndpoint)?;
        let hop = chain.hops.get_mut(index).ok_or(Error::UnknownTunnel)?;
        if let HopNode::Tor(t) = hop {
            t.set_ready(ready);
            Ok(())
        } else {
            Err(Error::UnknownTunnel)
        }
    }

    #[must_use]
    pub fn hop_ids(&self) -> &[String] {
        &self.hop_ids
    }

    #[must_use]
    pub fn hop_active_index(&self, index: usize) -> Option<usize> {
        if let Some(chain) = &self.active_chain {
            if let Some(HopNode::WireGuard(lt)) = chain.hops.get(index) {
                return Some(lt.active_index());
            }
        }
        self.hop_live.get(index).map(LiveTunnel::active_index)
    }

    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when `index` is outside the hop list.
    /// [`Error::ShortBuffer`] and [`Error::NoEndpoint`] from that hop.
    pub fn poll_hop(
        &mut self,
        index: usize,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PollSend> {
        if let Some(chain) = &mut self.active_chain {
            return chain.poll(index, now_unix_ms, scratch);
        }
        self.hop_live
            .get_mut(index)
            .ok_or(Error::UnknownTunnel)?
            .poll(now_unix_ms, scratch)
    }

    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when `index` is outside the hop list.
    /// [`Error::ShortBuffer`] from that hop.
    pub fn receive_hop(
        &mut self,
        index: usize,
        from: SocketAddr,
        datagram: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<UpstreamRead> {
        if let Some(chain) = &mut self.active_chain {
            return chain.receive(index, from, datagram, now_unix_ms, scratch);
        }
        self.hop_live
            .get_mut(index)
            .ok_or(Error::UnknownTunnel)?
            .receive(from, datagram, now_unix_ms, scratch)
    }

    /// Polls a handshake datagram from a hop in the staged chain.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when no staged chain exists or `index` is out of bounds.
    pub fn poll_staged_hop(
        &mut self,
        index: usize,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<PollSend> {
        self.staged_chain
            .as_mut()
            .ok_or(Error::UnknownTunnel)?
            .poll(index, now_unix_ms, scratch)
    }

    /// Delivers a handshake response to a hop in the staged chain.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when no staged chain exists or `index` is out of bounds.
    pub fn receive_staged_hop(
        &mut self,
        index: usize,
        from: SocketAddr,
        datagram: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<UpstreamRead> {
        self.staged_chain
            .as_mut()
            .ok_or(Error::UnknownTunnel)?
            .receive(index, from, datagram, now_unix_ms, scratch)
    }

    /// Unwinds incoming reverse traffic through the active cascaded hop chain.
    ///
    /// # Errors
    ///
    /// Returns error if no active chain exists or underlying decapsulation fails.
    pub fn unwind_hop_traffic(
        &mut self,
        from: SocketAddr,
        datagram: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<UnwindResult> {
        let chain = self.active_chain.as_mut().ok_or(Error::NoEndpoint)?;
        chain.unwind_reverse_traffic(from, datagram, now_unix_ms, scratch)
    }

    pub(crate) fn seal_tunneled(
        &mut self,
        packet: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<Seal> {
        if let Some(chain) = &mut self.active_chain {
            let mut side = std::mem::take(&mut self.hop_side);
            let res = chain.seal(packet, now_unix_ms, scratch, &mut side);
            self.hop_side = side;
            return res;
        }

        // Single-hop OpenVPN (not in a hop chain)
        if self.openvpn_active_id.is_some() {
            if let Some(openvpn) = self.openvpn.as_mut() {
                if let Some(session) = openvpn.session_mut() {
                    let encapsulated = session.encapsulate(packet).map_err(|_| Error::BadPacket)?;
                    if scratch.len() < encapsulated.len() {
                        return Err(Error::ShortBuffer);
                    }
                    scratch[..encapsulated.len()].copy_from_slice(&encapsulated);
                    let endpoint = openvpn.remote_endpoint().ok_or(Error::NoEndpoint)?;
                    return Ok(Seal::Data {
                        len: encapsulated.len(),
                        endpoint,
                    });
                }
            }
            return Err(Error::NoEndpoint);
        }

        if self.hop_live.is_empty() {
            return self.live.as_mut().ok_or(Error::NoEndpoint)?.encapsulate(
                packet,
                now_unix_ms,
                scratch,
            );
        }
        let mut side = std::mem::take(&mut self.hop_side);
        let result = seal(&mut self.hop_live, packet, now_unix_ms, scratch, &mut side);
        self.hop_side = side;
        result
    }
}
