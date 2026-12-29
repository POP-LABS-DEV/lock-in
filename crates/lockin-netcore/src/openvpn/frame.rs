//! OpenVPN packet framing, opcodes, and anti-replay sliding window.

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("packet too short: {0} bytes")]
    PacketTooShort(usize),
    #[error("unknown opcode: {0}")]
    UnknownOpcode(u8),
    #[error("replay detected: packet id {0}")]
    ReplayDetected(u32),
    #[error("invalid key id: {0}")]
    InvalidKeyId(u8),
}

/// OpenVPN protocol opcodes (5-bit value).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Opcode {
    ControlHardResetClientV1 = 1,
    ControlHardResetServerV1 = 2,
    ControlSoftResetV1 = 3,
    ControlV1 = 4,
    AckV1 = 5,
    DataV1 = 6,
    ControlHardResetClientV2 = 7,
    ControlHardResetServerV2 = 8,
    DataV2 = 9,
    ControlHardResetClientV3 = 10,
    ControlWkcV1 = 11,
}

impl Opcode {
    pub fn from_u8(value: u8) -> Result<Self, FrameError> {
        match value {
            1 => Ok(Self::ControlHardResetClientV1),
            2 => Ok(Self::ControlHardResetServerV1),
            3 => Ok(Self::ControlSoftResetV1),
            4 => Ok(Self::ControlV1),
            5 => Ok(Self::AckV1),
            6 => Ok(Self::DataV1),
            7 => Ok(Self::ControlHardResetClientV2),
            8 => Ok(Self::ControlHardResetServerV2),
            9 => Ok(Self::DataV2),
            10 => Ok(Self::ControlHardResetClientV3),
            11 => Ok(Self::ControlWkcV1),
            other => Err(FrameError::UnknownOpcode(other)),
        }
    }

    pub fn to_u8(self) -> u8 {
        self as u8
    }

    /// Parses the 1-byte OpenVPN header: `[7..3] = Opcode`, `[2..0] = Key ID`.
    pub fn parse_header(byte: u8) -> Result<(Self, u8), FrameError> {
        let op_val = (byte >> 3) & 0x1F;
        let key_id = byte & 0x07;
        let opcode = Self::from_u8(op_val)?;
        Ok((opcode, key_id))
    }

    /// Encodes opcode and key_id into a single byte.
    pub fn encode_header(self, key_id: u8) -> u8 {
        ((self.to_u8() & 0x1F) << 3) | (key_id & 0x07)
    }
}

/// Anti-replay sliding window of 128 packets.
///
/// Uses two `u64` words to store a 128-bit bitmap of recently received packet IDs.
#[derive(Debug, Clone)]
pub struct AntiReplayWindow {
    max_packet_id: u32,
    window: [u64; 2],
    initialized: bool,
}

impl Default for AntiReplayWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl AntiReplayWindow {
    pub fn new() -> Self {
        Self {
            max_packet_id: 0,
            window: [0; 2],
            initialized: false,
        }
    }

    /// Verifies if `packet_id` is fresh and marks it in the bitmap.
    ///
    /// Returns `true` if accepted, `false` if replayed or too old.
    pub fn check_and_update(&mut self, packet_id: u32) -> bool {
        if !self.initialized {
            self.initialized = true;
            self.max_packet_id = packet_id;
            self.window[0] = 1; // Mark bit 0
            return true;
        }

        if packet_id > self.max_packet_id {
            let diff = packet_id - self.max_packet_id;
            if diff >= 128 {
                self.window = [1, 0];
            } else if diff >= 64 {
                let shift = diff - 64;
                self.window[1] = self.window[0] << shift;
                self.window[0] = 1;
            } else {
                // diff < 64
                self.window[1] = (self.window[1] << diff) | (self.window[0] >> (64 - diff));
                self.window[0] = (self.window[0] << diff) | 1;
            }
            self.max_packet_id = packet_id;
            true
        } else {
            let diff = self.max_packet_id - packet_id;
            if diff >= 128 {
                return false; // Beyond sliding window
            }
            let word = (diff / 64) as usize;
            let bit = diff % 64;
            if (self.window[word] & (1 << bit)) != 0 {
                return false; // Already seen (duplicate/replay)
            }
            self.window[word] |= 1 << bit;
            true
        }
    }

    pub fn max_packet_id(&self) -> u32 {
        self.max_packet_id
    }
}

/// OpenVPN Data Channel packet version 2 (`P_DATA_V2`).
///
/// Format:
/// - 1 byte Opcode / Key ID
/// - 3 bytes Peer ID (big-endian)
/// - 4 bytes Packet ID (big-endian)
/// - 16-byte AEAD Auth Tag
/// - Variable length ciphertext
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPacketV2 {
    pub key_id: u8,
    pub peer_id: [u8; 3],
    pub packet_id: u32,
    pub tag: [u8; 16],
    pub ciphertext: Vec<u8>,
}

impl DataPacketV2 {
    pub const HEADER_LEN: usize = 1 + 3 + 4 + 16; // 24 bytes

    pub fn parse(bytes: &[u8]) -> Result<Self, FrameError> {
        if bytes.len() < Self::HEADER_LEN {
            return Err(FrameError::PacketTooShort(bytes.len()));
        }
        let (opcode, key_id) = Opcode::parse_header(bytes[0])?;
        if opcode != Opcode::DataV2 {
            return Err(FrameError::UnknownOpcode(opcode.to_u8()));
        }
        let mut peer_id = [0u8; 3];
        peer_id.copy_from_slice(&bytes[1..4]);

        let packet_id = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);

        let mut tag = [0u8; 16];
        tag.copy_from_slice(&bytes[8..24]);

        let ciphertext = bytes[24..].to_vec();

