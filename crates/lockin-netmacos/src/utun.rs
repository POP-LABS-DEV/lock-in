#![allow(unsafe_code)]

//! Open a Darwin `utun` device through the kernel control socket.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};

/// Failure opening or configuring utun.
#[derive(Debug)]
pub struct UtunError {
    pub message: String,
}

impl std::fmt::Display for UtunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UtunError {}

impl From<io::Error> for UtunError {
    fn from(err: io::Error) -> Self {
        Self {
            message: err.to_string(),
        }
    }
}

/// Open utun handle. Reads and writes include the 4-byte address family prefix.
#[derive(Debug)]
pub struct Utun {
    file: File,
    pub name: String,
}

const PF_SYSTEM: i32 = 32;
const SOCK_DGRAM: i32 = 2;
const SYSPROTO_CONTROL: i32 = 2;
const AF_SYSTEM: u8 = 32;
const AF_SYS_CONTROL: u16 = 2;
const UTUN_OPT_IFNAME: i32 = 2;
const CTLIOCGINFO: u64 = 0xc064_4e03;
const SYSPROTO_CONTROL_NAME: &[u8] = b"com.apple.net.utun_control\0";

#[repr(C)]
struct CtlInfo {
    ctl_id: u32,
    ctl_name: [u8; 96],
}

#[repr(C)]
struct SockaddrCtl {
    sc_len: u8,
    sc_family: u8,
    ss_sysaddr: u16,
    sc_id: u32,
    sc_unit: u32,
    sc_reserved: [u32; 5],
}

unsafe extern "C" {
    fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
    fn ioctl(fd: i32, request: u64, ...) -> i32;
    fn connect(fd: i32, addr: *const SockaddrCtl, len: u32) -> i32;
    fn getsockopt(fd: i32, level: i32, name: i32, value: *mut u8, len: *mut u32) -> i32;
    fn close(fd: i32) -> i32;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;
const O_NONBLOCK: i32 = 4;

impl Utun {
    /// Opens `utunN` for `unit` (1-based). Unit 0 asks the kernel for a free unit.
    ///
    /// # Errors
    /// Returns [`UtunError`] when the control socket cannot be opened. Needs root
    /// or the `com.apple.developer.networking.vpn.api` entitlement.
    pub fn open(unit: u32) -> Result<Self, UtunError> {
        let fd = unsafe { socket(PF_SYSTEM, SOCK_DGRAM, SYSPROTO_CONTROL) };
        if fd < 0 {
            return Err(UtunError {
                message: format!("utun socket: {}", io::Error::last_os_error()),
            });
        }
        let mut info = CtlInfo {
            ctl_id: 0,
            ctl_name: [0; 96],
        };
        info.ctl_name[..SYSPROTO_CONTROL_NAME.len()].copy_from_slice(SYSPROTO_CONTROL_NAME);
        if unsafe { ioctl(fd, CTLIOCGINFO, &raw mut info) } < 0 {
            let err = io::Error::last_os_error();
            unsafe { close(fd) };
            return Err(UtunError {
                message: format!("CTLIOCGINFO: {err}"),
            });
        }
        let addr = SockaddrCtl {
            sc_len: std::mem::size_of::<SockaddrCtl>() as u8,
            sc_family: AF_SYSTEM,
            ss_sysaddr: AF_SYS_CONTROL,
            sc_id: info.ctl_id,
            sc_unit: unit,
            sc_reserved: [0; 5],
        };
        if unsafe {
            connect(
                fd,
                &raw const addr,
                std::mem::size_of::<SockaddrCtl>() as u32,
            )
        } < 0
        {
            let err = io::Error::last_os_error();
            unsafe { close(fd) };
            return Err(UtunError {
                message: format!("utun connect: {err}"),
            });
        }
        let mut name_buf = [0u8; 32];
        let mut name_len = name_buf.len() as u32;
        if unsafe {
            getsockopt(
                fd,
                SYSPROTO_CONTROL,
                UTUN_OPT_IFNAME,
                name_buf.as_mut_ptr(),
                &raw mut name_len,
            )
        } < 0
        {
            let err = io::Error::last_os_error();
            unsafe { close(fd) };
            return Err(UtunError {
                message: format!("UTUN_OPT_IFNAME: {err}"),
            });
        }
        let name = String::from_utf8_lossy(&name_buf)
            .trim_end_matches('\0')
            .to_owned();
        let flags = unsafe { fcntl(fd, F_GETFL, 0) };
        if flags >= 0 {
            let _ = unsafe { fcntl(fd, F_SETFL, flags | O_NONBLOCK) };
        }
        let file = unsafe { File::from_raw_fd(fd) };
        Ok(Self { file, name })
    }

    /// Reads one utun frame. The first four bytes are the address family.
    ///
    /// # Errors
    /// IO error from the utun fd.
    pub fn read_packet(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }

    /// Writes one IP packet, prefixing the Darwin address-family header.
    ///
    /// # Errors
    /// IO error from the utun fd.
    pub fn write_ip_packet(&mut self, packet: &[u8]) -> io::Result<usize> {
        if packet.is_empty() {
            return Ok(0);
        }
        let family: u32 = if packet[0] >> 4 == 6 { 30 } else { 2 }; // AF_INET6 / AF_INET
        let mut frame = Vec::with_capacity(4 + packet.len());
        frame.extend_from_slice(&family.to_be_bytes());
        frame.extend_from_slice(packet);
        self.file.write(&frame)
    }

    #[must_use]
    pub fn as_raw_fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }
}

