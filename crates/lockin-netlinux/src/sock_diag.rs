//! Netlink `SOCK_DIAG` / `INET_DIAG` lookup and `/proc/<pid>/fd` inode cache.
//!
//! [`SocketDiag`] is the seam an eBPF `cgroup/connect` hook can replace later.
//! This pass only ships the netlink backend. Callers never scan `/proc/net`.

#![allow(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{self, Read};
use std::net::IpAddr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};

/// One flow, in the order the packet was sent (source is local).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FlowKey {
    pub proto: u8,
    pub src: IpAddr,
    pub src_port: u16,
    pub dst: IpAddr,
    pub dst_port: u16,
}

/// What the cache asks the backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SocketQuery {
    /// Full 5-tuple. TCP uses this on every uncached packet and on every SYN.
    Exact(FlowKey),
    /// Local port only. The DNS sink still has nothing but the client port.
    SourcePort { proto: u8, src_port: u16 },
}

/// A kernel answer. `Absent` means the diag query ran and the socket was not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SocketHit {
    Found { uid: u32, inode: u64 },
    Absent,
}

/// Backend that maps a socket query to `(uid, inode)`.
///
/// An eBPF connect hook can implement this later. Callers stay on [`SocketQuery`].
pub(crate) trait SocketDiag: Send {
    /// # Errors
    ///
    /// The netlink socket is missing or the kernel did not answer in time.
    fn lookup(&mut self, query: &SocketQuery) -> io::Result<SocketHit>;
}

/// Process identity that does not include the command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProcInfo {
    pub binary_name: Option<String>,
    pub comm: Option<String>,
    pub cgroup: String,
}

/// `inode → pid`, plus a per-pid snapshot. Command lines are a separate call
/// so desktop apps and CLI tools never read `/proc/<pid>/cmdline`.
pub(crate) trait ProcLookup: Send {
    fn pid_for_inode(&mut self, inode: u64) -> Option<u32>;
    fn pid_for_inode_uid(&mut self, inode: u64, _uid: Option<u32>) -> Option<u32> {
        self.pid_for_inode(inode)
    }
    fn inspect(&mut self, pid: u32) -> Option<ProcInfo>;
    fn cmdline(&mut self, pid: u32) -> Vec<String>;
}

/// Clock the sticky cache uses. Tests inject their own so grace does not sleep.
pub(crate) trait MonoNow: Send {
    fn now(&self) -> std::time::Instant;
}

const AF_NETLINK: i32 = 16;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0x8_0000;
const NETLINK_SOCK_DIAG: i32 = 4;
const SOL_SOCKET: i32 = 1;
const SO_RCVTIMEO: i32 = 20;
const AF_INET: u8 = 2;
const AF_INET6: u8 = 10;
const SOCK_DIAG_BY_FAMILY: u16 = 20;
const NLM_F_REQUEST: u16 = 0x01;
const NLM_F_DUMP: u16 = 0x300;
const NLMSG_ERROR: u16 = 0x02;
const NLMSG_DONE: u16 = 0x03;
const IPPROTO_UDP: u8 = 17;

unsafe extern "C" {
    fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn connect(fd: i32, addr: *const u8, len: u32) -> i32;
    fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
}

/// Live `INET_DIAG` socket. One socket and receive buffer are reused for every lookup.
pub struct NetlinkDiag {
    fd: Option<OwnedFd>,
    seq: u32,
    rx_buf: Vec<u8>,
}

impl NetlinkDiag {
    /// Opens `NETLINK_SOCK_DIAG`. A failure leaves lookups returning an error
    /// so the cache can still serve a sticky owner.
    #[must_use]
    pub fn open() -> Self {
        match open_diag_socket() {
            Ok(fd) => Self {
                fd: Some(fd),
                seq: 1,
                rx_buf: vec![0_u8; 65_536],
            },
            Err(err) => {
                tracing::warn!(%err, "SOCK_DIAG socket unavailable");
                Self {
                    fd: None,
                    seq: 1,
                    rx_buf: Vec::new(),
                }
            }
        }
    }

