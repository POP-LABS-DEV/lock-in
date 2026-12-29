use std::collections::HashSet;
use std::net::{SocketAddr, ToSocketAddrs};

use ring::rand::{SecureRandom, SystemRandom};

use crate::canonical::verify_config;
use crate::error::{Error, Result};
use crate::live::LiveTunnel;
use crate::session::Session;

use super::chain::HopChain;
use super::direct::DirectHop;
use super::node::HopNode;
use super::openvpn::OpenVpnHop;
use super::tor::TorHop;

impl Session {
    pub(in crate::hop) fn build_hop_chain(
        &mut self,
        ids: &[&str],
        now_unix_ms: i64,
    ) -> Result<HopChain> {
        let mut seen = HashSet::new();
        let mut nodes = Vec::with_capacity(ids.len());
        let mut index = self.next_index;

        let mut session_bytes = [0u8; 8];
        let _ = SystemRandom::new().fill(&mut session_bytes);
        if session_bytes == [0; 8] {
            session_bytes = [0x5A; 8];
        }
        let generation_tag = if self.policy_gen == 0 {
            1
        } else {
            self.policy_gen
        };

        for id in ids {
            if id.is_empty() || !seen.insert(*id) {
                return Err(Error::BadConfig);
            }

            if *id == "direct" || id.starts_with("direct-") {
                nodes.push(HopNode::Direct(DirectHop::new(*id)));
                continue;
            }

            let stored = self.tunnels.get(*id).ok_or(Error::UnknownTunnel)?;
            if let Some(wg) = &stored.wireguard {
                if let Some(sig) = &stored.signature {
                    verify_config(&self.device_key, wg, sig)?;
                }
                let (tunnel, next) = LiveTunnel::open(id, wg, now_unix_ms, index)?;
                index = next;
                nodes.push(HopNode::WireGuard(tunnel));
            } else if let Some(ovpn_proto) = &stored.openvpn {
                let parsed = if !ovpn_proto.raw_ovpn.is_empty() {
                    crate::openvpn::config::parse_ovpn(&ovpn_proto.raw_ovpn)
                        .map_err(|_| Error::BadConfig)?
                } else {
                    let proto_str = if ovpn_proto.proto == "tcp" {
                        "proto tcp"
                    } else {
                        "proto udp"
                    };
                    let host = if ovpn_proto.remote_host.is_empty() {
                        "127.0.0.1"
                    } else {
                        &ovpn_proto.remote_host
                    };
                    let port = if ovpn_proto.remote_port == 0 {
                        1194
                    } else {
                        ovpn_proto.remote_port
                    };
                    let synthetic_ovpn = format!(
                        "client\ndev tun\n{}\nremote {} {}\ncipher AES-256-GCM\n",
                        proto_str, host, port
                    );
                    crate::openvpn::config::parse_ovpn(&synthetic_ovpn)
                        .map_err(|_| Error::BadConfig)?
                };

                let remote_addr = parsed
                    .remotes
                    .first()
                    .and_then(|r| {
                        let addr_str = format!("{}:{}", r.host, r.port);
                        addr_str.to_socket_addrs().ok()?.next()
                    })
                    .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 1194)));

                let tcp = matches!(parsed.proto, crate::openvpn::transport::CarrierProto::Tcp);
                let ovpn_session =
                    crate::openvpn::OpenVpnSession::new(parsed, generation_tag, 1, session_bytes);
                nodes.push(HopNode::OpenVpn(OpenVpnHop::new(
                    *id,
                    ovpn_session,
                    remote_addr,
                    tcp,
                )));
            } else if stored.tor.is_some() {
                nodes.push(HopNode::Tor(TorHop::new(
                    *id,
                    generation_tag,
                    session_bytes,
                )));
            } else {
                return Err(Error::BadConfig);
            }
        }

        if let Err(error) = tor_chain_shape(&nodes) {
            return Err(error);
        }

        self.next_index = index;
        Ok(HopChain::new(nodes, generation_tag, session_bytes))
    }
}

/// Tor is the outer hop over WireGuard or OpenVPN, Tor over Tor, or OpenVPN TCP
/// inside Tor. WireGuard and OpenVPN UDP inside Tor are [`Error::UdpOverTor`].
fn tor_chain_shape(nodes: &[HopNode]) -> Result<()> {
    let tor_at: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| matches!(node, HopNode::Tor(_)))
        .map(|(index, _)| index)
        .collect();
    if tor_at.is_empty() {
        return Ok(());
    }
    if nodes.iter().any(|node| matches!(node, HopNode::Direct(_))) {
        return Err(Error::TorUnavailable);
    }
    if tor_at.len() == 2 && tor_at == [0, 1] && nodes.len() == 2 {
        return Ok(());
    }
    if tor_at.len() > 1 {
        return Err(Error::TorUnavailable);
    }
    if tor_at == [0] {
        let inner_vpn = nodes.len() > 1
            && nodes
                .iter()
                .skip(1)
                .all(|node| matches!(node, HopNode::WireGuard(_) | HopNode::OpenVpn(_)));
        return if inner_vpn {
            Ok(())
        } else {
            Err(Error::TorUnavailable)
        };
    }
    if nodes.len() == 2 && tor_at == [1] {
        return match &nodes[0] {
            HopNode::WireGuard(_) => Err(Error::UdpOverTor),
            HopNode::OpenVpn(ovpn) if ovpn.tcp => Ok(()),
            HopNode::OpenVpn(_) => Err(Error::UdpOverTor),
            _ => Err(Error::TorUnavailable),
        };
    }
    Err(Error::TorUnavailable)
}
