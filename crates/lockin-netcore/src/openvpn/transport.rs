//! Transport layer framing for OpenVPN over UDP and TCP.

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TransportError {
    #[error("packet exceeds maximum transmission unit ({0} > {1})")]
    PacketTooLarge(usize, usize),
    #[error("incomplete packet framing")]
    IncompleteFraming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarrierProto {
    Udp,
    Tcp,
}

/// Stream framer for TCP transport.
///
/// In OpenVPN over TCP, each packet is preceded by a 16-bit big-endian length prefix.
#[derive(Debug, Default, Clone)]
pub struct TcpFramer {
    buffer: Vec<u8>,
}

impl TcpFramer {
    pub fn new() -> Self {
        Self { buffer: Vec::new() }
    }

    /// Pushes incoming TCP stream bytes into the reassembly buffer.
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// Pops the next complete OpenVPN packet from the buffer, if available.
    pub fn pop_packet(&mut self) -> Option<Vec<u8>> {
        if self.buffer.len() < 2 {
            return None;
        }
        let length = u16::from_be_bytes([self.buffer[0], self.buffer[1]]) as usize;
        let total_needed = 2 + length;
        if self.buffer.len() < total_needed {
            return None;
        }

        let packet = self.buffer[2..total_needed].to_vec();
        self.buffer.drain(..total_needed);
        Some(packet)
    }

    /// Frames an outbound packet with a 16-bit big-endian length prefix.
    pub fn frame_packet(payload: &[u8]) -> Result<Vec<u8>, TransportError> {
        if payload.len() > u16::MAX as usize {
            return Err(TransportError::PacketTooLarge(
                payload.len(),
                u16::MAX as usize,
            ));
        }
        let len_be = (payload.len() as u16).to_be_bytes();
        let mut out = Vec::with_capacity(2 + payload.len());
        out.extend_from_slice(&len_be);
        out.extend_from_slice(payload);
        Ok(out)
    }

    pub fn buffered_bytes(&self) -> usize {
        self.buffer.len()
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
    }
}

/// UDP framing helper.
#[derive(Debug, Clone, Copy)]
pub struct UdpFramer {
    mtu: usize,
}

impl UdpFramer {
    pub const DEFAULT_MTU: usize = 1500;

    pub fn new(mtu: usize) -> Self {
        Self { mtu }
    }

    pub fn frame_packet(&self, payload: &[u8]) -> Result<Vec<u8>, TransportError> {
        if payload.len() > self.mtu {
            return Err(TransportError::PacketTooLarge(payload.len(), self.mtu));
        }
        Ok(payload.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tcp_framer_single_packet() {
        let mut framer = TcpFramer::new();
        let framed = TcpFramer::frame_packet(b"hello openvpn").unwrap();
        assert_eq!(framed.len(), 2 + 13);

        framer.push_bytes(&framed);
        let extracted = framer.pop_packet().expect("packet present");
        assert_eq!(&extracted[..], b"hello openvpn");
        assert_eq!(framer.buffered_bytes(), 0);
    }

    #[test]
    fn test_tcp_framer_segmented_and_multiple_packets() {
        let mut framer = TcpFramer::new();
        let p1 = TcpFramer::frame_packet(b"first").unwrap();
        let p2 = TcpFramer::frame_packet(b"second").unwrap();

        // Push partial p1
        framer.push_bytes(&p1[..3]);
        assert_eq!(framer.pop_packet(), None);

        // Push rest of p1 and part of p2
        framer.push_bytes(&p1[3..]);
        framer.push_bytes(&p2[..2]);

        let extracted1 = framer.pop_packet().expect("p1 ready");
        assert_eq!(&extracted1[..], b"first");
        assert_eq!(framer.pop_packet(), None); // p2 not complete

        framer.push_bytes(&p2[2..]);
        let extracted2 = framer.pop_packet().expect("p2 ready");
        assert_eq!(&extracted2[..], b"second");
        assert_eq!(framer.buffered_bytes(), 0);
    }

    #[test]
    fn test_udp_framer_mtu_check() {
        let framer = UdpFramer::new(100);
        let valid = vec![0u8; 100];
        assert!(framer.frame_packet(&valid).is_ok());

        let invalid = vec![0u8; 101];
        assert_eq!(
            framer.frame_packet(&invalid).unwrap_err(),
            TransportError::PacketTooLarge(101, 100)
        );
    }
}
