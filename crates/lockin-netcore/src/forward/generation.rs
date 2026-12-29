//! Capture generation state machine managing smoltcp interface and sockets.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};

use smoltcp::iface::{Config, Interface, SocketSet};
use smoltcp::socket::tcp::{self, Socket as TcpSocket, State as TcpState};
use smoltcp::socket::udp::{self, Socket as UdpSocket};
use smoltcp::time::Instant;
use smoltcp::wire::{
    HardwareAddress, IpAddress, IpCidr, IpListenEndpoint, Ipv4Address, Ipv6Address,
};

use super::flow::{Flow, FlowKey, Parsed, ip_endpoint, is_icmpv6_solicitation};
use super::stack::{Forwarded, Outbound};
use super::virt::{Virt, rewrite_transport_port, seal, transport_port};

pub(crate) const MAX_FLOWS: usize = 256;
const BUF: usize = 65_536;
/// Unsent reply bytes for one flow. A larger body stays with the caller until the
/// app ACKs; the flow is not reset.
pub(crate) const MAX_PENDING_TX: usize = 262_144;
const UDP_IDLE_MS: i64 = 30_000;
const OLD_GEN_IDLE_MS: i64 = 60_000;
/// A half-closed socket with no packets for this long is stuck. The seat is
/// freed and the app is reset. Traffic in either direction refreshes the timer.
pub(crate) const HALF_CLOSE_IDLE_MS: i64 = 5_000;
/// An unfinished handshake older than this is stuck. SYN retries do not refresh
/// the timer. The cap sits above the 15s screen-off tun poll so a queued ACK is
/// still read before the seat is dropped.
pub(crate) const HANDSHAKE_IDLE_MS: i64 = 20_000;

pub(super) struct Generation {
    pub(super) iface: Interface,
    pub(super) sockets: SocketSet<'static>,
    pub(super) device: Virt,
    pub(super) flows: HashMap<FlowKey, Flow>,
    pub(super) flow_by_id: HashMap<u64, FlowKey>,
    pub(super) real_port_by_stack: HashMap<u16, u16>,
    pub(super) scratch_buf: Vec<u8>,
    pub(super) next_port: u16,
    pub(super) now_ms: i64,
    pub(super) last_reap_ms: i64,
    pub(super) released: Vec<u64>,
    pub(super) drain_deadline_ms: Option<i64>,
}

impl Generation {
    pub(super) fn new(mtu: usize) -> Self {
        let mut device = Virt::with_mtu(mtu);
        let config = Config::new(HardwareAddress::Ip);
        let mut iface = Interface::new(config, &mut device, Instant::from_millis(0));
        iface.update_ip_addrs(|addrs| {
            addrs.push(IpCidr::new(IpAddress::v4(10, 7, 0, 1), 32)).ok();
            addrs
                .push(IpCidr::new(
                    IpAddress::v6(0xfd00, 0x107, 0, 0, 0, 0, 0, 1),
                    128,
                ))
                .ok();
        });
        iface.set_any_ip(true);
        let _ = iface
            .routes_mut()
            .add_default_ipv4_route(Ipv4Address::new(10, 7, 0, 1));
        let _ = iface
            .routes_mut()
            .add_default_ipv6_route(Ipv6Address::new(0xfd00, 0x107, 0, 0, 0, 0, 0, 1));
        Self {
            iface,
            sockets: SocketSet::new(vec![]),
            device,
            flows: HashMap::new(),
            flow_by_id: HashMap::new(),
            real_port_by_stack: HashMap::new(),
            scratch_buf: vec![0_u8; BUF],
            next_port: 1,
            now_ms: 0,
            last_reap_ms: 0,
            released: Vec::new(),
            drain_deadline_ms: None,
        }
    }

    pub(super) fn is_drain_expired(&self, now_ms: i64) -> bool {
        self.drain_deadline_ms
            .is_some_and(|deadline| now_ms >= deadline)
    }

    pub(super) fn dismantle(&mut self) {
        let keys: Vec<FlowKey> = self.flows.keys().copied().collect();
        self.drop_flows(keys);
    }

    pub(super) fn observe(&mut self, now_ms: i64) {
        if now_ms > self.now_ms {
            self.now_ms = now_ms;
        }
    }

