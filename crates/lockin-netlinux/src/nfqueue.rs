//! Pure-Rust Linux `NFQUEUE` (`NETLINK_NETFILTER`) client with zero external dependencies.
//!
//! Used by Lock-In's Local-Direct / Coexist kernel data plane to inspect only the first
//! packets of each TCP/UDP flow (SYN + TLS `ClientHello` / QUIC Initial) and stamp an
//! `nftables` conntrack mark (`ct mark`) so established flows stay 100% in-kernel at line rate.
#![allow(unsafe_code)]

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicU32, Ordering};

/// Default `nftables` queue number used by Lock-In's Local-Direct NFQUEUE data plane.
/// Chosen adjacent to [`crate::DEFAULT_DNS_SINK_PORT`] (`48753`).
pub const DEFAULT_NFQUEUE_NUM: u16 = 48754;

/// High-16-bit prefix for allowed-flow conntrack marks (`0x4c49_0001..=0x4c49_fffe`).
/// Disjoint from `FWMARK = 0x4c49`, Tailscale (`0x80000/0xff0000`), and third-party VPN marks.
pub const NFQ_ALLOW_MARK_PREFIX: u32 = 0x4c49_0000;

/// High-16-bit prefix for blocked-flow conntrack marks (`0x4c4a_0001..=0x4c4a_fffe`).
pub const NFQ_BLOCK_MARK_PREFIX: u32 = 0x4c4a_0000;

/// Builds the `(allow_mark, block_mark)` pair for a policy generation (`1..=0xfffe`).
#[must_use]
pub const fn nfqueue_marks_for_gen(generation: u16) -> (u32, u32) {
    let slot = if generation == 0 || generation == u16::MAX {
        1
    } else {
        generation as u32
    };
    (NFQ_ALLOW_MARK_PREFIX | slot, NFQ_BLOCK_MARK_PREFIX | slot)
}

/// Advances a policy generation counter in `1..=0xfffe` without ever hitting 0 or `u16::MAX`.
#[must_use]
pub const fn next_nfqueue_gen(generation: u16) -> u16 {
    if generation == 0 || generation >= u16::MAX - 1 {
        1
    } else {
        generation + 1
    }
}

const AF_NETLINK: i32 = 16;
const AF_UNSPEC: u8 = 0;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0x80000;
const NETLINK_NETFILTER: i32 = 12;

const SOL_SOCKET: i32 = 1;
const SO_RCVBUF: i32 = 8;
const SO_RCVBUFFORCE: i32 = 33;
const SOL_NETLINK: i32 = 270;
const NETLINK_NO_ENOBUFS: i32 = 5;

const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;
const O_NONBLOCK: i32 = 0x800;

const NLM_F_REQUEST: u16 = 0x01;
const NLM_F_ACK: u16 = 0x04;
const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;

const NFNL_SUBSYS_QUEUE: u16 = 3;
const NFNETLINK_V0: u8 = 0;

const NFQNL_MSG_PACKET: u16 = NFNL_SUBSYS_QUEUE << 8;
const NFQNL_MSG_VERDICT: u16 = (NFNL_SUBSYS_QUEUE << 8) | 1;
const NFQNL_MSG_CONFIG: u16 = (NFNL_SUBSYS_QUEUE << 8) | 2;

const NFQNL_CFG_CMD_BIND: u8 = 1;
const NFQNL_CFG_CMD_UNBIND: u8 = 2;
const NFQNL_COPY_PACKET: u8 = 2;

const NFQA_CFG_CMD: u16 = 1;
const NFQA_CFG_PARAMS: u16 = 2;
const NFQA_CFG_QUEUE_MAXLEN: u16 = 3;
const NFQA_CFG_MASK: u16 = 4;
const NFQA_CFG_FLAGS: u16 = 5;

const NFQA_CFG_F_GSO: u32 = 0x04;
const NFQA_CFG_F_UID_GID: u32 = 0x08;

const NFQA_PACKET_HDR: u16 = 1;
const NFQA_VERDICT_HDR: u16 = 2;
const NFQA_MARK: u16 = 3;
const NFQA_PAYLOAD: u16 = 10;
const NFQA_UID: u16 = 16;