    fn raw(&self) -> io::Result<i32> {
        self.fd
            .as_ref()
            .map(AsRawFd::as_raw_fd)
            .ok_or_else(|| io::Error::other("SOCK_DIAG socket unavailable"))
    }
}

impl SocketDiag for NetlinkDiag {
    fn lookup(&mut self, query: &SocketQuery) -> io::Result<SocketHit> {
        match *query {
            SocketQuery::Exact(flow) => self.exact(flow),
            SocketQuery::SourcePort { proto, src_port } => self.by_port(proto, src_port),
        }
    }
}

impl NetlinkDiag {
    fn exact(&mut self, flow: FlowKey) -> io::Result<SocketHit> {
        let fd = self.raw()?;
        let family = family_of(flow.src);
        let id = diag_sockid(flow);
        let payload = inet_diag_request(family, flow.proto, Some(id));
        let msgs = self.transact(fd, NLM_F_REQUEST, &payload, false)?;
        first_hit(&msgs).map_or(Ok(SocketHit::Absent), Ok)
    }

    fn by_port(&mut self, proto: u8, src_port: u16) -> io::Result<SocketHit> {
        // The sink only sees the client port. Dump that protocol and keep the
        // socket whose local port matches. Exact 5-tuple lookup cannot see a
        // wildcard UDP bind, so the packet path calls this only as a UDP fallback.
        for family in [AF_INET, AF_INET6] {
            let payload = inet_diag_request(family, proto, None);
            let fd = self.raw()?;
            let msgs = self.transact(fd, NLM_F_REQUEST | NLM_F_DUMP, &payload, true)?;
            if let Some(hit) = hit_with_sport(&msgs, src_port) {
                return Ok(hit);
            }
        }
        Ok(SocketHit::Absent)
    }

    fn transact(
        &mut self,
        fd: i32,
        flags: u16,
        payload: &[u8],
        dump: bool,
    ) -> io::Result<Vec<RawMsg>> {
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        let packet = nlmsg(SOCK_DIAG_BY_FAMILY, flags, seq, payload);
        // SAFETY: `packet` is a live buffer and `fd` is the owned netlink socket.
        let sent = unsafe { send(fd, packet.as_ptr(), packet.len(), 0) };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        if self.rx_buf.len() < 65_536 {
            self.rx_buf.resize(65_536, 0);
        }
        let mut out = Vec::new();
        loop {
            // SAFETY: `rx_buf` is a writable buffer and `fd` is the owned socket.
            let n = unsafe { recv(fd, self.rx_buf.as_mut_ptr(), self.rx_buf.len(), 0) };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            let n = usize::try_from(n).unwrap_or(0);
            let mut saw_done = false;
            let mut saw_reply = false;
            for msg in parse_nlmsgs(&self.rx_buf[..n]) {
                if msg.seq != seq && msg.seq != 0 {
                    continue;
                }
                if msg.ty == NLMSG_ERROR {
                    let code = msg_errno(&msg.payload).unwrap_or(-1);
                    if code == 0 {
                        continue;
                    }
                    if code == -2 {
                        return Ok(out);
                    }
                    return Err(io::Error::from_raw_os_error(-code));
                }
                if msg.ty == NLMSG_DONE {
                    saw_done = true;
                    continue;
                }
                if msg.ty == SOCK_DIAG_BY_FAMILY {
                    saw_reply = true;
                    out.push(msg);
                }
            }
            if dump {
                if saw_done {
                    return Ok(out);
                }
            } else if saw_reply || saw_done {
                return Ok(out);
            }
            if n == 0 {
                return Ok(out);
            }
        }
    }
}

const HOT_PID_CAP: usize = 32;
const INODE_CACHE_CAP: usize = 16_384;
const PROC_INFO_TTL: Duration = Duration::from_secs(15);
const MISSING_INODE_TTL: Duration = Duration::from_secs(2);
const FULL_SCAN_MIN_GAP: Duration = Duration::from_millis(1_000);