    pub(super) fn push(
        &mut self,
        parsed: &Parsed,
        packet: &[u8],
        pin_gen: u64,
        is_active: bool,
        next_flow: &mut u64,
    ) -> Forwarded {
        if let Some(flow) = self.flows.get_mut(&parsed.key) {
            flow.seen_ms = self.now_ms;
        }
        let reap_due = self.now_ms.saturating_sub(self.last_reap_ms) >= 500;
        if reap_due || self.flows.len() >= MAX_FLOWS {
            self.release_idle_udp();
        }
        let mut pre_tun = Vec::new();
        if !self.flows.contains_key(&parsed.key) {
            // A late ACK or FIN for a seat we already freed must not open a new
            // listener. Only a fresh SYN, or a UDP datagram, takes a seat.
            if parsed.key.tcp && !tcp_syn_opens(packet) {
                return Forwarded::default();
            }
            if self.flows.len() >= MAX_FLOWS {
                pre_tun.extend(self.release_finished(is_active));
            }
            if !self.install(parsed, pin_gen, next_flow) {
                let mut refused = refuse_tcp(parsed, packet);
                if !pre_tun.is_empty() {
                    pre_tun.extend(refused.tun);
                    refused.tun = pre_tun;
                }
                return refused;
            }
        }
        let Some(stack_port) = self.flows.get(&parsed.key).map(|flow| flow.stack_port) else {
            return Forwarded {
                tun: pre_tun,
                sends: Vec::new(),
            };
        };
        let mut sealed = packet.to_vec();
        rewrite_transport_port(&mut sealed, false, stack_port);
        self.device.rx.push_back(sealed);
        self.pump();
        if self.flush_pending_tx() {
            self.pump();
        }
        let mut forwarded = self.collect(parsed.key);
        if !pre_tun.is_empty() {
            pre_tun.extend(forwarded.tun);
            forwarded.tun = pre_tun;
        }
        let closing_state = self.flows.get(&parsed.key).is_some_and(|flow| {
            !flow.tcp
                || !matches!(
                    self.sockets.get::<TcpSocket>(flow.handle).state(),
                    TcpState::Established
                        | TcpState::SynReceived
                        | TcpState::SynSent
                        | TcpState::Listen
                )
        });
        if closing_state || tcp_fin_or_rst(packet) || reap_due || self.flows.len() >= MAX_FLOWS {
            self.last_reap_ms = self.now_ms;
            forwarded.tun.extend(self.release_finished(is_active));
        }
        forwarded
    }

