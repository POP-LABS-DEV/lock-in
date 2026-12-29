//! Per-generation TCP/UDP forwarder with flow-to-generation pinning.
//!
//! smoltcp owns the TCP and UDP state toward the tun. The physical socket is
//! opened by the caller from [`Outbound`], so this file does not dial the
//! network and does not look up a DNS name.

use std::collections::HashMap;
use std::net::SocketAddr;

use super::flow::{is_icmpv6_solicitation, parse_packet};
use super::generation::Generation;
use super::virt::DEFAULT_VIRT_MTU;

/// Default maximum deadline (5 minutes) for draining stale generations during rotation.
pub const DEFAULT_DRAIN_DEADLINE_MS: i64 = 300_000;

/// Routing information for a generation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RouteEntry {
    pub nexthop: Option<SocketAddr>,
}

impl RouteEntry {
    #[must_use]
    pub fn new(nexthop: SocketAddr) -> Self {
        Self {
            nexthop: Some(nexthop),
        }
    }
}

impl From<SocketAddr> for RouteEntry {
    fn from(addr: SocketAddr) -> Self {
        Self {
            nexthop: Some(addr),
        }
    }
}

/// Bytes the physical carrier should write, and packets to inject back into the tun.
#[derive(Debug, Default)]
pub struct Forwarded {
    pub tun: Vec<Vec<u8>>,
    pub sends: Vec<Outbound>,
}

/// Tun packets from one physical reply, and how many leading bytes were kept.
///
/// `accepted` can be shorter than the buffer. The caller retains the tail and
/// retries it after the app ACKs. Dropping that tail would corrupt the stream.
#[derive(Debug, Default)]
pub struct PacedReply {
    pub tun: Vec<Vec<u8>>,
    pub accepted: usize,
}

/// One write on a socket the caller owns and protects.
#[derive(Debug)]
pub struct Outbound {
    pub flow: u64,
    pub tcp: bool,
    pub dest: SocketAddr,
    pub bytes: Vec<u8>,
    pub pin_gen: u64,
}

/// Sockets for each capture generation with flow-to-generation pinning.
pub struct Forwarder {
    generations: HashMap<u64, Generation>,
    routes: HashMap<u64, RouteEntry>,
    dismantled_released: HashMap<u64, Vec<u64>>,
    active_generation: u64,
    next_flow: u64,
    ipv6: bool,
    mtu: usize,
}

impl Default for Forwarder {
    fn default() -> Self {
        Self {
            generations: HashMap::new(),
            routes: HashMap::new(),
            dismantled_released: HashMap::new(),
            active_generation: 0,
            next_flow: 1,
            ipv6: true,
            mtu: DEFAULT_VIRT_MTU,
        }
    }
}

impl Forwarder {
    /// Configures the virtual TUN MTU negotiated by smoltcp for newly created
    /// and existing generations (e.g. `16_384` for Linux Local-Direct to cut TUN
    /// packet volume by >10x, or `1280` for Android / upstream VPN compatibility).
    pub fn set_mtu(&mut self, mtu: usize) {
        let clamped = mtu.clamp(576, 65_535);
        self.mtu = clamped;
        for entry in self.generations.values_mut() {
            entry.device.mtu = clamped;
        }
    }

    /// Sets the active generation number and registers its route.
    pub fn activate_generation(&mut self, generation: u64, route: RouteEntry) {
        self.active_generation = generation;
        self.routes.insert(generation, route);
        let mtu = self.mtu;
        self.generations
            .entry(generation)
            .or_insert_with(|| Generation::new(mtu));
    }

    /// Sets the active generation without changing an already-registered route.
    pub fn set_active_generation(&mut self, generation: u64) {
        self.active_generation = generation;
        self.routes.entry(generation).or_default();
        let mtu = self.mtu;
        self.generations
            .entry(generation)
            .or_insert_with(|| Generation::new(mtu));
    }

    /// Returns the active generation ID.
    #[must_use]
    pub fn active_generation(&self) -> u64 {
        self.active_generation
    }

