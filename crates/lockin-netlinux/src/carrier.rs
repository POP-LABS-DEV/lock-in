//! One read from a TUN-shaped `Read`/`Write`, then [`Session`](lockin_netcore::Session).
//!
//! `lockind` builds this loop only with `--net-carrier`. Tests pass a
//! [`std::io::Cursor`], not `/dev/net/tun`.

use std::io::{self, Read, Write};

use lockin_netcore::{PollSend, Session};

use crate::{Step, on_tun_packet, poll_carrier};

/// What one pump did. Carrier datagrams stay here so the caller can mark a socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pump {
    pub step: Step,
    pub poll: PollSend,
    /// Bytes written back on the TUN side. Only [`Step::WriteTun`] writes.
    pub tun_written: usize,
}

#[derive(Debug)]
pub enum LoopError {
    Io(io::Error),
    Session(lockin_netcore::Error),
}

impl std::fmt::Display for LoopError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Session(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for LoopError {}

impl From<io::Error> for LoopError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<lockin_netcore::Error> for LoopError {
    fn from(err: lockin_netcore::Error) -> Self {
        Self::Session(err)
    }
}

/// Reads one packet, filters it as `uid`, then polls the carrier.
pub struct CarrierLoop<T> {
    io: T,
    packet: Vec<u8>,
    scratch: Vec<u8>,
}

impl<T: Read + Write> CarrierLoop<T> {
    #[must_use]
    pub fn new(io: T) -> Self {
        Self {
            io,
            packet: vec![0; 2048],
            scratch: vec![0; 2048],
        }
    }

    #[must_use]
    pub fn into_inner(self) -> T {
        self.io
    }

    /// # Errors
    ///
    /// A closed read, a short scratch buffer, or whatever [`on_tun_packet`] returns.
    pub fn pump_one(
        &mut self,
        session: &mut Session,
        uid: u32,
        app_id: &str,
        now_unix_ms: i64,
    ) -> Result<Pump, LoopError> {
        let n = self.io.read(&mut self.packet)?;
        if n == 0 {
            return Err(LoopError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "tun read closed",
            )));
        }
        let step = on_tun_packet(
            session,
            uid,
            app_id,
            &self.packet[..n],
            now_unix_ms,
            &mut self.scratch,
        )?;
        let tun_written = if let Step::WriteTun { len } = step {
            self.io.write_all(&self.scratch[..len])?;
            len
        } else {
            0
        };
        let poll = poll_carrier(session, now_unix_ms, &mut self.scratch)?;
        Ok(Pump {
            step,
            poll,
            tun_written,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use lockin_netcore::{PollSend, Session, SessionConfig, full_vpn_policy};
    use lockin_proto::commitment::v1::NetworkProtections;
    use lockin_proto::network::v1::{NetworkPolicy, UnresolvedAction};

    use super::*;
    use crate::Step;

    fn session() -> Session {
        let mut policy: NetworkPolicy = full_vpn_policy();
        policy.unresolved = i32::from(UnresolvedAction::Allow);
        Session::open(SessionConfig {
            device_public_key: [7; 32],
            protections: NetworkProtections::default(),
            policy,
        })
    }

    /// 20-byte IPv4 header, protocol ICMP, dest 1.1.1.1.
    fn ipv4_icmp() -> [u8; 20] {
        let mut packet = [0u8; 20];
        packet[0] = 0x45;
        packet[3] = 20;
        packet[8] = 64;
        packet[9] = 1;
        packet[12] = 10;
        packet[13] = 7;
        packet[15] = 2;
        packet[16] = 1;
        packet[17] = 1;
        packet[18] = 1;
        packet[19] = 1;
        packet
    }

    #[test]
    fn cursor_loop_feeds_the_packet_uid_to_the_session() {
        let mut session = session();
        session.block_uid(42);
        let packet = ipv4_icmp();

        let mut blocked = CarrierLoop::new(Cursor::new(packet.to_vec()));
        let dropped = blocked
            .pump_one(&mut session, 42, "blocked", 1)
            .expect("pump");
        assert_eq!(dropped.step, Step::Drop);
        assert_eq!(dropped.tun_written, 0);
        assert_eq!(dropped.poll, PollSend::Idle);
        assert_eq!(blocked.into_inner().into_inner().len(), packet.len());

        let mut open = CarrierLoop::new(Cursor::new(packet.to_vec()));
        let other = open.pump_one(&mut session, 7, "app", 2).expect("pump");
        assert_eq!(other.poll, PollSend::Idle);
        assert_eq!(other.tun_written, 0);

        let counts = session.uid_byte_counts();
        assert!(
            counts.counts.iter().all(|row| row.uid != 42),
            "a blocked uid is dropped before the byte counter"
        );
        let row = counts
            .counts
            .iter()
            .find(|row| row.uid == 7)
            .expect("uid 7 was passed into Session");
        let bytes = u64::try_from(packet.len()).expect("packet fits");
        assert_eq!(row.allowed_bytes + row.dropped_bytes, bytes);
    }

    #[test]
    fn empty_read_does_not_call_the_session() {
        let mut session = session();
        let mut loop_ = CarrierLoop::new(Cursor::new(Vec::<u8>::new()));
        let err = loop_.pump_one(&mut session, 1, "app", 1).expect_err("eof");
        assert!(matches!(err, LoopError::Io(_)));
        assert_eq!(session.uid_byte_counts().counts, Vec::new());
    }
}
