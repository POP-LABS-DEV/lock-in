#![allow(unsafe_code)]

//! Socket attribution via libproc, not `/proc`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Owning process for one packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketOwner {
    pub uid: u32,
    pub pid: u32,
    pub app_id: String,
}

const CACHE_TTL: Duration = Duration::from_secs(30);
const CACHE_CAP: usize = 1024;

#[derive(Debug, Clone)]
struct CachedOwner {
    owner: PacketOwner,
    stored_at: Instant,
}

/// Best-effort cache of recent 5-tuples to bundle ids.
#[derive(Debug, Default)]
pub struct SocketOwnerCache {
    by_tuple: HashMap<(u16, u16, u32), CachedOwner>,
}

impl SocketOwnerCache {
    /// Resolves a packet using cached rows, then libproc.
    #[must_use]
    pub fn resolve_packet(&mut self, packet: &[u8]) -> PacketOwner {
        if let Some(owner) = self.lookup_cached(packet) {
            return owner;
        }
        if let Some(owner) = live_owner(packet) {
            if let Some(key) = tuple_key(packet) {
                self.insert(key, owner.clone());
            }
            return owner;
        }
        PacketOwner {
            uid: 0,
            pid: 0,
            app_id: String::new(),
        }
    }

    fn lookup_cached(&self, packet: &[u8]) -> Option<PacketOwner> {
        let key = tuple_key(packet)?;
        let row = self.by_tuple.get(&key)?;
        if row.stored_at.elapsed() > CACHE_TTL {
            return None;
        }
        Some(row.owner.clone())
    }

    /// Inserts a row for tests and for a later libproc sweep.
    pub fn remember(&mut self, src_port: u16, dst_port: u16, dst: u32, owner: PacketOwner) {
        self.insert((src_port, dst_port, dst), owner);
    }

    fn insert(&mut self, key: (u16, u16, u32), owner: PacketOwner) {
        self.evict();
        self.by_tuple.insert(
            key,
            CachedOwner {
                owner,
                stored_at: Instant::now(),
            },
        );
    }

    fn evict(&mut self) {
        self.by_tuple
            .retain(|_, row| row.stored_at.elapsed() <= CACHE_TTL);
        if self.by_tuple.len() < CACHE_CAP {
            return;
        }
        if let Some(oldest) = self
            .by_tuple
            .iter()
            .min_by_key(|(_, row)| row.stored_at)
            .map(|(key, _)| *key)
        {
            self.by_tuple.remove(&oldest);
        }
    }
}

/// Parses one `proc_pidinfo` socket row used by tests.
#[must_use]
pub fn owner_from_libproc_row(pid: u32, uid: u32, bundle_id: &str) -> PacketOwner {
    PacketOwner {
        uid,
        pid,
        app_id: bundle_id.to_owned(),
    }
}

/// Local TCP/UDP port from a `socket_fdinfo` blob. Used by tests.
#[must_use]
pub fn local_port_from_socket_fdinfo(buf: &[u8]) -> Option<u16> {
    const SIZE: usize = 792;
    const KIND_OFF: usize = 256;
    const LPORT_OFF: usize = 268;
    if buf.len() < SIZE {
        return None;
    }
    let kind = i32::from_ne_bytes(buf[KIND_OFF..KIND_OFF + 4].try_into().ok()?);
    if kind != 1 && kind != 2 {
        return None;
    }
    let raw = i32::from_ne_bytes(buf[LPORT_OFF..LPORT_OFF + 4].try_into().ok()?);
    Some(u16::from_be(raw as u16))
}

fn tuple_key(packet: &[u8]) -> Option<(u16, u16, u32)> {
    if packet.len() < 24 || packet[0] >> 4 != 4 {
        return None;
    }
    let ihl = usize::from(packet[0] & 0x0f) * 4;
    if ihl < 20 || packet.len() < ihl + 4 {
        return None;
    }
    let src = u16::from_be_bytes([packet[ihl], packet[ihl + 1]]);
    let dst = u16::from_be_bytes([packet[ihl + 2], packet[ihl + 3]]);
    let dest_ip = u32::from_be_bytes(packet[16..20].try_into().ok()?);
    Some((src, dst, dest_ip))
}