    /// Sets or updates route information for a generation.
    pub fn set_generation_route(&mut self, generation: u64, route: RouteEntry) {
        self.routes.insert(generation, route);
    }

    /// Returns the route information for a generation ID.
    #[must_use]
    pub fn route_for_generation(&self, generation: u64) -> Option<&RouteEntry> {
        self.routes.get(&generation)
    }

    /// True when the generation exists in the table or has active sockets.
    #[must_use]
    pub fn has_generation(&self, generation: u64) -> bool {
        self.routes.contains_key(&generation) || self.generations.contains_key(&generation)
    }

    /// Returns the generation route table.
    #[must_use]
    pub fn generation_routes(&self) -> &HashMap<u64, RouteEntry> {
        &self.routes
    }

    /// Returns the pinned generation ID for a flow.
    #[must_use]
    pub fn flow_pin_gen(&self, flow_id: u64) -> Option<u64> {
        for entry in self.generations.values() {
            if let Some(flow) = entry.flows.values().find(|f| f.id == flow_id) {
                return Some(flow.pin_gen);
            }
        }
        None
    }

    /// Looks up the route for a flow based on its pinned generation.
    #[must_use]
    pub fn route_for_flow(&self, flow_id: u64) -> Option<&RouteEntry> {
        let pin_gen = self.flow_pin_gen(flow_id)?;
        self.routes.get(&pin_gen)
    }

    /// Local-direct IPv6 TCP/UDP. Off drops v6 frames and leaves v4 alone.
    pub fn set_ipv6_enabled(&mut self, enabled: bool) {
        self.ipv6 = enabled;
    }

    /// Feeds one IPv4 or IPv6 TCP or UDP packet into that generation's stack.
    pub fn offer(&mut self, generation: u64, packet: &[u8]) -> Forwarded {
        self.feed(generation, packet, None)
    }

    /// Feeds one packet at `now_ms` on the caller's monotonic clock.
    pub fn offer_at(&mut self, generation: u64, packet: &[u8], now_ms: i64) -> Forwarded {
        self.feed(generation, packet, Some(now_ms))
    }

    fn feed(&mut self, generation: u64, packet: &[u8], now_ms: Option<i64>) -> Forwarded {
        if is_icmpv6_solicitation(packet) {
            return Forwarded::default();
        }
        if packet.first().is_some_and(|byte| byte >> 4 == 6) && !self.ipv6 {
            return Forwarded::default();
        }
        let Some(parsed) = parse_packet(packet) else {
            return Forwarded::default();
        };
        if parsed.key.dport == 53 || parsed.key.sport == 53 {
            return Forwarded::default();
        }

        let target_gen = if self.active_generation != 0 {
            if let Some((&gen_id, _)) = self
                .generations
                .iter()
                .find(|(_, g)| g.flows.contains_key(&parsed.key))
            {
                gen_id
            } else {
                self.active_generation
            }
        } else if generation != 0 {
            generation
        } else {
            return Forwarded::default();
        };

        if self.active_generation == 0 {
            self.routes.entry(target_gen).or_default();
        }
        let is_active = self.active_generation == 0 || target_gen == self.active_generation;
        let mtu = self.mtu;
        let entry = self
            .generations
            .entry(target_gen)
            .or_insert_with(|| Generation::new(mtu));
        if let Some(now_ms) = now_ms {
            entry.observe(now_ms);
        }
        let forwarded = entry.push(&parsed, packet, target_gen, is_active, &mut self.next_flow);
        self.prune_generations();
        forwarded
    }

    /// Writes bytes from the physical socket back through that generation's stack.
    pub fn reply(&mut self, generation: u64, flow: u64, bytes: &[u8]) -> Vec<Vec<u8>> {
        self.answer(generation, flow, bytes, None).tun
    }