    fn install(&mut self, parsed: &Parsed, pin_gen: u64, next_flow: &mut u64) -> bool {
        if self.flows.len() >= MAX_FLOWS {
            return false;
        }
        let Some(stack_port) = self.alloc_stack_port() else {
            return false;
        };
        let endpoint = IpListenEndpoint {
            addr: Some(match parsed.key.dst {
                IpAddr::V4(addr) => IpAddress::Ipv4(addr),
                IpAddr::V6(addr) => IpAddress::Ipv6(addr),
            }),
            port: stack_port,
        };
        let handle = if parsed.key.tcp {
            let mut socket = TcpSocket::new(
                tcp::SocketBuffer::new(vec![0; BUF]),
                tcp::SocketBuffer::new(vec![0; BUF]),
            );
            socket.set_ack_delay(None);
            socket.set_nagle_enabled(false);
            if socket.listen(endpoint).is_err() {
                return false;
            }
            self.sockets.add(socket)
        } else {
            let mut socket = UdpSocket::new(
                udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 32], vec![0; BUF]),
                udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; 32], vec![0; BUF]),
            );
            if socket.bind(endpoint).is_err() {
                return false;
            }
            self.sockets.add(socket)
        };
        let id = *next_flow;
        *next_flow = next_flow.saturating_add(1);
        self.flow_by_id.insert(id, parsed.key);
        self.real_port_by_stack
            .insert(stack_port, parsed.dest.port());
        self.flows.insert(
            parsed.key,
            Flow {
                id,
                pin_gen,
                handle,
                tcp: parsed.key.tcp,
                app: SocketAddr::from((parsed.key.src, parsed.key.sport)),
                dest: parsed.dest,
                stack_port,
                seen_ms: self.now_ms,
                opened_ms: self.now_ms,
                pending_tx: VecDeque::new(),
                remote_eof: false,
            },
        );
        true
    }

    fn alloc_stack_port(&mut self) -> Option<u16> {
        let start = self.next_port;
        let mut port = start;
        loop {
            if port != 0 && !self.real_port_by_stack.contains_key(&port) {
                let mut next = port.wrapping_add(1);
                if next == 0 {
                    next = 1;
                }
                self.next_port = next;
                return Some(port);
            }
            port = port.wrapping_add(1);
            if port == 0 {
                port = 1;
            }
            if port == start {
                return None;
            }
        }
    }

    /// Returns tun packets and how many leading `bytes` were kept.
    ///
    /// TCP keeps a prefix that fits in [`MAX_PENDING_TX`] and leaves the rest
    /// with the caller. The socket stays open so a download can continue after
    /// the app ACKs. An unknown flow reports the whole buffer consumed.
    pub(super) fn reply(
        &mut self,
        flow: u64,
        bytes: &[u8],
        is_active: bool,
    ) -> (Vec<Vec<u8>>, usize) {
        let Some(&key) = self.flow_by_id.get(&flow) else {
            return (Vec::new(), bytes.len());
        };
        let (handle, tcp, app, accepted, eof_or_udp) = {
            let Some(found) = self.flows.get_mut(&key) else {
                return (Vec::new(), bytes.len());
            };
            found.seen_ms = self.now_ms;
            let accepted = if found.tcp {
                if bytes.is_empty() {
                    found.remote_eof = true;
                    0
                } else {
                    let room = MAX_PENDING_TX.saturating_sub(found.pending_tx.len());
                    let take = room.min(bytes.len());
                    if take > 0 {
                        found.pending_tx.extend(&bytes[..take]);
                    }
                    take
                }
            } else {
                bytes.len()
            };
            (
                found.handle,
                found.tcp,
                found.app,
                accepted,
                !found.tcp || bytes.is_empty(),
            )
        };
        if tcp {
            self.flush_flow_tx(key);
        } else if !bytes.is_empty() {
            let socket = self.sockets.get_mut::<UdpSocket>(handle);
            if socket.send_slice(bytes, ip_endpoint(app)).is_err() {
                return (Vec::new(), bytes.len());
            }
        }
        self.pump();
        let mut tun = self.take_tun();
        if eof_or_udp {
            tun.extend(self.release_finished(is_active));
        }
        (tun, accepted)
    }

    pub(super) fn flush_pending_tx(&mut self) -> bool {
        let keys: Vec<FlowKey> = self
            .flows
            .iter()
            .filter_map(|(k, flow)| {
                (flow.tcp && (!flow.pending_tx.is_empty() || flow.remote_eof)).then_some(*k)
            })
            .collect();
        let mut pushed = false;
        for key in keys {
            if self.flush_flow_tx(key) {
                pushed = true;
            }
        }
        pushed
    }

    fn flush_flow_tx(&mut self, key: FlowKey) -> bool {
        let Some(flow) = self.flows.get_mut(&key) else {
            return false;
        };
        let socket = self.sockets.get_mut::<TcpSocket>(flow.handle);
        let mut pushed = false;
        while !flow.pending_tx.is_empty() {
            if !socket.can_send() {
                break;
            }
            let (front, _) = flow.pending_tx.as_slices();
            if front.is_empty() {
                flow.pending_tx.make_contiguous();
                continue;
            }
            match socket.send_slice(front) {
                Ok(0) | Err(_) => break,
                Ok(sent) => {
                    flow.pending_tx.drain(..sent);
                    pushed = true;
                }
            }
        }
        if flow.remote_eof && flow.pending_tx.is_empty() {
            socket.close();
            pushed = true;
        }
        pushed
    }

    pub(super) fn advance_tun(&mut self, is_active: bool) -> Vec<Vec<u8>> {
        self.flush_pending_tx();
        self.pump();
        let mut tun = self.take_tun();
        tun.extend(self.release_finished(is_active));
        tun
    }

    /// Drops seats the transfer has finished with, stuck half-closes, and
    /// unfinished handshakes.
    ///
    /// `TIME_WAIT`, `CLOSING`, and `LAST_ACK` do not keep a seat. `FIN_WAIT_1`,
    /// `FIN_WAIT_2`, and `CLOSE_WAIT` do, until [`HALF_CLOSE_IDLE_MS`] with no
    /// packets. `LISTEN`, `SYN_SENT`, and `SYN_RECEIVED` last until
    /// [`HANDSHAKE_IDLE_MS`] after the seat was installed. A stuck half-close
    /// or handshake is aborted so the app is not left waiting.
    pub(super) fn release_finished(&mut self, is_active: bool) -> Vec<Vec<u8>> {
        let now_ms = self.now_ms;
        let finished = {
            let sockets = &self.sockets;
            self.flows
                .iter()
                .filter_map(|(key, flow)| {
                    (!flow_is_live(sockets, flow, now_ms, is_active)).then_some(*key)
                })
                .collect::<Vec<_>>()
        };
        let mut aborted = false;
        for key in &finished {
            let Some(flow) = self.flows.get(key) else {
                continue;
            };
            if !flow.tcp {
                continue;
            }
            let socket = self.sockets.get_mut::<TcpSocket>(flow.handle);
            if half_closed(socket.state()) || handshake_open(socket.state()) {
                socket.abort();
                aborted = true;
            }
        }
        if aborted {
            for _ in 0..4 {
                self.pump();
                if !self.device.tx.is_empty() {
                    break;
                }
            }
        }
        let tun = self.take_tun();
        self.drop_flows(finished);
        self.evict_untracked_sockets();
        tun
    }

    /// A socket that no flow owns cannot stay in the set. `drop_flows` removes
    /// the ones it knows. This catches a handle that was aborted and left behind.
    fn evict_untracked_sockets(&mut self) {
        let tracked: Vec<_> = self.flows.values().map(|flow| flow.handle).collect();
        let stale: Vec<_> = self
            .sockets
            .iter()
            .map(|(handle, _)| handle)
            .filter(|handle| !tracked.contains(handle))
            .collect();
        for handle in stale {
            self.sockets.remove(handle);
        }
    }

    fn release_idle_udp(&mut self) {
        let now_ms = self.now_ms;
        let idle = self
            .flows
            .iter()
            .filter_map(|(key, flow)| udp_idle(flow, now_ms).then_some(*key))
            .collect::<Vec<_>>();
        self.drop_flows(idle);
    }

    fn drop_flows(&mut self, keys: Vec<FlowKey>) {
        for key in keys {
            let Some(flow) = self.flows.remove(&key) else {
                continue;
            };
            self.flow_by_id.remove(&flow.id);
            self.real_port_by_stack.remove(&flow.stack_port);
            self.sockets.remove(flow.handle);
            self.released.push(flow.id);
        }
    }

    fn collect(&mut self, key: FlowKey) -> Forwarded {
        let tun = self.take_tun();
        let Some((id, pin_gen, handle, tcp, dest)) = self
            .flows
            .get(&key)
            .map(|flow| (flow.id, flow.pin_gen, flow.handle, flow.tcp, flow.dest))
        else {
            return Forwarded {
                tun,
                sends: Vec::new(),
            };
        };
        let buf = &mut self.scratch_buf;
        let mut out_bytes = Vec::new();
        if tcp {
            let socket = self.sockets.get_mut::<TcpSocket>(handle);
            while let Ok(len) = socket.recv_slice(buf) {
                if len == 0 {
                    break;
                }
                out_bytes.extend_from_slice(&buf[..len]);
                if out_bytes.len() >= BUF {
                    break;
                }
            }
        } else if let Ok((len, _remote)) = self.sockets.get_mut::<UdpSocket>(handle).recv_slice(buf)
            && len > 0
        {
            out_bytes.extend_from_slice(&buf[..len]);
        }
        let sends = if out_bytes.is_empty() {
            Vec::new()
        } else {
            vec![Outbound {
                flow: id,
                tcp,
                dest,
                bytes: out_bytes,
                pin_gen,
            }]
        };
        Forwarded { tun, sends }
    }

    /// Aborts one flow and, for TCP, returns the reset to write back into the tun.
    ///
    /// The physical dial owns a separate socket. When that dial fails, the app
    /// already finished its handshake with this stack, so closing the bookkeeping
    /// alone leaves the app waiting. The reset is what makes that wait end.
    /// A failed UDP dial has no reset packet; dropping the seat is enough.
    pub(super) fn reset_flow(&mut self, flow_id: u64) -> Vec<Vec<u8>> {
        let Some(&key) = self.flow_by_id.get(&flow_id) else {
            return Vec::new();
        };
        let Some(flow) = self.flows.get(&key) else {
            return Vec::new();
        };
        if !flow.tcp {
            self.drop_flows(vec![key]);
            return Vec::new();
        }
        let handle = flow.handle;
        self.sockets.get_mut::<TcpSocket>(handle).abort();
        for _ in 0..4 {
            self.pump();
            if !self.device.tx.is_empty() {
                break;
            }
        }
        let tun = self.take_tun();
        self.drop_flows(vec![key]);
        tun
    }

    pub(super) fn pump(&mut self) {
        let timestamp = Instant::from_millis(self.now_ms);
        let _ = self
            .iface
            .poll(timestamp, &mut self.device, &mut self.sockets);
    }

    fn take_tun(&mut self) -> Vec<Vec<u8>> {
        let mut out = Vec::with_capacity(self.device.tx.len());
        for mut packet in self.device.tx.drain(..) {
            if is_icmpv6_solicitation(&packet) {
                continue;
            }
            if let Some(port) = transport_port(&packet, true)
                && let Some(&real) = self.real_port_by_stack.get(&port)
            {
                rewrite_transport_port(&mut packet, true, real);
            }
            out.push(packet);
        }
        out
    }
}