/// `inode → pid` from `/proc/<pid>/fd`, using hot-PID MRU probing, UID filtering,
/// early exit on match, short-lived metadata/negative caching, and scan rate-limiting
/// so new connections do not rescan thousands of `/proc` entries synchronously.
#[derive(Debug, Default)]
pub struct LiveProcs {
    inodes: HashMap<u64, u32>,
    hot_pids: VecDeque<u32>,
    proc_info: HashMap<u32, (Instant, ProcInfo)>,
    cmdlines: HashMap<u32, (Instant, Vec<String>)>,
    missing: HashMap<u64, Instant>,
    last_full_scan: Option<Instant>,
}

impl ProcLookup for LiveProcs {
    fn pid_for_inode(&mut self, inode: u64) -> Option<u32> {
        self.pid_for_inode_uid(inode, None)
    }

    fn pid_for_inode_uid(&mut self, inode: u64, uid: Option<u32>) -> Option<u32> {
        if let Some(pid) = self.inodes.get(&inode).copied() {
            self.promote_hot(pid);
            return Some(pid);
        }
        let now = Instant::now();
        if self
            .missing
            .get(&inode)
            .is_some_and(|at| now.saturating_duration_since(*at) < MISSING_INODE_TTL)
        {
            return None;
        }
        // 1. Hot-PID fast path: browsers and active daemons own almost all new sockets.
        let hot_snapshot: Vec<u32> = self.hot_pids.iter().copied().collect();
        let mut dead_hot = Vec::new();
        for pid in &hot_snapshot {
            if let Some(target_uid) = uid {
                match proc_dir_uid(*pid) {
                    Some(pid_uid) if pid_uid == target_uid => {}
                    Some(_) => continue,
                    None => {
                        dead_hot.push(*pid);
                        continue;
                    }
                }
            }
            match self.scan_pid_fds(*pid, inode) {
                PidScan::Found => {
                    self.promote_hot(*pid);
                    return Some(*pid);
                }
                PidScan::Scanned => {}
                PidScan::Gone => dead_hot.push(*pid),
            }
        }
        if !dead_hot.is_empty() {
            self.hot_pids.retain(|p| !dead_hot.contains(p));
        }

        // 2. Targeted full /proc scan, rate-limited and filtered by UID, stopping on match.
        if self
            .last_full_scan
            .is_some_and(|at| now.saturating_duration_since(at) < FULL_SCAN_MIN_GAP)
        {
            return None;
        }
        self.last_full_scan = Some(now);
        if let Some(pid) = self.rescan_for(inode, uid, &hot_snapshot) {
            self.promote_hot(pid);
            return Some(pid);
        }
        if self.missing.len() >= 1024 {
            self.missing
                .retain(|_, at| now.saturating_duration_since(*at) < MISSING_INODE_TTL);
        }
        self.missing.insert(inode, now);
        None
    }

    fn inspect(&mut self, pid: u32) -> Option<ProcInfo> {
        let now = Instant::now();
        if let Some((at, info)) = self.proc_info.get(&pid)
            && now.saturating_duration_since(*at) < PROC_INFO_TTL
        {
            return Some(info.clone());
        }
        let binary_name = exe_basename(pid);
        let comm = read_comm(pid);
        if binary_name.is_none() && comm.is_none() {
            self.proc_info.remove(&pid);
            return None;
        }
        let cgroup = fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
        let info = ProcInfo {
            binary_name,
            comm,
            cgroup,
        };
        if self.proc_info.len() >= 512 {
            self.proc_info
                .retain(|_, (at, _)| now.saturating_duration_since(*at) < PROC_INFO_TTL);
        }
        self.proc_info.insert(pid, (now, info.clone()));
        Some(info)
    }

    fn cmdline(&mut self, pid: u32) -> Vec<String> {
        let now = Instant::now();
        if let Some((at, args)) = self.cmdlines.get(&pid)
            && now.saturating_duration_since(*at) < PROC_INFO_TTL
        {
            return args.clone();
        }
        let args = read_cmdline(pid);
        if self.cmdlines.len() >= 256 {
            self.cmdlines
                .retain(|_, (at, _)| now.saturating_duration_since(*at) < PROC_INFO_TTL);
        }
        self.cmdlines.insert(pid, (now, args.clone()));
        args
    }
}

