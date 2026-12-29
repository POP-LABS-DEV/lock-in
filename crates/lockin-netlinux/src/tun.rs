#![allow(unsafe_code)]

//! Open `/dev/net/tun` and mark a carrier socket so it skips the policy route.
//!
//! Callers apply [`crate::host_setup`] themselves. This module does not run `ip` or `nft`.

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;

use crate::rules::{self, FWMARK};

/// `IFF_TUN | IFF_NO_PI`.
const IFF_TUN_NO_PI: i16 = 0x1001;

/// `_IOW('T', 202, int)` on Linux.
const TUNSETIFF: u64 = 0x4004_54ca;

const SOL_SOCKET: i32 = 1;
const SO_MARK: i32 = 36;

#[repr(C)]
struct IfReq {
    name: [u8; 16],
    flags: i16,
    _pad: [u8; 22],
}

impl IfReq {
    fn new(name: &str) -> io::Result<Self> {
        if !rules::valid_ifname(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "interface name must be 1-15 letters, digits, '.' '_' or '-'",
            ));
        }
        let mut slot = [0u8; 16];
        slot[..name.len()].copy_from_slice(name.as_bytes());
        Ok(Self {
            name: slot,
            flags: IFF_TUN_NO_PI,
            _pad: [0; 22],
        })
    }
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;
const O_NONBLOCK: i32 = 0o4000;

/// A packet device with no 4-byte packet-info header.
#[derive(Debug)]
pub struct Tun {
    file: std::fs::File,
    name: String,
}

impl Tun {
    /// Opens `/dev/net/tun` and binds `name`. Needs `CAP_NET_ADMIN`. Does not assign an address.
    ///
    /// # Errors
    ///
    /// Invalid name, missing device node, or a refused ioctl.
    pub fn open(name: &str) -> io::Result<Self> {
        let mut req = IfReq::new(name)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/net/tun")?;
        // SAFETY: `file` is the tun fd from this open, and `req` is a live IfReq.
        let rc = unsafe { ioctl(file.as_raw_fd(), TUNSETIFF, &raw mut req) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        let end = req
            .name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(req.name.len());
        let name = String::from_utf8_lossy(&req.name[..end]).into_owned();
        Ok(Self { file, name })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Reads one raw IP packet through a shared reference (usable inside `tokio::io::unix::AsyncFd`).
    ///
    /// # Errors
    /// Returns an IO error (including `WouldBlock` when non-blocking) on read failure.
    pub fn read_packet_ref(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut f = &self.file;
        f.read(buf)
    }

    /// Writes one raw IP packet through a shared reference (usable inside `tokio::io::unix::AsyncFd`).
    ///
    /// # Errors
    /// Returns an IO error (including `WouldBlock` when non-blocking) on write failure.
    pub fn write_packet_ref(&self, packet: &[u8]) -> io::Result<usize> {
        let mut f = &self.file;
        f.write(packet)
    }

    /// # Errors
    ///
    /// The read was interrupted or the device is gone.
    pub fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }

    /// # Errors
    ///
    /// The write was interrupted or the device is gone.
    pub fn write_packet(&mut self, packet: &[u8]) -> io::Result<usize> {
        self.file.write(packet)
    }

    /// Switches the TUN descriptor to non-blocking mode for `tokio::io::unix::AsyncFd`.
    ///
    /// # Errors
    /// Returns an OS error if `fcntl` fails.
    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        let fd = self.file.as_raw_fd();
        // SAFETY: `fd` is owned by `self.file`.
        let flags = unsafe { fcntl(fd, F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        let next = if nonblocking {
            flags | O_NONBLOCK
        } else {
            flags & !O_NONBLOCK
        };
        // SAFETY: `fd` is owned by `self.file`.
        let rc = unsafe { fcntl(fd, F_SETFL, next) };
        if rc < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

impl AsRawFd for Tun {
    fn as_raw_fd(&self) -> std::os::fd::RawFd {
        self.file.as_raw_fd()
    }
}

impl std::os::fd::AsFd for Tun {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl Read for Tun {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read_packet(buf)
    }
}

impl Write for Tun {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_packet(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `SO_MARK` = [`FWMARK`] so the policy rule leaves this socket on the main table.
///
/// # Errors
///
/// The fd is not a socket, or the kernel rejected the option.
pub fn set_fwmark(fd: i32) -> io::Result<()> {
    let mark = FWMARK.to_ne_bytes();
    // SAFETY: `mark` is a live 4-byte option value. The caller owns `fd`.
    let rc = unsafe { setsockopt(fd, SOL_SOCKET, SO_MARK, mark.as_ptr(), 4) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tun_request_matches_linux_iow() {
        assert_eq!(TUNSETIFF, 0x4004_54ca);
        assert_eq!(IFF_TUN_NO_PI, 0x1001);
        assert_eq!(std::mem::size_of::<IfReq>(), 40);
        assert_eq!(SO_MARK, 36);
        assert_eq!(FWMARK.to_ne_bytes(), 0x4c49u32.to_ne_bytes());
    }

    #[test]
    fn open_rejects_a_bad_name_before_touching_the_device() {
        let err = Tun::open("lock in").expect_err("space");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(Tun::open("").is_err());
    }
}