const NLA_TYPE_MASK: u16 = 0x3fff;

const NF_DROP: u32 = 0;
const NF_ACCEPT: u32 = 1;

const NLMSG_HDRLEN: usize = 16;
const NFGENMSG_LEN: usize = 4;
const NLA_HDRLEN: usize = 4;

const DEFAULT_QUEUE_MAXLEN: u32 = 4096;
const DEFAULT_COPY_RANGE: u32 = 65_535;
const RCVBUF_BYTES: i32 = 4 * 1024 * 1024;

#[repr(C)]
struct SockAddrNl {
    family: u16,
    pad: u16,
    pid: u32,
    groups: u32,
}

unsafe extern "C" {
    fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
    fn sendto(
        fd: i32,
        buf: *const u8,
        len: usize,
        flags: i32,
        dest_addr: *const u8,
        addrlen: u32,
    ) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

/// One queued IPv4/IPv6 packet received from the Linux kernel via `NFQUEUE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NfqPacket {
    /// Kernel packet id that must be echoed in [`NfqSocket::send_verdict`].
    pub id: u32,
    /// Socket owner UID provided directly by the kernel via `NFQA_CFG_F_UID_GID` (when available).
    pub uid: Option<u32>,
    /// Existing `skb->mark` on the packet.
    pub mark: u32,
    /// Raw IPv4 or IPv6 packet bytes.
    pub payload: Vec<u8>,
}

/// Non-blocking `AF_NETLINK` (`NETLINK_NETFILTER`) socket bound to one `NFQUEUE` queue number.
pub struct NfqSocket {
    fd: OwnedFd,
    queue_num: u16,
    seq: AtomicU32,
}

impl NfqSocket {
    /// Opens, binds, and configures an `NFQUEUE` queue with `COPY_PACKET`, `QUEUE_MAXLEN=4096`,
    /// `NFQA_CFG_F_GSO`, and `NFQA_CFG_F_UID_GID`.
    ///
    /// # Errors
    /// Returns an `io::Error` if the kernel lacks `nfnetlink_queue`, permissions are insufficient,
    /// or the queue is already owned by another process.
    pub fn open(queue_num: u16) -> io::Result<Self> {
        let raw = unsafe { socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_NETFILTER) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };

        // Raise socket receive buffer so bursts never drop netlink notifications.
        let buf_sz = RCVBUF_BYTES;
        let force_rc = unsafe {
            setsockopt(
                fd.as_raw_fd(),
                SOL_SOCKET,
                SO_RCVBUFFORCE,
                (&raw const buf_sz).cast::<u8>(),
                u32::try_from(size_of::<i32>()).unwrap_or(4),
            )
        };
        if force_rc < 0 {
            let _ = unsafe {
                setsockopt(
                    fd.as_raw_fd(),
                    SOL_SOCKET,
                    SO_RCVBUF,
                    (&raw const buf_sz).cast::<u8>(),
                    u32::try_from(size_of::<i32>()).unwrap_or(4),
                )
            };
        }
        let one: i32 = 1;
        let _ = unsafe {
            setsockopt(
                fd.as_raw_fd(),
                SOL_NETLINK,
                NETLINK_NO_ENOBUFS,
                (&raw const one).cast::<u8>(),
                u32::try_from(size_of::<i32>()).unwrap_or(4),
            )
        };

        let addr = SockAddrNl {
            family: u16::try_from(AF_NETLINK).unwrap_or(16),
            pad: 0,
            pid: 0,
            groups: 0,
        };
        let rc = unsafe {
            bind(
                fd.as_raw_fd(),
                (&raw const addr).cast::<u8>(),
                u32::try_from(size_of::<SockAddrNl>()).unwrap_or(12),
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }

        let sock = Self {
            fd,
            queue_num,
            seq: AtomicU32::new(1),
        };
        sock.configure()?;
        sock.set_nonblocking(true)?;
        Ok(sock)
    }