enum PidScan {
    Found,
    Scanned,
    Gone,
}

impl LiveProcs {
    fn promote_hot(&mut self, pid: u32) {
        if self.hot_pids.front() == Some(&pid) {
            return;
        }
        if let Some(pos) = self.hot_pids.iter().position(|&p| p == pid) {
            self.hot_pids.remove(pos);
        }
        self.hot_pids.push_front(pid);
        while self.hot_pids.len() > HOT_PID_CAP {
            self.hot_pids.pop_back();
        }
    }

    fn scan_pid_fds(&mut self, pid: u32, target_inode: u64) -> PidScan {
        let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
            return PidScan::Gone;
        };
        if self.inodes.len() > INODE_CACHE_CAP {
            self.inodes.clear();
        }
        let mut found = false;
        for fd in fds.flatten() {
            let Ok(target) = fs::read_link(fd.path()) else {
                continue;
            };
            if let Some(inode) = socket_inode(&target) {
                self.inodes.insert(inode, pid);
                if inode == target_inode {
                    found = true;
                }
            }
        }
        if found {
            PidScan::Found
        } else {
            PidScan::Scanned
        }
    }

    fn rescan_for(
        &mut self,
        target_inode: u64,
        uid: Option<u32>,
        skip_pids: &[u32],
    ) -> Option<u32> {
        let Ok(entries) = fs::read_dir("/proc") else {
            return None;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            if skip_pids.contains(&pid) {
                continue;
            }
            if let Some(target_uid) = uid {
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if meta.uid() != target_uid {
                    continue;
                }
            }
            if matches!(self.scan_pid_fds(pid, target_inode), PidScan::Found) {
                return Some(pid);
            }
        }
        self.inodes.get(&target_inode).copied()
    }
}

fn proc_dir_uid(pid: u32) -> Option<u32> {
    fs::metadata(format!("/proc/{pid}")).ok().map(|m| m.uid())
}

fn exe_basename(pid: u32) -> Option<String> {
    let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let name = path.file_name()?.to_str()?;
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    if name.is_empty() {
        None
    } else {
        Some(name.to_owned())
    }
}

