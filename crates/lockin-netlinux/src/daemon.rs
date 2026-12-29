//! `lockind` decides whether to open the TUN. The default is off.
//!
//! `--net-carrier` is the only switch. It is not read from the environment.
//! While it is on, [`run_carrier`] pumps until the device errors or the
//! caller reports shutdown. Installing nftables, addresses, and DNS is
//! [`crate::apply::CarrierNet`], and only after this flag is on.

use std::io::{Read, Write};
use std::path::PathBuf;

use lockin_netcore::Session;

use crate::{CarrierLoop, LoopError};

/// Command-line switch. Absent means the process does not open `/dev/net/tun`.
pub const NET_CARRIER_FLAG: &str = "--net-carrier";

/// Whether this process may construct a [`CarrierLoop`] on a real TUN.
///
/// `enabled` defaults to false. `--net-carrier` is what turns it on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NetCarrier {
    pub enabled: bool,
}

impl NetCarrier {
    /// `--net-carrier` turns the carrier on. Every other argument leaves it off.
    #[must_use]
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let enabled = args.into_iter().any(|arg| arg.as_ref() == NET_CARRIER_FLAG);
        Self { enabled }
    }
}

/// `--net-carrier` plus the optional `--state-dir` the store is read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarrierConfig {
    pub carrier: NetCarrier,
    pub state_dir: Option<PathBuf>,
}

impl CarrierConfig {
    /// Parses the carrier switch and `--state-dir`. Other arguments are ignored.
    #[must_use]
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut enabled = false;
        let mut state_dir = None;
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let arg = arg.as_ref();
            if arg == NET_CARRIER_FLAG {
                enabled = true;
            } else if let Some(path) = arg.strip_prefix("--state-dir=") {
                state_dir = Some(PathBuf::from(path));
            } else if arg == "--state-dir" {
                state_dir = args.next().map(|path| PathBuf::from(path.as_ref()));
            }
        }
        Self {
            carrier: NetCarrier { enabled },
            state_dir,
        }
    }
}

/// Builds the loop only when `flag` is on. The off path drops `io` unread.
#[must_use]
pub fn start_carrier<T: Read + Write>(flag: NetCarrier, io: T) -> Option<CarrierLoop<T>> {
    if !flag.enabled {
        drop(io);
        return None;
    }
    Some(CarrierLoop::new(io))
}

/// Why [`run_carrier`] returned without an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarrierExit {
    /// The flag was off. The device was not read.
    Off,
    /// `shutdown` became true. `pumps` is how many packets were handled.
    Shutdown { pumps: u64 },
}

/// Pumps until `shutdown` is true or a read or write fails.
///
/// The off flag returns [`CarrierExit::Off`] and does not read `io`.
/// [`std::io::ErrorKind::Interrupted`] retries unless `shutdown` is set, so a
/// signal that interrupts the read can stop the loop.
///
/// # Errors
///
/// A read, write, or session error from [`CarrierLoop::pump_one`]. That ends
/// the run.
pub fn run_carrier<T, S, C>(
    flag: NetCarrier,
    io: T,
    session: &mut Session,
    uid: u32,
    app_id: &str,
    mut shutdown: S,
    mut now_unix_ms: C,
) -> Result<CarrierExit, LoopError>
where
    T: Read + Write,
    S: FnMut() -> bool,
    C: FnMut() -> i64,
{
    let Some(mut carrier) = start_carrier(flag, io) else {
        return Ok(CarrierExit::Off);
    };
    let mut pumps = 0u64;
    loop {
        if shutdown() {
            return Ok(CarrierExit::Shutdown { pumps });
        }
        match carrier.pump_one(session, uid, app_id, now_unix_ms()) {
            Ok(_) => pumps += 1,
            Err(LoopError::Io(err)) if err.kind() == std::io::ErrorKind::Interrupted => {
                if shutdown() {
                    return Ok(CarrierExit::Shutdown { pumps });
                }
            }
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor, Read, Write};

    use lockin_netcore::{PollSend, Session, SessionConfig, full_vpn_policy};
    use lockin_proto::commitment::v1::NetworkProtections;

    use super::*;
    use crate::Step;

    struct Boom;

    impl Read for Boom {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            panic!("flag off read the device");
        }
    }

    impl Write for Boom {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            panic!("flag off wrote the device");
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn session() -> Session {
        Session::open(SessionConfig {
            device_public_key: [7; 32],
            protections: NetworkProtections::default(),
            policy: full_vpn_policy(),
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
    fn the_carrier_flag_defaults_off_and_does_not_touch_io() {
        assert!(!NetCarrier::default().enabled);
        assert!(!NetCarrier::from_args(std::iter::empty::<&str>()).enabled);
        assert!(!NetCarrier::from_args(["lockind"]).enabled);
        assert!(!NetCarrier::from_args(["--help"]).enabled);
        assert!(NetCarrier::from_args(["--net-carrier"]).enabled);
        assert!(start_carrier(NetCarrier::default(), Boom).is_none());
        let parsed = CarrierConfig::from_args(["--net-carrier", "--state-dir", "/var/lib/lockin"]);
        assert!(parsed.carrier.enabled);
        assert_eq!(
            parsed.state_dir.as_deref(),
            Some(std::path::Path::new("/var/lib/lockin"))
        );
        assert!(CarrierConfig::from_args(["lockind"]).state_dir.is_none());
    }

    #[test]
    fn the_flag_on_pumps_a_cursor_instead_of_a_tun() {
        let mut session = session();
        session.block_uid(42);
        let packet = ipv4_icmp();
        let mut carrier = start_carrier(
            NetCarrier::from_args(["--net-carrier"]),
            Cursor::new(packet.to_vec()),
        )
        .expect("flag on");
        let pumped = carrier
            .pump_one(&mut session, 42, "lockind", 1)
            .expect("pump");
        assert_eq!(pumped.step, Step::Drop);
        assert_eq!(pumped.tun_written, 0);
        assert_eq!(pumped.poll, PollSend::Idle);
        assert_eq!(carrier.into_inner().into_inner().len(), packet.len());
    }

    #[test]
    fn a_read_error_stops_the_run_without_opening_a_tun() {
        let mut session = session();
        let err = run_carrier(
            NetCarrier { enabled: true },
            FailRead,
            &mut session,
            1,
            "lockind",
            || false,
            || 1,
        )
        .expect_err("first pump");
        assert!(matches!(err, LoopError::Io(ref io) if io.kind() == io::ErrorKind::BrokenPipe));
        assert_eq!(session.uid_byte_counts().counts.len(), 0);
    }

    struct FailRead;

    impl Read for FailRead {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "tun read failed"))
        }
    }

    impl Write for FailRead {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            panic!("the run wrote after a failed read");
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}