    #[must_use]
    pub const fn queue_num(&self) -> u16 {
        self.queue_num
    }

    fn next_seq(&self) -> u32 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        let flags = unsafe { fcntl(self.fd.as_raw_fd(), F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        let next = if nonblocking {
            flags | O_NONBLOCK
        } else {
            flags & !O_NONBLOCK
        };
        let rc = unsafe { fcntl(self.fd.as_raw_fd(), F_SETFL, next) };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn configure(&self) -> io::Result<()> {
        // 1. Bind queue number.
        let bind_msg = build_bind_msg(self.queue_num, self.next_seq(), NFQNL_CFG_CMD_BIND);
        self.send_and_ack(&bind_msg)?;

        // 2. Configure COPY_PACKET, queue maxlen, and GSO + UID_GID flags.
        let flags = NFQA_CFG_F_GSO | NFQA_CFG_F_UID_GID;
        let params_msg = build_params_msg(
            self.queue_num,
            self.next_seq(),
            DEFAULT_COPY_RANGE,
            DEFAULT_QUEUE_MAXLEN,
            Some(flags),
        );
        if let Err(err) = self.send_and_ack(&params_msg) {
            if err.raw_os_error() == Some(95) {
                // EOPNOTSUPP on older kernels: retry without optional flags.
                let fallback = build_params_msg(
                    self.queue_num,
                    self.next_seq(),
                    DEFAULT_COPY_RANGE,
                    DEFAULT_QUEUE_MAXLEN,
                    None,
                );
                self.send_and_ack(&fallback)?;
            } else {
                return Err(err);
            }
        }
        Ok(())
    }

    fn send_raw(&self, msg: &[u8]) -> io::Result<()> {
        let kernel = SockAddrNl {
            family: u16::try_from(AF_NETLINK).unwrap_or(16),
            pad: 0,
            pid: 0,
            groups: 0,
        };
        for attempt in 0..8 {
            let sent = unsafe {
                sendto(
                    self.fd.as_raw_fd(),
                    msg.as_ptr(),
                    msg.len(),
                    0,
                    (&raw const kernel).cast::<u8>(),
                    u32::try_from(size_of::<SockAddrNl>()).unwrap_or(12),
                )
            };
            if sent >= 0 {
                return Ok(());
            }
            let err = io::Error::last_os_error();
            if matches!(
                err.kind(),
                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
            ) && attempt < 7
            {
                std::thread::yield_now();
                continue;
            }
            return Err(err);
        }
        Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "netlink verdict send timed out",
        ))
    }

    fn send_and_ack(&self, msg: &[u8]) -> io::Result<()> {
        self.send_raw(msg)?;
        let mut ack_buf = [0u8; 4096];
        loop {
            let n = unsafe { recv(self.fd.as_raw_fd(), ack_buf.as_mut_ptr(), ack_buf.len(), 0) };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            let len = usize::try_from(n).unwrap_or(0);
            if len < NLMSG_HDRLEN {
                return Err(io::Error::other("short netlink ack"));
            }
            let msg_type = u16::from_ne_bytes([ack_buf[4], ack_buf[5]]);
            if msg_type == NLMSG_ERROR && len >= NLMSG_HDRLEN + 4 {
                let code = i32::from_ne_bytes([ack_buf[16], ack_buf[17], ack_buf[18], ack_buf[19]]);
                if code == 0 {
                    return Ok(());
                }
                return Err(io::Error::from_raw_os_error(-code));
            }
            if msg_type == NLMSG_DONE {
                return Ok(());
            }
        }
    }