fn read_comm(pid: u32) -> Option<String> {
    let text = fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn read_cmdline(pid: u32) -> Vec<String> {
    let Ok(mut file) = fs::File::open(format!("/proc/{pid}/cmdline")) else {
        return Vec::new();
    };
    let mut buf = vec![0_u8; 65_536];
    let Ok(n) = file.read(&mut buf) else {
        return Vec::new();
    };
    buf.truncate(n);
    buf.split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect()
}

fn socket_inode(target: &Path) -> Option<u64> {
    let text = target.to_str()?;
    let inner = text.strip_prefix("socket:[")?.strip_suffix(']')?;
    inner.parse().ok()
}

fn open_diag_socket() -> io::Result<OwnedFd> {
    // SAFETY: socket() has no pointer arguments. A negative return is an error
    // and is not wrapped in `OwnedFd`.
    let raw = unsafe { socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_SOCK_DIAG) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a newly created socket that this function owns.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let addr = sockaddr_nl();
    // SAFETY: `addr` is a 12-byte `sockaddr_nl` and `fd` owns the socket.
    let bound = unsafe {
        bind(
            fd.as_raw_fd(),
            addr.as_ptr(),
            u32::try_from(addr.len()).unwrap_or(0),
        )
    };
    if bound < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: same address, used as the kernel destination.
    let connected = unsafe {
        connect(
            fd.as_raw_fd(),
            addr.as_ptr(),
            u32::try_from(addr.len()).unwrap_or(0),
        )
    };
    if connected < 0 {
        return Err(io::Error::last_os_error());
    }
    let timeout = timeval_200ms();
    // SAFETY: `timeout` is a 16-byte `timeval` for `SO_RCVTIMEO` on this 64-bit host.
    let set = unsafe {
        setsockopt(
            fd.as_raw_fd(),
            SOL_SOCKET,
            SO_RCVTIMEO,
            timeout.as_ptr(),
            u32::try_from(timeout.len()).unwrap_or(0),
        )
    };
    if set < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

fn sockaddr_nl() -> [u8; 12] {
    let mut addr = [0_u8; 12];
    addr[..2].copy_from_slice(&u16::try_from(AF_NETLINK).unwrap_or(0).to_ne_bytes());
    addr
}

fn timeval_200ms() -> [u8; 16] {
    let mut raw = [0_u8; 16];
    raw[8..16].copy_from_slice(&200_000_i64.to_ne_bytes());
    raw
}

#[derive(Clone, Copy)]
struct DiagSockId {
    sport: u16,
    dport: u16,
    src: IpAddr,
    dst: IpAddr,
}

/// TCP keeps local in `idiag_src`. UDP's exact lookup passes those fields
/// through `__udp4_lib_lookup` backwards (`udp_diag.c`: "swapped for historical
/// reasons"), so a UDP request stores the remote address in `idiag_src`.
fn diag_sockid(flow: FlowKey) -> DiagSockId {
    if flow.proto == IPPROTO_UDP {
        DiagSockId {
            sport: flow.dst_port,
            dport: flow.src_port,
            src: flow.dst,
            dst: flow.src,
        }
    } else {
        DiagSockId {
            sport: flow.src_port,
            dport: flow.dst_port,
            src: flow.src,
            dst: flow.dst,
        }
    }
}

fn family_of(ip: IpAddr) -> u8 {
    match ip {
        IpAddr::V4(_) => AF_INET,
        IpAddr::V6(_) => AF_INET6,
    }
}

/// 56-byte `inet_diag_req_v2`. `None` is a dump (ports zero, cookie `NOCOOKIE`).
fn inet_diag_request(family: u8, proto: u8, id: Option<DiagSockId>) -> [u8; 56] {
    let mut req = [0_u8; 56];
    req[0] = family;
    req[1] = proto;
    req[4..8].copy_from_slice(&u32::MAX.to_ne_bytes());
    req[48..52].copy_from_slice(&u32::MAX.to_ne_bytes());
    req[52..56].copy_from_slice(&u32::MAX.to_ne_bytes());
    if let Some(id) = id {
        req[8..10].copy_from_slice(&id.sport.to_be_bytes());
        req[10..12].copy_from_slice(&id.dport.to_be_bytes());
        write_ip(&mut req[12..28], id.src);
        write_ip(&mut req[28..44], id.dst);
    }
    req
}

fn write_ip(slot: &mut [u8], ip: IpAddr) {
    match ip {
        IpAddr::V4(addr) => slot[..4].copy_from_slice(&addr.octets()),
        IpAddr::V6(addr) => slot[..16].copy_from_slice(&addr.octets()),
    }
}

struct RawMsg {
    ty: u16,
    seq: u32,
    payload: Vec<u8>,
}

fn nlmsg(ty: u16, flags: u16, seq: u32, payload: &[u8]) -> Vec<u8> {
    let len = 16 + payload.len();
    let Ok(len_u32) = u32::try_from(len) else {
        return Vec::new();
    };
    let mut buf = Vec::with_capacity(len + 3);
    buf.extend_from_slice(&len_u32.to_ne_bytes());
    buf.extend_from_slice(&ty.to_ne_bytes());
    buf.extend_from_slice(&flags.to_ne_bytes());
    buf.extend_from_slice(&seq.to_ne_bytes());
    buf.extend_from_slice(&0_u32.to_ne_bytes());
    buf.extend_from_slice(payload);
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
    buf
}

fn parse_nlmsgs(buf: &[u8]) -> Vec<RawMsg> {
    let mut out = Vec::new();
    let mut off = 0;
    while buf.len().saturating_sub(off) >= 16 {
        let Some(len) = read_u32(buf, off) else {
            break;
        };
        let len = usize::try_from(len).unwrap_or(0);
        if len < 16 || off + len > buf.len() {
            break;
        }
        let ty = read_u16(buf, off + 4).unwrap_or(0);
        let seq = read_u32(buf, off + 8).unwrap_or(0);
        out.push(RawMsg {
            ty,
            seq,
            payload: buf[off + 16..off + len].to_vec(),
        });
        let step = align4(len);
        if step == 0 {
            break;
        }
        off += step;
    }
    out
}

fn align4(n: usize) -> usize {
    n.saturating_add(3) & !3
}

fn read_u16(buf: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_ne_bytes(bytes))
}

fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_ne_bytes(bytes))
}