    /// Writes physical-socket bytes at `now_ms` on the caller's monotonic clock.
    pub fn reply_at(
        &mut self,
        generation: u64,
        flow: u64,
        bytes: &[u8],
        now_ms: i64,
    ) -> Vec<Vec<u8>> {
        self.reply_paced(generation, flow, bytes, now_ms).tun
    }

    /// Same as [`Self::reply_at`], and reports how many leading bytes were kept.
    #[must_use]
    pub fn reply_paced(
        &mut self,
        generation: u64,
        flow: u64,
        bytes: &[u8],
        now_ms: i64,
    ) -> PacedReply {
        self.answer(generation, flow, bytes, Some(now_ms))
    }

    fn answer(
        &mut self,
        generation: u64,
        flow: u64,
        bytes: &[u8],
        now_ms: Option<i64>,
    ) -> PacedReply {
        let target_gen = if let Some((&id, _)) = self
            .generations
            .iter()
            .find(|(_, g)| g.flow_by_id.contains_key(&flow))
        {
            id
        } else if self.generations.contains_key(&generation) {
            generation
        } else {
            return PacedReply {
                tun: Vec::new(),
                accepted: bytes.len(),
            };
        };

        let is_active = self.active_generation == 0 || target_gen == self.active_generation;
        let Some(entry) = self.generations.get_mut(&target_gen) else {
            return PacedReply {
                tun: Vec::new(),
                accepted: bytes.len(),
            };
        };
        if let Some(now_ms) = now_ms {
            entry.observe(now_ms);
        }
        let (tun, accepted) = entry.reply(flow, bytes, is_active);
        self.prune_generations();
        PacedReply { tun, accepted }
    }

    /// Aborts one flow and, for TCP, returns the reset packet for the tun.
    ///
    /// Used when the physical dial cannot be opened. The app's handshake already
    /// completed inside the stack, so the reset is the only signal it will see.
    /// A failed UDP dial drops the seat without a reset packet.
    #[must_use]
    pub fn reset_flow(&mut self, generation: u64, flow: u64, now_ms: i64) -> Vec<Vec<u8>> {
        let target_gen = if let Some((&id, _)) = self
            .generations
            .iter()
            .find(|(_, entry)| entry.flow_by_id.contains_key(&flow))
        {
            id
        } else if self.generations.contains_key(&generation) {
            generation
        } else {
            return Vec::new();
        };
        let Some(entry) = self.generations.get_mut(&target_gen) else {
            return Vec::new();
        };
        entry.observe(now_ms);
        let tun = entry.reset_flow(flow);
        self.prune_generations();
        tun
    }

    /// Advances monotonic clock, pumps interface, and drops idle flows.
    pub fn advance(&mut self, generation: u64, now_ms: i64) {
        let _ = self.advance_tun(generation, now_ms);
    }

    /// Advances monotonic clock, flushes pending TCP transmit buffers, pumps
    /// smoltcp, drops idle flows, and returns generated TUN packets.
    #[must_use]
    pub fn advance_tun(&mut self, generation: u64, now_ms: i64) -> Vec<Vec<u8>> {
        let mut tun = Vec::new();
        if generation == 0 {
            let active = self.active_generation;
            for (&gen_id, entry) in &mut self.generations {
                entry.observe(now_ms);
                let is_active = active == 0 || gen_id == active;
                tun.extend(entry.advance_tun(is_active));
            }
        } else if let Some(entry) = self.generations.get_mut(&generation) {
            entry.observe(now_ms);
            let is_active = self.active_generation == 0 || generation == self.active_generation;
            tun.extend(entry.advance_tun(is_active));
        }
        self.prune_generations();
        tun
    }

    /// Rotates the active generation: stamps the current generation with a bounded
    /// flow-draining deadline, activates `next_gen` with `route`, and prepares the new stack.
    pub fn rotate(
        &mut self,
        next_gen: u64,
        route: RouteEntry,
        max_drain_ms: Option<i64>,
        now_ms: i64,
    ) {
        let prev_gen = self.active_generation;
        if prev_gen != 0 {
            let deadline = now_ms.saturating_add(max_drain_ms.unwrap_or(DEFAULT_DRAIN_DEADLINE_MS));
            if let Some(prev) = self.generations.get_mut(&prev_gen) {
                prev.drain_deadline_ms = Some(deadline);
            }
        }
        self.activate_generation(next_gen, route);
    }

