use std::net::{IpAddr, SocketAddr};

use boringtun::noise::errors::WireGuardError;
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use lockin_proto::network::v1::WireGuardConfig;

use crate::error::{Error, Result};
use crate::route::{self, Prefix, Route};

pub(crate) const STALE_MS: i64 = 180_000;
const RETRY_MS: i64 = 5_000;
const HANDSHAKE_SPACE: usize = 148;

pub(crate) struct LiveTunnel {
    pub id: String,
    pub dns: Vec<String>,
    pub mtu: u16,
    peers: Vec<LivePeer>,
    routes: Vec<Route>,
    active: usize,
    /// Datagrams already taken from `update_timers` and not yet returned.
    held_timers: Vec<HeldTimer>,
}

struct LivePeer {
    tunn: Tunn,
    configured: String,
    endpoint_host: String,
    endpoint_port: u16,
    endpoint: Option<SocketAddr>,
    pending_endpoint: Option<SocketAddr>,
    allowed: Vec<Prefix>,
    keepalive_secs: u16,
    last_handshake_unix_ms: Option<i64>,
    tx_bytes: u64,
    rx_bytes: u64,
    last_sent_unix_ms: i64,
    last_init_unix_ms: Option<i64>,
    armed_unix_ms: i64,
    force_reinit: bool,
}

impl LivePeer {
    pub(crate) fn endpoint_host(&self) -> &str {
        &self.endpoint_host
    }

    pub(crate) fn endpoint_port(&self) -> u16 {
        self.endpoint_port
    }

    fn is_handshake_live(&self, now_unix_ms: i64) -> bool {
        self.last_handshake_unix_ms
            .is_some_and(|at| now_unix_ms.saturating_sub(at) <= STALE_MS)
    }