fn msg_errno(payload: &[u8]) -> Option<i32> {
    let bytes: [u8; 4] = payload.get(..4)?.try_into().ok()?;
    Some(i32::from_ne_bytes(bytes))
}

fn first_hit(msgs: &[RawMsg]) -> Option<SocketHit> {
    msgs.iter().find_map(|msg| hit_from_payload(&msg.payload))
}

fn hit_with_sport(msgs: &[RawMsg], sport: u16) -> Option<SocketHit> {
    msgs.iter().find_map(|msg| {
        let found = msg_sport(&msg.payload)?;
        if found == sport {
            hit_from_payload(&msg.payload)
        } else {
            None
        }
    })
}

fn msg_sport(payload: &[u8]) -> Option<u16> {
    let bytes: [u8; 2] = payload.get(4..6)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

fn hit_from_payload(payload: &[u8]) -> Option<SocketHit> {
    if payload.len() < 72 {
        return None;
    }
    let uid = read_u32(payload, 64)?;
    let inode = read_u32(payload, 68)?;
    if inode == 0 {
        return None;
    }
    Some(SocketHit::Found {
        uid,
        inode: u64::from(inode),
    })
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    fn flow(proto: u8, sport: u16, dport: u16) -> FlowKey {
        FlowKey {
            proto,
            src: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2)),
            src_port: sport,
            dst: IpAddr::V4(Ipv4Addr::new(10, 0, 0, 136)),
            dst_port: dport,
        }
    }

    #[test]
    fn tcp_request_keeps_local_in_src_and_udp_swaps() {
        let tcp = inet_diag_request(AF_INET, 6, Some(diag_sockid(flow(6, 0x1234, 443))));
        assert_eq!(tcp[0], AF_INET);
        assert_eq!(tcp[1], 6);
        assert_eq!(&tcp[8..10], &0x1234_u16.to_be_bytes());
        assert_eq!(&tcp[10..12], &443_u16.to_be_bytes());
        assert_eq!(&tcp[12..16], &[10, 0, 0, 2]);
        assert_eq!(&tcp[28..32], &[10, 0, 0, 136]);
        assert_eq!(&tcp[48..56], &[0xff; 8]);

        let udp = inet_diag_request(AF_INET, 17, Some(diag_sockid(flow(17, 0x1234, 443))));
        assert_eq!(&udp[8..10], &443_u16.to_be_bytes());
        assert_eq!(&udp[10..12], &0x1234_u16.to_be_bytes());
        assert_eq!(&udp[12..16], &[10, 0, 0, 136]);
        assert_eq!(&udp[28..32], &[10, 0, 0, 2]);
    }

    #[test]
    fn diag_message_uid_and_inode_sit_at_the_kernel_offsets() {
        let mut payload = vec![0_u8; 72];
        payload[4..6].copy_from_slice(&45973_u16.to_be_bytes());
        payload[64..68].copy_from_slice(&1000_u32.to_ne_bytes());
        payload[68..72].copy_from_slice(&77_u32.to_ne_bytes());
        assert_eq!(
            hit_from_payload(&payload),
            Some(SocketHit::Found {
                uid: 1000,
                inode: 77
            })
        );
        assert_eq!(msg_sport(&payload), Some(45973));
    }
}