fn live_owner(packet: &[u8]) -> Option<PacketOwner> {
    #[cfg(target_os = "macos")]
    {
        live_owner_macos(packet)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = packet;
        None
    }
}

#[cfg(target_os = "macos")]
fn live_owner_macos(packet: &[u8]) -> Option<PacketOwner> {
    let key = tuple_key(packet)?;
    proc_owner_for_port(key.0)
}

#[cfg(target_os = "macos")]
fn proc_owner_for_port(src_port: u16) -> Option<PacketOwner> {
    let pids = list_pids()?;
    for pid in pids {
        if pid <= 0 {
            continue;
        }
        if let Some(owner) = pid_owns_port(pid as u32, src_port) {
            return Some(owner);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn list_pids() -> Option<Vec<i32>> {
    unsafe extern "C" {
        fn proc_listallpids(buffer: *mut i32, buffersize: i32) -> i32;
    }
    let mut buf = vec![0i32; 4096];
    let n = unsafe { proc_listallpids(buf.as_mut_ptr(), (buf.len() * 4) as i32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    Some(buf)
}

#[cfg(target_os = "macos")]
fn pid_owns_port(pid: u32, src_port: u16) -> Option<PacketOwner> {
    unsafe extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut u8, buffersize: i32) -> i32;
        fn proc_pidfdinfo(pid: i32, fd: i32, flavor: i32, buffer: *mut u8, buffersize: i32) -> i32;
    }
    const PROC_PIDLISTFDS: i32 = 1;
    const PROC_PIDFDSOCKETINFO: i32 = 3;
    const PROX_FDTYPE_SOCKET: u32 = 2;
    const FDINFO: usize = 8;
    const SOCKINFO: usize = 792;
    let mut fds = vec![0u8; FDINFO * 1024];
    let n = unsafe {
        proc_pidinfo(
            pid as i32,
            PROC_PIDLISTFDS,
            0,
            fds.as_mut_ptr(),
            fds.len() as i32,
        )
    };
    if n <= 0 {
        return None;
    }
    let count = (n as usize) / FDINFO;
    for i in 0..count {
        let off = i * FDINFO;
        let fd = i32::from_ne_bytes(fds[off..off + 4].try_into().ok()?);
        let fdtype = u32::from_ne_bytes(fds[off + 4..off + 8].try_into().ok()?);
        if fdtype != PROX_FDTYPE_SOCKET || fd < 0 {
            continue;
        }
        let mut info = vec![0u8; SOCKINFO];
        let got = unsafe {
            proc_pidfdinfo(
                pid as i32,
                fd,
                PROC_PIDFDSOCKETINFO,
                info.as_mut_ptr(),
                SOCKINFO as i32,
            )
        };
        if got < SOCKINFO as i32 {
            continue;
        }
        let Some(port) = local_port_from_socket_fdinfo(&info) else {
            continue;
        };
        if port != src_port {
            continue;
        }
        let uid = uid_from_socket_fdinfo(&info)
            .or_else(|| pid_uid(pid))
            .unwrap_or(0);
        let path = pid_path(pid).unwrap_or_default();
        let app_id = bundle_id_from_path(&path).unwrap_or(path);
        return Some(PacketOwner { uid, pid, app_id });
    }
    None
}

fn uid_from_socket_fdinfo(buf: &[u8]) -> Option<u32> {
    // socket_fdinfo.psi.soi_stat.vst_uid sits at offset 24+16 = 40.
    if buf.len() < 44 {
        return None;
    }
    Some(u32::from_ne_bytes(buf[40..44].try_into().ok()?))
}

#[cfg(target_os = "macos")]
fn pid_path(pid: u32) -> Option<String> {
    unsafe extern "C" {
        fn proc_pidpath(pid: i32, buffer: *mut u8, buffersize: u32) -> i32;
    }
    let mut buf = vec![0u8; 4096];
    let n = unsafe { proc_pidpath(pid as i32, buf.as_mut_ptr(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    String::from_utf8(buf).ok()
}

#[cfg(target_os = "macos")]
fn pid_uid(pid: u32) -> Option<u32> {
    #[repr(C)]
    struct ProcBsdInfo {
        pbi_flags: u32,
        pbi_status: u32,
        pbi_xstatus: u32,
        pbi_pid: u32,
        pbi_ppid: u32,
        pbi_uid: u32,
        _rest: [u8; 200],
    }
    unsafe extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut u8, buffersize: i32) -> i32;
    }
    let mut info = ProcBsdInfo {
        pbi_flags: 0,
        pbi_status: 0,
        pbi_xstatus: 0,
        pbi_pid: 0,
        pbi_ppid: 0,
        pbi_uid: 0,
        _rest: [0; 200],
    };
    const PROC_PIDTBSDINFO: i32 = 3;
    let n = unsafe {
        proc_pidinfo(
            pid as i32,
            PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            std::mem::size_of::<ProcBsdInfo>() as i32,
        )
    };
    if n <= 0 { None } else { Some(info.pbi_uid) }
}

/// Maps `/Applications/Foo.app/Contents/MacOS/Foo` to a bundle id.
/// Prefers `CFBundleIdentifier` from the app `Info.plist`.
#[must_use]
pub fn bundle_id_from_path(path: &str) -> Option<String> {
    let marker = ".app/";
    let idx = path.find(marker)?;
    let app_root = format!("{}.app", &path[..idx]);
    if let Some(id) = bundle_id_from_plist(&app_root) {
        return Some(id);
    }
    let app = path[..idx].rsplit('/').next()?;
    if app.is_empty() {
        return None;
    }
    Some(format!(
        "app.{}",
        app.to_ascii_lowercase().replace(' ', "-")
    ))
}

fn bundle_id_from_plist(app_root: &str) -> Option<String> {
    let plist = format!("{app_root}/Contents/Info.plist");
    let output = std::process::Command::new("defaults")
        .args(["read", &plist, "CFBundleIdentifier"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if id.is_empty() { None } else { Some(id) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libproc_row_keeps_bundle_id() {
        let owner = owner_from_libproc_row(42, 501, "com.google.Chrome");
        assert_eq!(owner.app_id, "com.google.Chrome");
        assert_eq!(owner.uid, 501);
    }

    #[test]
    fn cache_returns_remembered_owner() {
        let mut cache = SocketOwnerCache::default();
        let mut pkt = vec![0u8; 28];
        pkt[0] = 0x45;
        pkt[16..20].copy_from_slice(&[1, 1, 1, 1]);
        pkt[20] = 0x12;
        pkt[21] = 0x34;
        pkt[22] = 0x01;
        pkt[23] = 0xbb;
        cache.remember(
            0x1234,
            443,
            u32::from_be_bytes([1, 1, 1, 1]),
            owner_from_libproc_row(9, 501, "com.apple.Safari"),
        );
        let owner = cache.resolve_packet(&pkt);
        assert_eq!(owner.app_id, "com.apple.Safari");
    }

    #[test]
    fn socket_fdinfo_reads_network_order_local_port() {
        let mut buf = vec![0u8; 792];
        buf[256..260].copy_from_slice(&2i32.to_ne_bytes());
        let port: u16 = 0x1234;
        buf[268..272].copy_from_slice(&(i32::from(port.to_be())).to_ne_bytes());
        assert_eq!(local_port_from_socket_fdinfo(&buf), Some(0x1234));
        buf[256..260].copy_from_slice(&3i32.to_ne_bytes());
        assert_eq!(local_port_from_socket_fdinfo(&buf), None);
    }

    #[test]
    fn bundle_id_from_applications_path() {
        let id = bundle_id_from_path("/Applications/Safari.app/Contents/MacOS/Safari");
        assert!(id.is_some());
        let id = id.unwrap();
        assert!(id == "com.apple.Safari" || id.starts_with("app."), "{id}");
    }
}