    /// Reads one netlink datagram from the kernel and appends any decoded `NFQUEUE` packets to `out`.
    ///
    /// Returns `Ok(count)` where `count` is the number of packets decoded, or `Err(WouldBlock)`
    /// when no packets are currently queued.
    ///
    /// # Errors
    /// Returns `io::Error` (including `WouldBlock` when non-blocking and empty).
    pub fn recv_packets(&self, buf: &mut [u8], out: &mut Vec<NfqPacket>) -> io::Result<usize> {
        let n = unsafe { recv(self.fd.as_raw_fd(), buf.as_mut_ptr(), buf.len(), 0) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        let total = usize::try_from(n).unwrap_or(0);
        let before = out.len();
        parse_netlink_packets(&buf[..total], out);
        Ok(out.len() - before)
    }

    /// Sends an `NF_ACCEPT` or `NF_DROP` verdict for `packet_id`, optionally stamping `skb->mark`.
    ///
    /// Note that `NFQA_MARK` is transmitted in network byte order (big-endian) per kernel ABI.
    ///
    /// # Errors
    /// Returns an `io::Error` if the netlink send fails.
    pub fn send_verdict(&self, packet_id: u32, accept: bool, mark: Option<u32>) -> io::Result<()> {
        let mut buf = [0u8; 64];
        let len = encode_verdict_msg(
            &mut buf,
            self.queue_num,
            self.next_seq(),
            packet_id,
            accept,
            mark,
        );
        self.send_raw(&buf[..len])
    }
}

impl AsRawFd for NfqSocket {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

impl Drop for NfqSocket {
    fn drop(&mut self) {
        let unbind = build_bind_msg(self.queue_num, self.next_seq(), NFQNL_CFG_CMD_UNBIND);
        let _ = self.send_raw(&unbind);
    }
}

const fn align4(len: usize) -> usize {
    (len + 3) & !3
}

fn push_nlattr(buf: &mut Vec<u8>, attr_type: u16, payload: &[u8]) {
    let nla_len = u16::try_from(NLA_HDRLEN + payload.len()).unwrap_or(u16::MAX);
    buf.extend_from_slice(&nla_len.to_ne_bytes());
    buf.extend_from_slice(&attr_type.to_ne_bytes());
    buf.extend_from_slice(payload);
    let padded = align4(payload.len());
    for _ in payload.len()..padded {
        buf.push(0);
    }
}

fn build_nfmsg_header(msg_type: u16, flags: u16, seq: u32, queue_num: u16) -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    // nlmsghdr (length patched after attrs are appended)
    buf.extend_from_slice(&0u32.to_ne_bytes());
    buf.extend_from_slice(&msg_type.to_ne_bytes());
    buf.extend_from_slice(&flags.to_ne_bytes());
    buf.extend_from_slice(&seq.to_ne_bytes());
    buf.extend_from_slice(&0u32.to_ne_bytes());
    // nfgenmsg
    buf.push(AF_UNSPEC);
    buf.push(NFNETLINK_V0);
    buf.extend_from_slice(&queue_num.to_be_bytes());
    buf
}

fn finalize_nlmsg(buf: &mut [u8]) {
    let total = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    buf[0..4].copy_from_slice(&total.to_ne_bytes());
}

fn build_bind_msg(queue_num: u16, seq: u32, cmd: u8) -> Vec<u8> {
    let flags = if cmd == NFQNL_CFG_CMD_BIND {
        NLM_F_REQUEST | NLM_F_ACK
    } else {
        NLM_F_REQUEST
    };
    let mut buf = build_nfmsg_header(NFQNL_MSG_CONFIG, flags, seq, queue_num);
    let payload = [cmd, 0u8, 0u8, 0u8];
    push_nlattr(&mut buf, NFQA_CFG_CMD, &payload);
    finalize_nlmsg(&mut buf);
    buf
}

fn build_params_msg(
    queue_num: u16,
    seq: u32,
    copy_range: u32,
    queue_maxlen: u32,
    cfg_flags: Option<u32>,
) -> Vec<u8> {
    let mut buf = build_nfmsg_header(NFQNL_MSG_CONFIG, NLM_F_REQUEST | NLM_F_ACK, seq, queue_num);
    let mut params = [0u8; 5];
    params[0..4].copy_from_slice(&copy_range.to_be_bytes());
    params[4] = NFQNL_COPY_PACKET;
    push_nlattr(&mut buf, NFQA_CFG_PARAMS, &params);
    push_nlattr(&mut buf, NFQA_CFG_QUEUE_MAXLEN, &queue_maxlen.to_be_bytes());
    if let Some(flags) = cfg_flags {
        push_nlattr(&mut buf, NFQA_CFG_FLAGS, &flags.to_be_bytes());
        push_nlattr(&mut buf, NFQA_CFG_MASK, &flags.to_be_bytes());
    }
    finalize_nlmsg(&mut buf);
    buf
}

fn encode_verdict_msg(
    out: &mut [u8; 64],
    queue_num: u16,
    seq: u32,
    packet_id: u32,
    accept: bool,
    mark: Option<u32>,
) -> usize {
    // nlmsghdr (16) + nfgenmsg (4) + NFQA_VERDICT_HDR (12) + optional NFQA_MARK (8) = 32 or 40.
    let total = if mark.is_some() { 40 } else { 32 };
    out[0..4].copy_from_slice(&u32::try_from(total).unwrap_or(32).to_ne_bytes());
    out[4..6].copy_from_slice(&NFQNL_MSG_VERDICT.to_ne_bytes());
    out[6..8].copy_from_slice(&NLM_F_REQUEST.to_ne_bytes());
    out[8..12].copy_from_slice(&seq.to_ne_bytes());
    out[12..16].copy_from_slice(&0u32.to_ne_bytes());
    // nfgenmsg
    out[16] = AF_UNSPEC;
    out[17] = NFNETLINK_V0;
    out[18..20].copy_from_slice(&queue_num.to_be_bytes());
    // NFQA_VERDICT_HDR (nla_len=12, nla_type=2, verdict_be, id_be)
    out[20..22].copy_from_slice(&12u16.to_ne_bytes());
    out[22..24].copy_from_slice(&NFQA_VERDICT_HDR.to_ne_bytes());
    let verdict = if accept { NF_ACCEPT } else { NF_DROP };
    out[24..28].copy_from_slice(&verdict.to_be_bytes());
    out[28..32].copy_from_slice(&packet_id.to_be_bytes());
    if let Some(mark_val) = mark {
        // NFQA_MARK (nla_len=8, nla_type=3, mark_be)
        out[32..34].copy_from_slice(&8u16.to_ne_bytes());
        out[34..36].copy_from_slice(&NFQA_MARK.to_ne_bytes());
        out[36..40].copy_from_slice(&mark_val.to_be_bytes());
    }
    total
}

fn parse_netlink_packets(data: &[u8], out: &mut Vec<NfqPacket>) {
    let mut off = 0usize;
    while off + NLMSG_HDRLEN <= data.len() {
        let nlmsg_len =
            u32::from_ne_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
        let nlmsg_type = u16::from_ne_bytes([data[off + 4], data[off + 5]]);
        if nlmsg_len < NLMSG_HDRLEN || off + nlmsg_len > data.len() {
            break;
        }
        if nlmsg_type == NFQNL_MSG_PACKET && nlmsg_len >= NLMSG_HDRLEN + NFGENMSG_LEN {
            let attrs = &data[off + NLMSG_HDRLEN + NFGENMSG_LEN..off + nlmsg_len];
            if let Some(pkt) = parse_packet_attrs(attrs) {
                out.push(pkt);
            }
        }
        let step = align4(nlmsg_len);
        if step == 0 {
            break;
        }
        off = off.saturating_add(step);
    }
}

fn parse_packet_attrs(attrs: &[u8]) -> Option<NfqPacket> {
    let mut off = 0usize;
    let mut id: Option<u32> = None;
    let mut uid: Option<u32> = None;
    let mut mark: u32 = 0;
    let mut payload: Option<&[u8]> = None;

    while off + NLA_HDRLEN <= attrs.len() {
        let nla_len = usize::from(u16::from_ne_bytes([attrs[off], attrs[off + 1]]));
        let nla_type = u16::from_ne_bytes([attrs[off + 2], attrs[off + 3]]) & NLA_TYPE_MASK;
        if nla_len < NLA_HDRLEN || off + nla_len > attrs.len() {
            break;
        }
        let val = &attrs[off + NLA_HDRLEN..off + nla_len];
        match nla_type {
            NFQA_PACKET_HDR if val.len() >= 7 => {
                id = Some(u32::from_be_bytes([val[0], val[1], val[2], val[3]]));
            }
            NFQA_UID if val.len() >= 4 => {
                uid = Some(u32::from_be_bytes([val[0], val[1], val[2], val[3]]));
            }
            NFQA_MARK if val.len() >= 4 => {
                mark = u32::from_be_bytes([val[0], val[1], val[2], val[3]]);
            }
            NFQA_PAYLOAD => {
                payload = Some(val);
            }
            _ => {}
        }
        let step = align4(nla_len);
        if step == 0 {
            break;
        }
        off = off.saturating_add(step);
    }

    Some(NfqPacket {
        id: id?,
        uid,
        mark,
        payload: payload?.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_verdict_with_big_endian_mark_and_id() {
        let mut buf = [0u8; 64];
        let len = encode_verdict_msg(&mut buf, 48754, 7, 0x0102_0304, true, Some(0x4c49_0002));
        assert_eq!(len, 40);
        assert_eq!(u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]), 40);
        assert_eq!(u16::from_ne_bytes([buf[4], buf[5]]), NFQNL_MSG_VERDICT);
        assert_eq!(u16::from_be_bytes([buf[18], buf[19]]), 48754);
        assert_eq!(
            u32::from_be_bytes([buf[24], buf[25], buf[26], buf[27]]),
            NF_ACCEPT
        );
        assert_eq!(
            u32::from_be_bytes([buf[28], buf[29], buf[30], buf[31]]),
            0x0102_0304
        );
        assert_eq!(u16::from_ne_bytes([buf[34], buf[35]]), NFQA_MARK);
        assert_eq!(
            u32::from_be_bytes([buf[36], buf[37], buf[38], buf[39]]),
            0x4c49_0002
        );

        let len_no_mark = encode_verdict_msg(&mut buf, 48754, 8, 99, false, None);
        assert_eq!(len_no_mark, 32);
        assert_eq!(
            u32::from_be_bytes([buf[24], buf[25], buf[26], buf[27]]),
            NF_DROP
        );
    }

    #[test]
    fn decodes_nfqueue_packet_attributes() {
        let mut msg = build_nfmsg_header(NFQNL_MSG_PACKET, 0, 1, DEFAULT_NFQUEUE_NUM);
        let mut hdr = [0u8; 7];
        hdr[0..4].copy_from_slice(&42u32.to_be_bytes());
        hdr[4..6].copy_from_slice(&0x0800u16.to_be_bytes());
        hdr[6] = 3; // NF_INET_LOCAL_OUT
        push_nlattr(&mut msg, NFQA_PACKET_HDR, &hdr);
        push_nlattr(&mut msg, NFQA_UID, &1000u32.to_be_bytes());
        push_nlattr(&mut msg, NFQA_MARK, &0x4c49_0001u32.to_be_bytes());
        let ip_bytes = [
            0x45, 0x00, 0x00, 0x14, 0, 0, 0, 0, 64, 6, 0, 0, 10, 0, 0, 1, 1, 1, 1, 1,
        ];
        push_nlattr(&mut msg, NFQA_PAYLOAD, &ip_bytes);
        finalize_nlmsg(&mut msg);

        let mut packets = Vec::new();
        parse_netlink_packets(&msg, &mut packets);
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].id, 42);
        assert_eq!(packets[0].uid, Some(1000));
        assert_eq!(packets[0].mark, 0x4c49_0001);
        assert_eq!(packets[0].payload, ip_bytes);
    }

    #[test]
    fn policy_gen_marks_stay_disjoint_and_wrap_safely() {
        assert_eq!(nfqueue_marks_for_gen(1), (0x4c49_0001, 0x4c4a_0001));
        assert_eq!(nfqueue_marks_for_gen(0), (0x4c49_0001, 0x4c4a_0001));
        assert_eq!(next_nfqueue_gen(1), 2);
        assert_eq!(next_nfqueue_gen(u16::MAX - 1), 1);
        assert_eq!(next_nfqueue_gen(u16::MAX), 1);
    }
}