/// A new TCP flow that cannot be installed. The SYN is answered with a reset
/// so the app fails now instead of retransmitting into a full table.
fn refuse_tcp(parsed: &Parsed, packet: &[u8]) -> Forwarded {
    if !parsed.key.tcp {
        return Forwarded::default();
    }
    let Some(rst) = tcp_reset_reply(packet) else {
        return Forwarded::default();
    };
    Forwarded {
        tun: vec![rst],
        sends: Vec::new(),
    }
}

/// TCP reset toward the host that sent `packet`. IPv4 and IPv6 both get one.
/// A refused IPv6 connection used to produce nothing, so the app retransmitted
/// until it gave up.
fn tcp_reset_reply(packet: &[u8]) -> Option<Vec<u8>> {
    match packet.first()? >> 4 {
        4 => tcp_reset_v4(packet),
        6 => tcp_reset_v6(packet),
        _ => None,
    }
}

fn tcp_reset_v4(packet: &[u8]) -> Option<Vec<u8>> {
    if packet.len() < 40 || packet.get(9) != Some(&6) {
        return None;
    }
    let ihl = usize::from(packet[0] & 0x0f) * 4;
    let tcp = packet.get(ihl..)?;
    let data_off = usize::from(tcp.get(12).copied().unwrap_or(0) >> 4) * 4;
    if ihl < 20 || data_off < 20 || tcp.len() < data_off {
        return None;
    }
    let seq = u32::from_be_bytes(tcp.get(4..8)?.try_into().ok()?);
    let ack = u32::from_be_bytes(tcp.get(8..12)?.try_into().ok()?);
    let flags = tcp[13];
    let payload_len = tcp.len() - data_off;
    let mut rst = vec![0_u8; 40];
    rst[0] = 0x45;
    rst[2..4].copy_from_slice(&40_u16.to_be_bytes());
    rst[8] = 64;
    rst[9] = 6;
    rst[12..16].copy_from_slice(packet.get(16..20)?);
    rst[16..20].copy_from_slice(packet.get(12..16)?);
    rst[20..22].copy_from_slice(tcp.get(2..4)?);
    rst[22..24].copy_from_slice(tcp.get(0..2)?);
    rst[32] = 0x50;
    write_reset_seq(&mut rst[20..], seq, ack, flags, payload_len);
    seal(&mut rst);
    Some(rst)
}

