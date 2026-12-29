//! Lightweight Linux native syscall wrappers avoiding periodic subprocess forks
//! (`lsattr`, `date +%z`, `ip`/`nft` polling) in `lockind`'s background loops.

#![allow(unsafe_code)]

use std::ffi::CString;
use std::fs::OpenOptions;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

/// `_IOR('f', 1, long)` on 64-bit Linux.
const FS_IOC_GETFLAGS: u64 = 0x8008_6601;
/// `FS_IMMUTABLE_FL` from `<linux/fs.h>`.
const FS_IMMUTABLE_FL: i32 = 0x0000_0010;
const O_NONBLOCK: i32 = 0x800;

const IN_NONBLOCK: i32 = 0x800;
const IN_CLOEXEC: i32 = 0x80000;
pub const IN_WATCH_MASK: u32 = 0x0000_0002 // IN_MODIFY
    | 0x0000_0004 // IN_ATTRIB
    | 0x0000_0008 // IN_CLOSE_WRITE
    | 0x0000_0040 // IN_MOVED_FROM
    | 0x0000_0080 // IN_MOVED_TO
    | 0x0000_0400 // IN_DELETE_SELF
    | 0x0000_0800; // IN_MOVE_SELF

const AF_NETLINK: i32 = 16;
const SOCK_RAW: i32 = 3;
const SOCK_NONBLOCK: i32 = 0x800;
const SOCK_CLOEXEC: i32 = 0x80000;

/// `NETLINK_ROUTE` protocol number.
pub const NETLINK_ROUTE: i32 = 0;
/// `NETLINK_NETFILTER` protocol number.
pub const NETLINK_NETFILTER: i32 = 12;
/// `RTMGRP_LINK | RTMGRP_IPV4_ROUTE | RTMGRP_IPV4_RULE | RTMGRP_IPV6_ROUTE`.
pub const RTNL_COEXIST_GROUPS: u32 = 0x1 | 0x40 | 0x80 | 0x400;
/// `1 << (NFNLGRP_NFTABLES - 1)` (`NFNLGRP_NFTABLES == 7`).
pub const NFNL_NFTABLES_GROUP: u32 = 1 << 6;

#[repr(C)]
struct LinuxTm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: isize,
    zone: *const i8,
}

unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
    fn time(tloc: *mut i64) -> i64;
    fn localtime_r(timep: *const i64, result: *mut LinuxTm) -> *mut LinuxTm;
    fn inotify_init1(flags: i32) -> i32;
    fn inotify_add_watch(fd: i32, pathname: *const i8, mask: u32) -> i32;
    fn read(fd: i32, buf: *mut std::ffi::c_void, count: usize) -> isize;
    fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    #[cfg(target_env = "gnu")]
    fn malloc_trim(pad: usize) -> i32;
    fn setgroups(size: usize, list: *const u32) -> i32;
    fn setgid(gid: u32) -> i32;
    fn setuid(uid: u32) -> i32;
}

/// Arranges for `cmd` to drop supplementary groups, then GID/UID, before `exec`.
pub fn command_drop_session_user(cmd: &mut Command, uid: u32, gid: u32) {
    // SAFETY: `pre_exec` runs in the child after fork; `drop_session_user` only
    // calls setgroups/setgid/setuid and does not allocate.
    unsafe {
        cmd.pre_exec(move || drop_session_user(uid, gid));
    }
}

