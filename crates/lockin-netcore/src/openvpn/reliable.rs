//! Reliable ACK and retransmission engine for OpenVPN control channel packets.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};
use thiserror::Error;

use super::frame::{ControlPacket, Opcode};

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ReliableError {
    #[error("maximum retransmission attempts ({0}) exceeded on packet id {1}")]
    MaxRetriesExceeded(usize, u32),
}

const INITIAL_RTO: Duration = Duration::from_millis(1000);
const MAX_RTO: Duration = Duration::from_millis(16000);
const MAX_RETRIES: usize = 5;

#[derive(Debug, Clone)]
struct InflightPacket {
    packet: ControlPacket,
    #[allow(dead_code)]
    first_sent: Instant,
    last_sent: Instant,
    current_rto: Duration,
    retries: usize,
}

/// State machine managing reliable transmission of control packets over UDP/TCP.
#[derive(Debug)]
pub struct ReliableControlEngine {
    session_id: [u8; 8],
    remote_session_id: Option<[u8; 8]>,
    next_local_packet_id: u32,
    expected_remote_packet_id: u32,

    /// Outgoing inflight packets keyed by packet_id.
    inflight: BTreeMap<u32, InflightPacket>,

    /// Incoming ACKs that need to be delivered to the remote peer.
    pending_outgoing_acks: Vec<u32>,

    /// Stashed out-of-order remote packets waiting for missing sequence numbers.
    out_of_order_stash: BTreeMap<u32, Vec<u8>>,

    /// Complete in-order payloads ready for the TLS stack.
    ready_inbound_payloads: VecDeque<Vec<u8>>,
}

impl ReliableControlEngine {
    pub fn new(session_id: [u8; 8]) -> Self {
        Self {
            session_id,
            remote_session_id: None,
            next_local_packet_id: 0,
            expected_remote_packet_id: 0,
            inflight: BTreeMap::new(),
            pending_outgoing_acks: Vec::new(),
            out_of_order_stash: BTreeMap::new(),
            ready_inbound_payloads: VecDeque::new(),
        }
    }

    pub fn set_remote_session_id(&mut self, id: [u8; 8]) {
        self.remote_session_id = Some(id);
    }

    pub fn remote_session_id(&self) -> Option<[u8; 8]> {
        self.remote_session_id
    }

    /// Initialize sequence numbers after the OpenVPN hard-reset exchange.
    /// Reset packets use packet id zero but are outside the reliable TLS
    /// payload stream, whose first packet id is one in each direction.
    pub fn establish_after_hard_reset(&mut self, remote_session_id: [u8; 8]) {
        self.remote_session_id = Some(remote_session_id);
        self.next_local_packet_id = 1;
        self.expected_remote_packet_id = 1;
        self.inflight.remove(&0);
        self.pending_outgoing_acks.clear();
        self.pending_outgoing_acks.push(0);
        self.out_of_order_stash.clear();
        self.ready_inbound_payloads.clear();
    }

    /// Queues a new outbound control packet (assigning monotonic packet ID).
    pub fn enqueue_outbound(
        &mut self,
        opcode: Opcode,
        key_id: u8,
        payload: Vec<u8>,
        now: Instant,
    ) -> ControlPacket {
        let packet_id = self.next_local_packet_id;
        self.next_local_packet_id = self.next_local_packet_id.wrapping_add(1);

        let mut pkt = ControlPacket::new(opcode, key_id, self.session_id, packet_id);
        pkt.payload = payload;

        // Piggyback any pending ACKs
        if !self.pending_outgoing_acks.is_empty() {
            pkt.acks = std::mem::take(&mut self.pending_outgoing_acks);
            pkt.remote_session_id = self.remote_session_id;
        }

        self.inflight.insert(
            packet_id,
            InflightPacket {
                packet: pkt.clone(),
                first_sent: now,
                last_sent: now,
                current_rto: INITIAL_RTO,
                retries: 0,
            },
        );

        pkt
    }

    /// Handles an incoming control packet: absorbs ACKs, queues reply ACK,
    /// and orders payload into the inbound queue.
    pub fn handle_inbound(&mut self, pkt: ControlPacket) {
        if self.remote_session_id.is_none() {
            self.remote_session_id = Some(pkt.session_id);
        }

        // Process remote ACKs for our inflight packets
        for ack in &pkt.acks {
            self.inflight.remove(ack);
        }

        // If it's pure ACK, we don't acknowledge it
        if pkt.opcode == Opcode::AckV1 {
            return;
        }

        // Acknowledge this packet
        self.pending_outgoing_acks.push(pkt.packet_id);

        // In-order reassembly
        if pkt.packet_id == self.expected_remote_packet_id {
            self.ready_inbound_payloads.push_back(pkt.payload);
            self.expected_remote_packet_id = self.expected_remote_packet_id.wrapping_add(1);

            // Check if subsequent packets can now be unstashed
            while let Some(payload) = self
                .out_of_order_stash
                .remove(&self.expected_remote_packet_id)
            {
                self.ready_inbound_payloads.push_back(payload);
                self.expected_remote_packet_id = self.expected_remote_packet_id.wrapping_add(1);
            }
        } else if pkt.packet_id > self.expected_remote_packet_id {
            // Stash for later
            self.out_of_order_stash.insert(pkt.packet_id, pkt.payload);
        }
    }

