#![allow(unsafe_code)]

//! Keep Lock-In control sockets on the physical interface. macOS has no `SO_MARK`.

use std::io;
use std::net::UdpSocket;
use std::os::fd::AsRawFd;

/// `IP_BOUND_IF` from `<netinet/in.h>`.
const IP_BOUND_IF: i32 = 25;
const IPPROTO_IP: i32 = 0;
const IPV6_BOUND_IF: i32 = 125;
const IPPROTO_IPV6: i32 = 41;

unsafe extern "C" {
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
    fn if_nametoindex(name: *const u8) -> u32;
}

/// Interface index for `name`, or 0 when the name is unknown.
#[must_use]
pub fn iface_index(name: &str) -> u32 {
    let mut buf = name.as_bytes().to_vec();
    buf.push(0);
    unsafe { if_nametoindex(buf.as_ptr()) }
}

/// First non-loopback, non-utun interface that is up.
#[must_use]
pub fn physical_iface() -> Option<(String, u32)> {
    let output = std::process::Command::new("route")
        .args(["-n", "get", "default"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let line = line.trim();
        if let Some(iface) = line.strip_prefix("interface:") {
            let name = iface.trim();
            if name.is_empty() || name.starts_with("utun") || name == "lo0" {
                continue;
            }
            let idx = iface_index(name);
            if idx != 0 {
                return Some((name.to_owned(), idx));
            }
        }
    }
    for candidate in ["en0", "en1", "en2"] {
        let idx = iface_index(candidate);
        if idx != 0 {
            return Some((candidate.to_owned(), idx));
        }
    }
    None
}

/// Bind `fd` to the physical interface so packets skip utun.
///
/// # Errors
/// Returns the Darwin errno when `setsockopt` fails or no physical iface exists.
pub fn bind_physical(fd: i32) -> io::Result<()> {
    let Some((_, idx)) = physical_iface() else {
        return Err(io::Error::other("no physical interface"));
    };
    bind_iface(fd, idx)
}

/// Bind `fd` to interface index `idx`.
///
/// # Errors
/// Returns the Darwin errno when `setsockopt` fails.
pub fn bind_iface(fd: i32, idx: u32) -> io::Result<()> {
    let value = idx.to_ne_bytes();
    let v4 = unsafe {
        setsockopt(
            fd,
            IPPROTO_IP,
            IP_BOUND_IF,
            value.as_ptr(),
            u32::try_from(value.len()).unwrap_or(4),
        )
    };
    if v4 == 0 {
        return Ok(());
    }
    let v6 = unsafe {
        setsockopt(
            fd,
            IPPROTO_IPV6,
            IPV6_BOUND_IF,
            value.as_ptr(),
            u32::try_from(value.len()).unwrap_or(4),
        )
    };
    if v6 == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// UDP socket bound to the physical interface.
///
/// # Errors
/// Bind or `IP_BOUND_IF` failure.
pub fn physical_udp() -> io::Result<UdpSocket> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    bind_physical(sock.as_raw_fd())?;
    sock.set_nonblocking(true)?;
    Ok(sock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_index_is_nonzero() {
        let name = if cfg!(target_os = "macos") {
            "lo0"
        } else {
            "lo"
        };
        assert_ne!(iface_index(name), 0);
    }
}