/// Drops supplementary groups, then GID/UID, in a forked child before `exec`.
///
/// Must run while the child is still privileged: `setgroups` fails after `setuid`.
///
/// # Errors
/// Returns the OS error if any credential syscall fails.
pub fn drop_session_user(uid: u32, gid: u32) -> io::Result<()> {
    if uid == 0 {
        return Ok(());
    }
    // SAFETY: called in the child after fork, before exec; arguments are plain integers.
    let groups_rc = unsafe { setgroups(0, std::ptr::null()) };
    if groups_rc != 0 {
        return Err(io::Error::last_os_error());
    }
    if gid != 0 {
        // SAFETY: `setgid` takes a plain gid and runs before `setuid`.
        let gid_rc = unsafe { setgid(gid) };
        if gid_rc != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    // SAFETY: `setuid` takes a plain uid after groups and gid are dropped.
    let uid_rc = unsafe { setuid(uid) };
    if uid_rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Advises glibc to release freed heap arenas (e.g., after unloading idle ONNX sessions)
/// back to the OS so daemon RSS drops promptly.
pub fn trim_heap() {
    #[cfg(target_env = "gnu")]
    {
        // SAFETY: `malloc_trim(0)` takes a plain integer and has no pointer arguments.
        let _ = unsafe { malloc_trim(0) };
    }
}

/// Checks `FS_IMMUTABLE_FL` via `ioctl(FS_IOC_GETFLAGS)` without spawning `lsattr`.
/// Returns `None` if the path cannot be opened or the filesystem rejects the ioctl.
#[must_use]
pub fn fs_is_immutable(path: &Path) -> Option<bool> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(path)
        .ok()?;
    let mut flags: i64 = 0;
    // SAFETY: `file` owns the fd and `flags` is an 8-byte aligned writable buffer
    // (large enough for either 32-bit `int` or 64-bit `long` kernel writes).
    let rc = unsafe { ioctl(file.as_raw_fd(), FS_IOC_GETFLAGS, &raw mut flags) };
    if rc < 0 {
        return None;
    }
    Some((flags & i64::from(FS_IMMUTABLE_FL)) != 0)
}

/// Returns the host's local UTC offset in minutes via `localtime_r` (`tm_gmtoff`)
/// without spawning `date +%z`.
#[must_use]
pub fn local_utc_offset_minutes() -> i32 {
    // SAFETY: `time(null)` returns current epoch seconds; `localtime_r` writes into
    // our stack-allocated `LinuxTm` struct and returns null on error.
    unsafe {
        let now = time(std::ptr::null_mut());
        let mut tm = LinuxTm {
            sec: 0,
            min: 0,
            hour: 0,
            mday: 0,
            mon: 0,
            year: 0,
            wday: 0,
            yday: 0,
            isdst: 0,
            gmtoff: 0,
            zone: std::ptr::null(),
        };
        if localtime_r(&raw const now, &raw mut tm).is_null() {
            return 0;
        }
        i32::try_from(tm.gmtoff / 60).unwrap_or(0)
    }
}

/// Non-blocking Linux `inotify` watcher used to skip redundant SHA-256 passes when
/// protected binaries and config files have not been touched.
#[derive(Debug)]
pub struct InotifyWatch {
    fd: OwnedFd,
}

impl InotifyWatch {
    /// Opens a non-blocking `inotify` instance.
    #[must_use]
    pub fn open() -> Option<Self> {
        // SAFETY: `inotify_init1` takes only flag bits; negative return is an error.
        let raw = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
        if raw < 0 {
            return None;
        }
        // SAFETY: `raw` is a fresh owned fd returned by `inotify_init1`.
        Some(Self {
            fd: unsafe { OwnedFd::from_raw_fd(raw) },
        })
    }

    /// Registers `path` with [`IN_WATCH_MASK`].
    pub fn watch(&self, path: &Path) -> bool {
        let Ok(cpath) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `fd` is owned by `self`, `cpath` is NUL-terminated.
        let wd = unsafe { inotify_add_watch(self.fd.as_raw_fd(), cpath.as_ptr(), IN_WATCH_MASK) };
        wd >= 0
    }

    /// Drains all pending events non-blockingly and returns `true` if any event fired.
    #[must_use]
    pub fn drain_any(&self) -> bool {
        let mut buf = [0u8; 4096];
        let mut saw = false;
        loop {
            // SAFETY: `fd` is non-blocking and `buf` is a live writable stack buffer.
            let n = unsafe { read(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                saw = true;
                continue;
            }
            break;
        }
        saw
    }
}

/// Opens a non-blocking Netlink multicast monitor socket for `protocol` and `groups`.
///
/// # Errors
/// Returns an OS error if `socket` or `bind` fails.
pub fn open_netlink_monitor(protocol: i32, groups: u32) -> io::Result<OwnedFd> {
    // SAFETY: `socket()` has no pointer arguments.
    let raw = unsafe {
        socket(
            AF_NETLINK,
            SOCK_RAW | SOCK_NONBLOCK | SOCK_CLOEXEC,
            protocol,
        )
    };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a newly created descriptor owned by `fd`.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let mut addr = [0u8; 12];
    addr[0..2].copy_from_slice(&u16::try_from(AF_NETLINK).unwrap_or(0).to_ne_bytes());
    addr[8..12].copy_from_slice(&groups.to_ne_bytes());
    // SAFETY: `addr` is a 12-byte `sockaddr_nl` and `fd` is owned.
    let rc = unsafe {
        bind(
            fd.as_raw_fd(),
            addr.as_ptr(),
            u32::try_from(addr.len()).unwrap_or(0),
        )
    };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

/// Opens a non-blocking Netlink multicast monitor wrapped in a Tokio [`AsyncFd`].
///
/// # Errors
/// Returns an OS error if `socket`, `bind`, or `epoll` registration fails.
pub fn open_async_netlink_monitor(
    protocol: i32,
    groups: u32,
) -> io::Result<tokio::io::unix::AsyncFd<OwnedFd>> {
    let fd = open_netlink_monitor(protocol, groups)?;
    // SAFETY: `OwnedFd` uniquely owns the socket and keeps it valid until dropped.
    unsafe { tokio::io::unix::AsyncFd::register(fd) }.map_err(io::Error::other)
}

/// Drains all pending datagrams from a non-blocking Netlink socket.
/// Returns `true` if at least one datagram was drained.
pub fn drain_netlink(fd: &OwnedFd) -> bool {
    let mut buf = [0u8; 4096];
    let mut drained = false;
    loop {
        // SAFETY: `fd` is non-blocking and `buf` is a valid writable buffer.
        let n = unsafe { recv(fd.as_raw_fd(), buf.as_mut_ptr(), buf.len(), 0) };
        if n > 0 {
            drained = true;
            continue;
        }
        break;
    }
    drained
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_offset_is_plausible_and_matches_tm_layout() {
        assert_eq!(std::mem::size_of::<LinuxTm>(), 56);
        let offset = local_utc_offset_minutes();
        assert!((-720..=840).contains(&offset), "offset={offset}");
    }

    #[test]
    fn fs_is_immutable_reads_temp_file_without_spawning() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("probe.txt");
        std::fs::write(&file, b"hello").unwrap();
        // tmpfs may return ENOTTY (None); ext4/btrfs returns Some(false).
        if let Some(imm) = fs_is_immutable(&file) {
            assert!(!imm);
        }
    }

    #[test]
    fn inotify_watch_detects_file_modification_and_stays_quiet_when_idle() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("watched.bin");
        std::fs::write(&file, b"v1").unwrap();
        let watch = InotifyWatch::open().expect("inotify");
        assert!(watch.watch(&file));
        assert!(!watch.drain_any());
        std::fs::write(&file, b"v2").unwrap();
        assert!(watch.drain_any());
        assert!(!watch.drain_any());
    }
}