fn tcp_reset_v6(packet: &[u8]) -> Option<Vec<u8>> {
    if packet.len() < 60 || packet.get(6) != Some(&6) {
        return None;
    }
    let payload_len = usize::from(u16::from_be_bytes(packet.get(4..6)?.try_into().ok()?));
    if payload_len < 20 || packet.len() < 40 + payload_len {
        return None;
    }
    let tcp = &packet[40..40 + payload_len];
    let data_off = usize::from(tcp[12] >> 4) * 4;
    if data_off < 20 || tcp.len() < data_off {
        return None;
    }
    let seq = u32::from_be_bytes(tcp.get(4..8)?.try_into().ok()?);
    let ack = u32::from_be_bytes(tcp.get(8..12)?.try_into().ok()?);
    let flags = tcp[13];
    let segment_payload = tcp.len() - data_off;
    let mut rst = vec![0_u8; 60];
    rst[0] = 0x60;
    rst[4..6].copy_from_slice(&20_u16.to_be_bytes());
    rst[6] = 6;
    rst[7] = 64;
    rst[8..24].copy_from_slice(packet.get(24..40)?);
    rst[24..40].copy_from_slice(packet.get(8..24)?);
    rst[40..42].copy_from_slice(tcp.get(2..4)?);
    rst[42..44].copy_from_slice(tcp.get(0..2)?);
    rst[52] = 0x50;
    write_reset_seq(&mut rst[40..], seq, ack, flags, segment_payload);
    seal(&mut rst);
    Some(rst)
}