        Ok(Self {
            key_id,
            peer_id,
            packet_id,
            tag,
            ciphertext,
        })
    }

    pub fn serialize(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::HEADER_LEN + self.ciphertext.len());
        out.push(Opcode::DataV2.encode_header(self.key_id));
        out.extend_from_slice(&self.peer_id);
        out.extend_from_slice(&self.packet_id.to_be_bytes());
        out.extend_from_slice(&self.tag);
        out.extend_from_slice(&self.ciphertext);
        out
    }
}

/// OpenVPN Control Packet (`P_CONTROL_V1`, `P_ACK_V1`, resets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlPacket {
    pub opcode: Opcode,
    pub key_id: u8,
    pub session_id: [u8; 8],
    pub packet_id: u32,
    pub acks: Vec<u32>,
    pub remote_session_id: Option<[u8; 8]>,
    pub payload: Vec<u8>,
}

impl ControlPacket {
    pub fn new(opcode: Opcode, key_id: u8, session_id: [u8; 8], packet_id: u32) -> Self {
        Self {
            opcode,
            key_id,
            session_id,
            packet_id,
            acks: Vec::new(),
            remote_session_id: None,
            payload: Vec::new(),
        }
    }

    pub fn serialize(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(self.opcode.encode_header(self.key_id));
        out.extend_from_slice(&self.session_id);

        let ack_count = self.acks.len() as u8;
        out.push(ack_count);
        for ack in &self.acks {
            out.extend_from_slice(&ack.to_be_bytes());
        }
        if ack_count > 0
            && let Some(rem_id) = self.remote_session_id
        {
            out.extend_from_slice(&rem_id);
        }

        if self.opcode != Opcode::AckV1 {
            out.extend_from_slice(&self.packet_id.to_be_bytes());
            out.extend_from_slice(&self.payload);
        }
        out
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, FrameError> {
        if bytes.len() < 9 {
            return Err(FrameError::PacketTooShort(bytes.len()));
        }
        let (opcode, key_id) = Opcode::parse_header(bytes[0])?;
        let mut session_id = [0u8; 8];
        session_id.copy_from_slice(&bytes[1..9]);

        let mut offset = 9;
        if offset >= bytes.len() {
            return Ok(Self {
                opcode,
                key_id,
                session_id,
                packet_id: 0,
                acks: Vec::new(),
                remote_session_id: None,
                payload: Vec::new(),
            });
        }

        let ack_count = bytes[offset] as usize;
        offset += 1;

        let mut acks = Vec::with_capacity(ack_count);
        for _ in 0..ack_count {
            if offset + 4 > bytes.len() {
                return Err(FrameError::PacketTooShort(bytes.len()));
            }
            let ack = u32::from_be_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]);
            acks.push(ack);
            offset += 4;
        }

        let mut remote_session_id = None;
        if ack_count > 0 && offset + 8 <= bytes.len() {
            let mut rem = [0u8; 8];
            rem.copy_from_slice(&bytes[offset..offset + 8]);
            remote_session_id = Some(rem);
            offset += 8;
        }

        let mut packet_id = 0;
        let payload = if opcode != Opcode::AckV1 && offset + 4 <= bytes.len() {
            packet_id = u32::from_be_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]);
            offset += 4;
            bytes[offset..].to_vec()
        } else {
            Vec::new()
        };

        Ok(Self {
            opcode,
            key_id,
            session_id,
            packet_id,
            acks,
            remote_session_id,
            payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_opcode_header_encoding_and_parsing() {
        let header = Opcode::DataV2.encode_header(3);
        let (opcode, key_id) = Opcode::parse_header(header).expect("valid header");
        assert_eq!(opcode, Opcode::DataV2);
        assert_eq!(key_id, 3);
    }

    #[test]
    fn test_anti_replay_window_sequential() {
        let mut window = AntiReplayWindow::new();
        assert!(window.check_and_update(1));
        assert!(window.check_and_update(2));
        assert!(window.check_and_update(3));
        assert_eq!(window.max_packet_id(), 3);
    }

    #[test]
    fn test_anti_replay_window_duplicate_and_old() {
        let mut window = AntiReplayWindow::new();
        assert!(window.check_and_update(100));
        assert!(window.check_and_update(99));
        assert!(window.check_and_update(98));

        // Duplicate
        assert!(!window.check_and_update(99));
        assert!(!window.check_and_update(100));

        // Advance to 300
        assert!(window.check_and_update(300));
        // 98 is now diff = 202 >= 128, must be rejected
        assert!(!window.check_and_update(98));

        // 250 is diff = 50 < 128, should be accepted
        assert!(window.check_and_update(250));
        // duplicate 250 rejected
        assert!(!window.check_and_update(250));
    }

    #[test]
    fn test_data_packet_v2_roundtrip() {
        let pkt = DataPacketV2 {
            key_id: 1,
            peer_id: [0x12, 0x34, 0x56],
            packet_id: 42,
            tag: [0xAA; 16],
            ciphertext: vec![1, 2, 3, 4, 5],
        };
        let bytes = pkt.serialize();
        let parsed = DataPacketV2::parse(&bytes).expect("parse ok");
        assert_eq!(pkt, parsed);
    }

    #[test]
    fn test_control_packet_roundtrip() {
        let mut ctrl = ControlPacket::new(Opcode::ControlV1, 0, [1, 2, 3, 4, 5, 6, 7, 8], 10);
        ctrl.acks = vec![1, 2];
        ctrl.remote_session_id = Some([8, 7, 6, 5, 4, 3, 2, 1]);
        ctrl.payload = b"TLS ClientHello".to_vec();

        let bytes = ctrl.serialize();
        let parsed = ControlPacket::parse(&bytes).expect("parse ok");
        assert_eq!(ctrl, parsed);
    }
}