    /// Generates an explicit `P_ACK_V1` packet if there are unpiggybacked ACKs pending.
    pub fn generate_explicit_ack_if_needed(&mut self, key_id: u8) -> Option<ControlPacket> {
        if self.pending_outgoing_acks.is_empty() {
            return None;
        }
        let acks = std::mem::take(&mut self.pending_outgoing_acks);
        let mut ack_pkt = ControlPacket::new(Opcode::AckV1, key_id, self.session_id, 0);
        ack_pkt.acks = acks;
        ack_pkt.remote_session_id = self.remote_session_id;
        Some(ack_pkt)
    }

    /// Checks for expired retransmission timers and returns packets that need re-sending.
    pub fn check_retransmits(&mut self, now: Instant) -> Result<Vec<ControlPacket>, ReliableError> {
        let mut to_resend = Vec::new();
        for (pid, inflight) in self.inflight.iter_mut() {
            if now.duration_since(inflight.last_sent) >= inflight.current_rto {
                if inflight.retries >= MAX_RETRIES {
                    return Err(ReliableError::MaxRetriesExceeded(MAX_RETRIES, *pid));
                }
                inflight.retries += 1;
                inflight.last_sent = now;
                inflight.current_rto = (inflight.current_rto * 2).min(MAX_RTO);
                to_resend.push(inflight.packet.clone());
            }
        }
        Ok(to_resend)
    }

    /// Pops the next in-order inbound payload.
    pub fn pop_inbound_payload(&mut self) -> Option<Vec<u8>> {
        self.ready_inbound_payloads.pop_front()
    }

    pub fn inflight_count(&self) -> usize {
        self.inflight.len()
    }

    /// Returns the next packet ID that will be assigned.
    pub fn next_packet_id(&self) -> u32 {
        self.next_local_packet_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reliable_queue_and_ack() {
        let now = Instant::now();
        let mut engine = ReliableControlEngine::new([1, 2, 3, 4, 5, 6, 7, 8]);

        let pkt1 = engine.enqueue_outbound(Opcode::ControlV1, 0, b"Hello 1".to_vec(), now);
        assert_eq!(pkt1.packet_id, 0);
        assert_eq!(engine.inflight_count(), 1);

        let pkt2 = engine.enqueue_outbound(Opcode::ControlV1, 0, b"Hello 2".to_vec(), now);
        assert_eq!(pkt2.packet_id, 1);
        assert_eq!(engine.inflight_count(), 2);

        // Receive ACK for 0
        let mut ack_pkt = ControlPacket::new(Opcode::AckV1, 0, [9; 8], 0);
        ack_pkt.acks = vec![0];
        engine.handle_inbound(ack_pkt);

        assert_eq!(engine.inflight_count(), 1);
    }

    #[test]
    fn test_in_order_reassembly() {
        let mut engine = ReliableControlEngine::new([1; 8]);

        // Receive packet 1 first (out-of-order)
        let mut p1 = ControlPacket::new(Opcode::ControlV1, 0, [2; 8], 1);
        p1.payload = b"Packet 1".to_vec();
        engine.handle_inbound(p1);

        assert_eq!(engine.pop_inbound_payload(), None); // Packet 0 not arrived yet

        // Receive packet 0
        let mut p0 = ControlPacket::new(Opcode::ControlV1, 0, [2; 8], 0);
        p0.payload = b"Packet 0".to_vec();
        engine.handle_inbound(p0);

        // Both 0 and 1 are now delivered in order!
        assert_eq!(engine.pop_inbound_payload().unwrap(), b"Packet 0");
        assert_eq!(engine.pop_inbound_payload().unwrap(), b"Packet 1");
        assert_eq!(engine.pop_inbound_payload(), None);
    }

    #[test]
    fn test_retransmit_exponential_backoff() {
        let now = Instant::now();
        let mut engine = ReliableControlEngine::new([1; 8]);
        engine.enqueue_outbound(Opcode::ControlV1, 0, b"data".to_vec(), now);

        // Not expired yet at now + 500ms
        let resends = engine
            .check_retransmits(now + Duration::from_millis(500))
            .unwrap();
        assert_eq!(resends.len(), 0);

        // Expired at now + 1001ms
        let resends = engine
            .check_retransmits(now + Duration::from_millis(1001))
            .unwrap();
        assert_eq!(resends.len(), 1);
        assert_eq!(resends[0].packet_id, 0);
    }
}