/// `tcp` is the TCP header. An incoming ACK is answered with RST using that
/// acknowledgment as the sequence. A SYN is answered with RST|ACK.
fn write_reset_seq(tcp: &mut [u8], seq: u32, ack: u32, flags: u8, payload_len: usize) {
    if (flags & 0x10) != 0 {
        tcp[4..8].copy_from_slice(&ack.to_be_bytes());
        tcp[13] = 0x04;
        return;
    }
    let syn = u32::from((flags & 0x02) != 0);
    let fin = u32::from((flags & 0x01) != 0);
    let ack_no = seq
        .wrapping_add(u32::try_from(payload_len).unwrap_or(0))
        .wrapping_add(syn)
        .wrapping_add(fin);
    tcp[8..12].copy_from_slice(&ack_no.to_be_bytes());
    tcp[13] = 0x14;
}

fn udp_idle(flow: &Flow, now_ms: i64) -> bool {
    !flow.tcp && now_ms.saturating_sub(flow.seen_ms) >= UDP_IDLE_MS
}

fn old_gen_idle(flow: &Flow, now_ms: i64) -> bool {
    now_ms.saturating_sub(flow.seen_ms) >= OLD_GEN_IDLE_MS
}

fn flow_is_live(sockets: &SocketSet<'static>, flow: &Flow, now_ms: i64, is_active: bool) -> bool {
    if !is_active && old_gen_idle(flow, now_ms) {
        return false;
    }
    if flow.tcp {
        return tcp_seat_held(sockets.get::<TcpSocket>(flow.handle), flow, now_ms);
    }
    let open = sockets.get::<UdpSocket>(flow.handle).is_open();
    if !is_active {
        return open;
    }
    open && !udp_idle(flow, now_ms)
}

/// `true` while this socket may still carry bytes the app or the peer wants.
///
/// A finished goodbye (`TIME_WAIT`, `CLOSING`, `LAST_ACK`, `Closed`) does not
/// hold one of the 256 seats. A half-close does, until it goes quiet. An
/// unfinished handshake does, until [`HANDSHAKE_IDLE_MS`] after install.
fn tcp_seat_held(socket: &TcpSocket, flow: &Flow, now_ms: i64) -> bool {
    match socket.state() {
        TcpState::Closed | TcpState::TimeWait | TcpState::Closing | TcpState::LastAck => false,
        TcpState::FinWait1 | TcpState::FinWait2 | TcpState::CloseWait => {
            now_ms.saturating_sub(flow.seen_ms) < HALF_CLOSE_IDLE_MS
        }
        TcpState::Established => true,
        TcpState::Listen | TcpState::SynSent | TcpState::SynReceived => {
            now_ms.saturating_sub(flow.opened_ms) < HANDSHAKE_IDLE_MS
        }
    }
}

/// A connection-opening SYN. SYN+ACK is the peer's reply, not a new seat.
fn tcp_syn_opens(packet: &[u8]) -> bool {
    let Some(flags) = tcp_flags(packet) else {
        return false;
    };
    flags & 0x02 != 0 && flags & 0x10 == 0
}

/// True when a TCP segment carries FIN (`0x01`) or RST (`0x04`).
fn tcp_fin_or_rst(packet: &[u8]) -> bool {
    tcp_flags(packet).is_some_and(|flags| flags & 0x05 != 0)
}

fn tcp_flags(packet: &[u8]) -> Option<u8> {
    let tcp = match packet.first().map(|byte| byte >> 4) {
        Some(4) => {
            let header = usize::from(packet[0] & 0x0f) * 4;
            packet.get(header..)
        }
        Some(6) => packet.get(40..),
        _ => None,
    };
    tcp.and_then(|tcp| tcp.get(13)).copied()
}

fn half_closed(state: TcpState) -> bool {
    matches!(
        state,
        TcpState::FinWait1 | TcpState::FinWait2 | TcpState::CloseWait
    )
}

fn handshake_open(state: TcpState) -> bool {
    matches!(
        state,
        TcpState::Listen | TcpState::SynSent | TcpState::SynReceived
    )
}