    /// Drops only this generation. A newer generation's sockets stay.
    pub fn close(&mut self, generation: u64) {
        self.generations.remove(&generation);
        self.routes.remove(&generation);
    }

    /// Prunes inactive generations whose flows have all closed, or whose
    /// maximum flow draining deadline has expired.
    pub fn prune_generations(&mut self) {
        if self.active_generation == 0 {
            return;
        }
        let active = self.active_generation;
        let mut to_prune = Vec::new();
        let mut force_dismantle = Vec::new();

        // 1. Check for stale generations whose bounded draining deadline has expired.
        for (&gen_id, entry) in &mut self.generations {
            if gen_id != active && entry.is_drain_expired(entry.now_ms) {
                entry.dismantle();
                let released = std::mem::take(&mut entry.released);
                force_dismantle.push((gen_id, released));
            }
        }
        for (gen_id, released) in force_dismantle {
            self.generations.remove(&gen_id);
            self.routes.remove(&gen_id);
            self.dismantled_released
                .entry(gen_id)
                .or_default()
                .extend(released);
        }

        // 2. Prune generations without flows.
        for &gen_id in self.routes.keys() {
            if gen_id != active {
                let has_flows = self
                    .generations
                    .get(&gen_id)
                    .is_some_and(|g| !g.flows.is_empty());
                if !has_flows {
                    to_prune.push(gen_id);
                }
            }
        }
        for (&gen_id, entry) in &self.generations {
            if gen_id != active && entry.flows.is_empty() && !to_prune.contains(&gen_id) {
                to_prune.push(gen_id);
            }
        }
        for gen_id in to_prune {
            if let Some(mut entry) = self.generations.remove(&gen_id) {
                let released = std::mem::take(&mut entry.released);
                if !released.is_empty() {
                    self.dismantled_released
                        .entry(gen_id)
                        .or_default()
                        .extend(released);
                }
            }
            self.routes.remove(&gen_id);
        }
    }

    /// Returns the flow IDs that were released (closed, expired, or forcefully dismantled) since the last call.
    #[must_use]
    pub fn take_released(&mut self, generation: u64) -> Vec<u64> {
        let mut released = self
            .generations
            .get_mut(&generation)
            .map_or_default(|entry| std::mem::take(&mut entry.released));
        if let Some(extra) = self.dismantled_released.remove(&generation) {
            released.extend(extra);
        }
        released
    }

    /// Returns all released flow IDs across all generations and dismantled generations.
    #[must_use]
    pub fn take_all_released(&mut self) -> Vec<u64> {
        let mut all = Vec::new();
        for entry in self.generations.values_mut() {
            all.extend(std::mem::take(&mut entry.released));
        }
        for flows in self.dismantled_released.values_mut() {
            all.append(flows);
        }
        all
    }

    #[must_use]
    pub fn socket_count(&self, generation: u64) -> usize {
        self.generations
            .get(&generation)
            .map_or(0, |generation| generation.flows.len())
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn socket_set_len(&self, generation: u64) -> usize {
        self.generations
            .get(&generation)
            .map_or(0, |generation| generation.sockets.iter().count())
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn tcp_state_names(&self, generation: u64) -> Vec<String> {
        let Some(generation) = self.generations.get(&generation) else {
            return Vec::new();
        };
        generation
            .flows
            .values()
            .filter(|flow| flow.tcp)
            .map(|flow| {
                format!(
                    "{:?} eof={}",
                    generation
                        .sockets
                        .get::<smoltcp::socket::tcp::Socket>(flow.handle)
                        .state(),
                    flow.remote_eof
                )
            })
            .collect()
    }
}