    fn accepts_from(&self, from: SocketAddr, kind: Option<u32>, now_unix_ms: i64) -> bool {
        if self.endpoint == Some(from) || self.pending_endpoint == Some(from) {
            return true;
        }
        if self.endpoint.is_none() && self.pending_endpoint.is_none() {
            return true;
        }
        // Once a handshake is live with `self.endpoint`, ignore datagrams from any
        // other IP/port so a sibling server in a round-robin cluster sharing the same
        // keypair cannot hijack the active session or corrupt BoringTun's session keys.
        if self.is_handshake_live(now_unix_ms) {
            return false;
        }
        // Before a handshake is live, allow a Type 2 response or Type 3 cookie reply
        // to our own initiation to roam (e.g. multi-homed server), but reject
        // unsolicited Type 1 initiations from a different IP.
        matches!(kind, Some(2 | 3))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerStats {
    pub index: usize,
    pub active: bool,
    pub last_handshake_unix_ms: i64,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub endpoint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollSend {
    Idle,
    Datagram { len: usize, endpoint: SocketAddr },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamRead {
    None,
    ToPeer { len: usize, endpoint: SocketAddr },
    ToTun { len: usize },
}

pub(crate) enum Seal {
    Data { len: usize, endpoint: SocketAddr },
    NotReady,
    NoRoute,
}

struct HeldTimer {
    bytes: Vec<u8>,
    endpoint: SocketAddr,
    index: usize,
}

impl LiveTunnel {
    pub(crate) fn open(
        id: &str,
        config: &WireGuardConfig,
        now_unix_ms: i64,
        mut index: u32,
    ) -> Result<(Self, u32)> {
        let private = key32(&config.private_key)?;
        if config.peers.is_empty() {
            return Err(Error::BadConfig);
        }
        let mut peers = Vec::with_capacity(config.peers.len());
        let mut routes = Vec::new();
        for peer in &config.peers {
            let public = PublicKey::from(key32(&peer.public_key)?);
            let preshared = preshared(&peer.preshared_key)?;
            let keepalive = keepalive_secs(peer.persistent_keepalive_seconds);
            let tunn = Tunn::new(
                StaticSecret::from(private),
                public,
                preshared,
                (keepalive > 0).then_some(keepalive),
                index,
                None,
            );
            index = index.wrapping_add(1);
            let allowed = route::prefixes(&peer.allowed_ips);
            let peer_index = peers.len();
            for prefix in &allowed {
                routes.push(Route {
                    prefix: *prefix,
                    peer: peer_index,
                });
            }
            let (configured, endpoint) = stored_endpoint(&peer.endpoint);
            let (endpoint_host, endpoint_port) = match split_host_port(&configured) {
                Some((host, port)) => (host.to_owned(), port),
                None => (configured.clone(), 0),
            };
            peers.push(LivePeer {
                tunn,
                configured,
                endpoint_host,
                endpoint_port,
                endpoint,
                pending_endpoint: None,
                allowed,
                keepalive_secs: keepalive,
                last_handshake_unix_ms: None,
                tx_bytes: 0,
                rx_bytes: 0,
                last_sent_unix_ms: now_unix_ms,
                last_init_unix_ms: None,
                armed_unix_ms: now_unix_ms,
                force_reinit: false,
            });
        }
        let effective_mtu = crate::pmtu::calculate_effective_mtu(
            u16::try_from(config.mtu).ok().filter(|&m| m > 0),
            1500,
        );
        let dns = if config.dns.is_empty() {
            vec!["1.1.1.1".to_owned()]
        } else {
            config.dns.clone()
        };
        Ok((
            Self {
                id: id.to_owned(),
                dns,
                mtu: effective_mtu,
                peers,
                routes,
                active: 0,
                held_timers: Vec::new(),
            },
            index,
        ))
    }

    pub(crate) fn active_index(&self) -> usize {
        self.active
    }

    pub(crate) fn handshake_live(&self, now_unix_ms: i64) -> bool {
        self.peers
            .get(self.active)
            .and_then(|peer| peer.last_handshake_unix_ms)
            .is_some_and(|at| now_unix_ms.saturating_sub(at) <= STALE_MS)
    }

    pub(crate) fn last_handshake(&self) -> i64 {
        self.peers
            .get(self.active)
            .and_then(|peer| peer.last_handshake_unix_ms)
            .unwrap_or(0)
    }

    pub(crate) fn endpoint(&self) -> Option<SocketAddr> {
        self.peers
            .get(self.active)
            .and_then(|peer| peer.pending_endpoint.or(peer.endpoint))
    }

    pub(crate) fn stats(&self) -> Vec<PeerStats> {
        self.peers
            .iter()
            .enumerate()
            .map(|(index, peer)| PeerStats {
                index,
                active: index == self.active,
                last_handshake_unix_ms: peer.last_handshake_unix_ms.unwrap_or(0),
                tx_bytes: peer.tx_bytes,
                rx_bytes: peer.rx_bytes,
                endpoint: peer
                    .endpoint
                    .map_or_else(|| peer.configured.clone(), |addr| addr.to_string()),
            })
            .collect()
    }

    pub(crate) fn next_wakeup(&self, now_unix_ms: i64) -> Option<i64> {
        let peer = self.peers.get(self.active)?;
        if !self.handshake_live(now_unix_ms) {
            let retry = match peer.last_init_unix_ms {
                None => now_unix_ms,
                Some(at) => at.saturating_add(RETRY_MS),
            };
            let rotate_at = peer.armed_unix_ms.saturating_add(STALE_MS);
            return Some(retry.min(rotate_at));
        }
        let mut next = peer.last_handshake_unix_ms?.saturating_add(STALE_MS);
        if peer.keepalive_secs > 0 {
            let due = peer
                .last_sent_unix_ms
                .saturating_add(i64::from(peer.keepalive_secs) * 1000);
            next = next.min(due);
        }
        Some(next)
    }

    pub(crate) fn poll(&mut self, now_unix_ms: i64, scratch: &mut [u8]) -> Result<PollSend> {
        self.rotate(now_unix_ms);
        if let Some(sent) = self.timer_packet(now_unix_ms, scratch)? {
            return Ok(sent);
        }
        if self.peers[self.active].force_reinit || !self.handshake_live(now_unix_ms) {
            return self.send_init(now_unix_ms, scratch);
        }
        self.send_keepalive(now_unix_ms, scratch)
    }

    /// Requests an immediate `WireGuard` handshake initiation on the next `poll()`,
    /// e.g. after a mobile Wi-Fi <-> Cellular handover or UDP socket rebind.
    pub(crate) fn force_handshake(&mut self) {
        if let Some(peer) = self.peers.get_mut(self.active) {
            peer.last_init_unix_ms = None;
            peer.force_reinit = true;
        }
    }

    pub(crate) fn encapsulate(
        &mut self,
        packet: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<Seal> {
        let need = packet.len().saturating_add(32).max(HANDSHAKE_SPACE);
        if scratch.len() < need {
            return Err(Error::ShortBuffer);
        }
        let Some(index) = self.peer_for(packet) else {
            return Ok(Seal::NoRoute);
        };
        let endpoint = self
            .peers
            .get(index)
            .and_then(|peer| peer.endpoint)
            .ok_or(Error::NoEndpoint)?;
        let (len, kind) = match self.peers[index].tunn.encapsulate(packet, scratch) {
            TunnResult::WriteToNetwork(buf) => match message_type(buf) {
                Some(kind @ (1 | 4)) => (buf.len(), kind),
                _ => return Ok(Seal::NotReady),
            },
            _ => return Ok(Seal::NotReady),
        };
        let peer = &mut self.peers[index];
        if kind == 4 {
            peer.tx_bytes = peer
                .tx_bytes
                .saturating_add(u64::try_from(packet.len()).unwrap_or(u64::MAX));
        } else if kind == 1 {
            peer.last_init_unix_ms = Some(now_unix_ms);
        }
        peer.last_sent_unix_ms = now_unix_ms;
        Ok(Seal::Data { len, endpoint })
    }

    pub(crate) fn receive(
        &mut self,
        from: SocketAddr,
        datagram: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<UpstreamRead> {
        if scratch.len() < datagram.len().max(HANDSHAKE_SPACE) {
            return Err(Error::ShortBuffer);
        }
        let kind = message_type(datagram);
        let Some((index, read, source)) = self.decrypt(from, kind, now_unix_ms, datagram, scratch)
        else {
            return Ok(UpstreamRead::None);
        };
        if matches!(read, Recv::Tun(_))
            && !source.is_some_and(|ip| route::covers(&self.peers[index].allowed, ip))
        {
            return Ok(UpstreamRead::None);
        }
        let peer = &mut self.peers[index];
        if matches!(kind, Some(1..=3))
            && (peer.pending_endpoint.is_none() || peer.pending_endpoint == Some(from))
        {
            peer.endpoint = Some(from);
            peer.pending_endpoint = None;
        }
        if kind == Some(2) || (kind == Some(1) && matches!(read, Recv::Peer(_))) {
            peer.last_handshake_unix_ms = Some(now_unix_ms);
            peer.armed_unix_ms = now_unix_ms;
            peer.last_sent_unix_ms = now_unix_ms;
            peer.force_reinit = false;
        }
        if kind == Some(3) {
            // Server replied with a WireGuard cookie under load; retry initiation
            // immediately with the cookie on the next poll instead of waiting 5s.
            peer.last_init_unix_ms = None;
            peer.force_reinit = true;
        }
        let endpoint = peer.endpoint.unwrap_or(from);
        if kind == Some(2) && matches!(read, Recv::Peer(_)) {
            // Drain any packets boringtun queued prior to handshake completion.
            let mut queued_buf = [0_u8; 2048];
            for _ in 0..8 {
                match peer.tunn.decapsulate(None, &[], &mut queued_buf) {
                    TunnResult::WriteToNetwork(buf) => {
                        self.held_timers.push(HeldTimer {
                            bytes: buf.to_vec(),
                            endpoint,
                            index,
                        });
                    }
                    _ => break,
                }
            }
        }
        let peer = &mut self.peers[index];
        match read {
            Recv::Tun(len) => {
                peer.rx_bytes = peer
                    .rx_bytes
                    .saturating_add(u64::try_from(len).unwrap_or(u64::MAX));
                Ok(UpstreamRead::ToTun { len })
            }
            Recv::Peer(len) => {
                peer.last_sent_unix_ms = now_unix_ms;
                Ok(UpstreamRead::ToPeer { len, endpoint })
            }
            Recv::None => Ok(UpstreamRead::None),
        }
    }

    fn send_init(&mut self, now_unix_ms: i64, scratch: &mut [u8]) -> Result<PollSend> {
        if scratch.len() < HANDSHAKE_SPACE {
            return Err(Error::ShortBuffer);
        }
        let forced = self.peers[self.active].force_reinit;
        let due = forced
            || match self.peers[self.active].last_init_unix_ms {
                None => true,
                Some(at) => now_unix_ms >= at.saturating_add(RETRY_MS),
            };
        if !due {
            return Ok(PollSend::Idle);
        }
        let endpoint = self.endpoint().ok_or(Error::NoEndpoint)?;
        let force = forced || self.peers[self.active].last_init_unix_ms.is_some();
        let len = match self.peers[self.active]
            .tunn
            .format_handshake_initiation(scratch, force)
        {
            TunnResult::WriteToNetwork(buf) => buf.len(),
            _ => return Ok(PollSend::Idle),
        };
        let peer = &mut self.peers[self.active];
        peer.force_reinit = false;
        peer.last_init_unix_ms = Some(now_unix_ms);
        peer.last_sent_unix_ms = now_unix_ms;
        Ok(PollSend::Datagram { len, endpoint })
    }

    fn send_keepalive(&mut self, now_unix_ms: i64, scratch: &mut [u8]) -> Result<PollSend> {
        let keepalive = self.peers[self.active].keepalive_secs;
        if keepalive == 0 {
            return Ok(PollSend::Idle);
        }
        let due = self.peers[self.active]
            .last_sent_unix_ms
            .saturating_add(i64::from(keepalive) * 1000);
        if now_unix_ms < due {
            return Ok(PollSend::Idle);
        }
        match self.encapsulate(&[], now_unix_ms, scratch)? {
            Seal::Data { len, endpoint } => Ok(PollSend::Datagram { len, endpoint }),
            Seal::NotReady | Seal::NoRoute => Ok(PollSend::Idle),
        }
    }

    fn rotate(&mut self, now_unix_ms: i64) {
        if self.peers.len() < 2 {
            return;
        }
        let stale = match self.peers[self.active].last_handshake_unix_ms {
            Some(at) => now_unix_ms.saturating_sub(at) > STALE_MS,
            None => now_unix_ms.saturating_sub(self.peers[self.active].armed_unix_ms) > STALE_MS,
        };
        if !stale {
            return;
        }
        self.active = (self.active + 1) % self.peers.len();
        let peer = &mut self.peers[self.active];
        peer.armed_unix_ms = now_unix_ms;
        peer.last_init_unix_ms = None;
        if peer
            .last_handshake_unix_ms
            .is_some_and(|at| now_unix_ms.saturating_sub(at) > STALE_MS)
        {
            peer.last_handshake_unix_ms = None;
        }
    }

    /// boringtun queues the handshake retry or keepalive. Wall time is `Instant` inside
    /// `update_timers`. One poll calls that on each peer `Tunn` that has an endpoint,
    /// returns one datagram on that peer's endpoint, and holds any others for the next
    /// poll. It does not record a handshake.
    fn timer_packet(&mut self, now_unix_ms: i64, scratch: &mut [u8]) -> Result<Option<PollSend>> {
        if scratch.len() < HANDSHAKE_SPACE {
            return Err(Error::ShortBuffer);
        }
        if self.held_timers.is_empty() {
            for index in 0..self.peers.len() {
                let Some(endpoint) = self.peers[index]
                    .pending_endpoint
                    .or(self.peers[index].endpoint)
                else {
                    continue;
                };
                let bytes = match self.peers[index].tunn.update_timers(scratch) {
                    TunnResult::WriteToNetwork(buf) => buf.to_vec(),
                    TunnResult::Err(WireGuardError::ConnectionExpired) => {
                        // BoringTun marks the handshake expired after 90s of retries or
                        // 540s idle. Clear stale state so send_init immediately resets timers
                        // and initiates a fresh handshake instead of spinning on ConnectionExpired.
                        self.peers[index].last_handshake_unix_ms = None;
                        self.peers[index].last_init_unix_ms = None;
                        if index == self.active {
                            self.peers[index].force_reinit = true;
                        }
                        continue;
                    }
                    _ => continue,
                };
                self.held_timers.push(HeldTimer {
                    bytes,
                    endpoint,
                    index,
                });
            }
        }
        let Some(held) = self.held_timers.first() else {
            return Ok(None);
        };
        if scratch.len() < held.bytes.len() {
            return Err(Error::ShortBuffer);
        }
        let held = self.held_timers.remove(0);
        let len = held.bytes.len();
        scratch[..len].copy_from_slice(&held.bytes);
        let peer = &mut self.peers[held.index];
        peer.last_sent_unix_ms = now_unix_ms;
        if message_type(scratch) == Some(1) {
            peer.last_init_unix_ms = Some(now_unix_ms);
        }
        Ok(Some(PollSend::Datagram {
            len,
            endpoint: held.endpoint,
        }))
    }

    /// Each peer owns a `Tunn`. The one that accepts the datagram is the one whose
    /// `AllowedIPs` decide whether a decapsulated source is delivered.
    fn decrypt(
        &mut self,
        from: SocketAddr,
        kind: Option<u32>,
        now_unix_ms: i64,
        datagram: &[u8],
        scratch: &mut [u8],
    ) -> Option<(usize, Recv, Option<IpAddr>)> {
        for index in 0..self.peers.len() {
            if !self.peers[index].accepts_from(from, kind, now_unix_ms) {
                continue;
            }
            let (read, source) =
                match self.peers[index]
                    .tunn
                    .decapsulate(Some(from.ip()), datagram, scratch)
                {
                    TunnResult::Done => (Recv::None, None),
                    TunnResult::Err(_) => continue,
                    TunnResult::WriteToNetwork(buf) => (Recv::Peer(buf.len()), None),
                    TunnResult::WriteToTunnelV4(buf, addr) => {
                        (Recv::Tun(buf.len()), Some(IpAddr::V4(addr)))
                    }
                    TunnResult::WriteToTunnelV6(buf, addr) => {
                        (Recv::Tun(buf.len()), Some(IpAddr::V6(addr)))
                    }
                };
            return Some((index, read, source));
        }
        None
    }

    #[cfg(test)]
    pub(crate) fn tunn_mut(&mut self, index: usize) -> &mut Tunn {
        &mut self.peers[index].tunn
    }

    /// One lookup of the selected peer's endpoint host. A numeric endpoint is not
    /// looked up. A failed lookup leaves the socket address as it was.
    pub(crate) fn refresh_selected(&mut self, lookup: impl FnOnce(&str) -> Option<IpAddr>) -> bool {
        let index = self.active;
        let (host, port) = {
            let Some(peer) = self.peers.get(index) else {
                return false;
            };
            let Some(host) = endpoint_host(&peer.configured) else {
                return false;
            };
            let Some(port) = endpoint_port(&peer.configured) else {
                return false;
            };
            (host, port)
        };
        let Some(ip) = lookup(&host) else {
            return false;
        };
        let next = SocketAddr::new(ip, port);
        if self.peers[index].endpoint != Some(next) {
            self.peers[index].endpoint = Some(next);
            self.peers[index].pending_endpoint = None;
            self.peers[index].last_init_unix_ms = None;
            self.held_timers.retain(|held| held.index != index);
        }
        true
    }

    pub(crate) fn selected_host(&self) -> Option<String> {
        self.peers.get(self.active).and_then(|peer| {
            if host_is_numeric(peer.endpoint_host()) {
                None
            } else {
                Some(peer.endpoint_host().to_owned())
            }
        })
    }

    pub(crate) fn selected_port(&self) -> Option<u16> {
        self.peers
            .get(self.active)
            .map(LivePeer::endpoint_port)
            .filter(|&port| port > 0)
    }

    pub(crate) fn stage_endpoint(&mut self, addr: SocketAddr) -> bool {
        let Some(peer) = self.peers.get_mut(self.active) else {
            return false;
        };
        peer.pending_endpoint = Some(addr);
        peer.last_init_unix_ms = None;
        peer.force_reinit = true;
        true
    }

    /// Stores a resolved address on the selected peer. A numeric endpoint is left alone.
    pub(crate) fn set_selected_address(&mut self, ip: IpAddr) -> bool {
        let index = self.active;
        let Some(peer) = self.peers.get(index) else {
            return false;
        };
        if endpoint_host(&peer.configured).is_none() {
            return false;
        }
        let Some(port) = endpoint_port(&peer.configured) else {
            return false;
        };
        let next = SocketAddr::new(ip, port);
        if self.peers[index].endpoint != Some(next) {
            self.peers[index].endpoint = Some(next);
            self.peers[index].pending_endpoint = None;
            self.peers[index].last_init_unix_ms = None;
            self.peers[index].force_reinit = true;
            self.held_timers.retain(|held| held.index != index);
        }
        true
    }

    /// An empty packet is the active peer's keepalive. A parsed destination uses the
    /// longest `AllowedIP`. An unparsed packet stays on the active peer.
    fn peer_for(&self, packet: &[u8]) -> Option<usize> {
        if packet.is_empty() {
            return Some(self.active);
        }
        let Some(view) = crate::packet::parse(packet) else {
            return Some(self.active);
        };
        route::longest_peer(view.dest, &self.routes)
    }
}

enum Recv {
    None,
    Peer(usize),
    Tun(usize),
}

fn message_type(datagram: &[u8]) -> Option<u32> {
    let bytes: [u8; 4] = datagram.get(..4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn key32(bytes: &[u8]) -> Result<[u8; 32]> {
    bytes.try_into().map_err(|_| Error::BadConfig)
}

fn preshared(bytes: &[u8]) -> Result<Option<[u8; 32]>> {
    if bytes.is_empty() {
        Ok(None)
    } else {
        key32(bytes).map(Some)
    }
}

fn keepalive_secs(seconds: i32) -> u16 {
    u16::try_from(seconds).unwrap_or(0)
}

/// `host=ip:port` is a name plus the address import stored. A bare literal is not a name.
pub(crate) fn stored_endpoint(raw: &str) -> (String, Option<SocketAddr>) {
    if let Some((host, numeric)) = raw.split_once('=') {
        let port = endpoint_port(numeric).unwrap_or(0);
        return (format!("{host}:{port}"), numeric.parse().ok());
    }
    (raw.to_owned(), raw.parse().ok())
}

fn endpoint_host(configured: &str) -> Option<String> {
    let (host, _) = split_host_port(configured)?;
    if host_is_numeric(host) {
        None
    } else {
        Some(host.to_owned())
    }
}

fn endpoint_port(configured: &str) -> Option<u16> {
    split_host_port(configured).map(|(_, port)| port)
}

fn split_host_port(text: &str) -> Option<(&str, u16)> {
    if let Some(rest) = text.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = after.strip_prefix(':')?.parse().ok()?;
        return Some((host, port));
    }
    let (host, port) = text.rsplit_once(':')?;
    Some((host, port.parse().ok()?))
}

fn host_is_numeric(host: &str) -> bool {
    if host.contains(':') {
        return true;
    }
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.parse::<u8>().is_ok())
}

#[cfg(test)]
mod tests;