/// Assign `10.7.0.2` / peer `10.7.0.1`, bring the iface up, and capture IPv4.
///
/// # Errors
/// `ifconfig` or `route` failure.
pub fn configure_iface(name: &str) -> Result<(), UtunError> {
    if !crate::pf::valid_ifname(name) {
        return Err(UtunError {
            message: "unsafe utun name".to_owned(),
        });
    }
    run_cmd(
        "ifconfig",
        &[name, "inet", crate::TUN_ADDR, crate::DNS_ADDR, "up"],
    )?;
    // Split default so the physical default stays for IP_BOUND_IF sockets.
    let _ = run_cmd("route", &["delete", "-net", "0.0.0.0/1"]);
    let _ = run_cmd("route", &["delete", "-net", "128.0.0.0/1"]);
    run_cmd("route", &["add", "-net", "0.0.0.0/1", "-interface", name])?;
    run_cmd("route", &["add", "-net", "128.0.0.0/1", "-interface", name])?;
    // Capture IPv6 so it cannot leak around utun.
    run_cmd(
        "ifconfig",
        &[name, "inet6", "fd00:107:0::2", "prefixlen", "128"],
    )?;
    let _ = run_cmd("route", &["delete", "-inet6", "-net", "::/1"]);
    let _ = run_cmd("route", &["delete", "-inet6", "-net", "8000::/1"]);
    run_cmd(
        "route",
        &["add", "-inet6", "-net", "::/1", "-interface", name],
    )?;
    run_cmd(
        "route",
        &["add", "-inet6", "-net", "8000::/1", "-interface", name],
    )?;
    Ok(())
}

/// Point system DNS at the tunnel resolver and remember the previous servers.
///
/// # Errors
/// `networksetup` / `scutil` failure.
pub fn apply_tunnel_dns(state_dir: &std::path::Path) -> Result<(), UtunError> {
    let previous = current_dns_servers();
    let _ = std::fs::write(state_dir.join("mac-dns-backup.txt"), previous.join("\n"));
    set_dns_servers(&[crate::DNS_ADDR])
}

/// Restore DNS saved by [`apply_tunnel_dns`].
pub fn restore_tunnel_dns(state_dir: &std::path::Path) {
    let path = state_dir.join("mac-dns-backup.txt");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let servers: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    if servers.is_empty() {
        let _ = set_dns_servers(&[]);
    } else {
        let _ = set_dns_servers(&servers);
    }
    let _ = std::fs::remove_file(path);
}

/// Drop Lock-In split routes. Does not touch unrelated routes.
pub fn teardown_iface_routes() {
    let _ = run_cmd("route", &["delete", "-net", "0.0.0.0/1"]);
    let _ = run_cmd("route", &["delete", "-net", "128.0.0.0/1"]);
    let _ = run_cmd("route", &["delete", "-inet6", "-net", "::/1"]);
    let _ = run_cmd("route", &["delete", "-inet6", "-net", "8000::/1"]);
}

fn current_dns_servers() -> Vec<String> {
    let output = std::process::Command::new("scutil")
        .arg("--dns")
        .output()
        .ok();
    let Some(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut servers = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("nameserver[")
            && let Some((_, addr)) = rest.split_once(':')
        {
            let addr = addr.trim();
            if !addr.is_empty() && addr != crate::DNS_ADDR && !servers.iter().any(|s| s == addr) {
                servers.push(addr.to_owned());
            }
        }
    }
    servers
}

fn set_dns_servers(servers: &[&str]) -> Result<(), UtunError> {
    let services = std::process::Command::new("networksetup")
        .arg("-listallnetworkservices")
        .output()
        .map_err(UtunError::from)?;
    let text = String::from_utf8_lossy(&services.stdout);
    for line in text.lines().skip(1) {
        let name = line.trim();
        if name.is_empty() || name.starts_with('*') {
            continue;
        }
        let mut cmd = std::process::Command::new("networksetup");
        cmd.args(["-setdnsservers", name]);
        if servers.is_empty() {
            cmd.arg("empty");
        } else {
            cmd.args(servers);
        }
        let _ = cmd.status();
    }
    Ok(())
}

fn run_cmd(bin: &str, args: &[&str]) -> Result<(), UtunError> {
    let out = std::process::Command::new(bin)
        .args(args)
        .output()
        .map_err(UtunError::from)?;
    if out.status.success() {
        Ok(())
    } else {
        Err(UtunError {
            message: format!(
                "{bin} {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr)
            ),
        })
    }
}

/// Strips the 4-byte utun address-family prefix.
#[must_use]
pub fn strip_af_prefix(frame: &[u8]) -> &[u8] {
    if frame.len() > 4 { &frame[4..] } else { &[] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_prefix_drops_af_header() {
        let frame = [0, 0, 0, 2, 0x45, 0, 0, 20];
        assert_eq!(strip_af_prefix(&frame), &[0x45, 0, 0, 20]);
        assert_eq!(strip_af_prefix(&[0, 0]), &[] as &[u8]);
    }

    #[test]
    #[ignore = "opening utun needs root"]
    fn open_utun_requires_root() {
        let tun = Utun::open(0);
        assert!(tun.is_ok(), "{tun:?}");
    }
}
