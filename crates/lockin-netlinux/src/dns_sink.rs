//! Local UDP + TCP DNS sink responder (`127.0.0.1:48753`) for `DNS_ONLY` and Coexist DNS Guard
//! modes on Linux.
//!
//! Evaluates queried domain names against the live `lockin-netcore` session (when provided via
//! [`DnsEvalCallback`]) or the fallback [`DnsBlockTable`], answers NXDOMAIN/sinkhole for blocked
//! hosts while recording per-app Blocked Requests, and forwards allowed queries upstream over a
//! `SO_MARK = 0x4c49` socket so `nftables` port-53 NAT redirection never loops.

use std::io;
use std::net::SocketAddr;
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{Semaphore, watch};
use tokio::time::timeout;

use crate::dns_forward::{TAILSCALE_MAGIC_DNS, resolve_dns_spec, tailscale_magic_query};
use crate::sock_owner::SocketOwnerCache;
use crate::tun::set_fwmark;

pub const DEFAULT_DNS_SINK_PORT: u16 = 48753;

/// Optional live evaluator bridging to `lockin_ffi::net::net_eval_dns_query`.
/// Returns `Some(reply_bytes)` when the DNS query is blocked, or `None` when allowed.
pub type DnsEvalCallback = Arc<dyn Fn(u32, &str, &[u8]) -> Option<Vec<u8>> + Send + Sync>;

/// Optional note of an allowed upstream answer, bridging to
/// `lockin_ffi::net::net_note_dns_answer`. Returns the bytes to send back.
/// An empty return keeps the original answer.
pub type DnsNoteCallback = Arc<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

#[derive(Debug, Default, Clone)]
pub struct DnsBlockTable {
    pub blocked_suffixes: Vec<String>,
    pub exception_suffixes: Vec<String>,
    pub upstream: String,
}

impl DnsBlockTable {
    #[must_use]
    pub fn is_blocked(&self, qname: &str) -> bool {
        let host = qname.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() {
            return false;
        }
        if self
            .exception_suffixes
            .iter()
            .any(|ex| matches_suffix(&host, ex))
        {
            return false;
        }
        self.blocked_suffixes
            .iter()
            .any(|blk| matches_suffix(&host, blk))
    }
}

fn matches_suffix(host: &str, suffix: &str) -> bool {
    let s = suffix.trim().trim_end_matches('.').to_ascii_lowercase();
    host == s || host.ends_with(&format!(".{s}"))
}

/// Runs the local UDP + TCP DNS sink until `shutdown` fires.
///
/// # Errors
/// Returns an IO error if binding `127.0.0.1:<port>` fails.
pub async fn run_dns_sink(
    port: u16,
    table: Arc<RwLock<DnsBlockTable>>,
    shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    run_dns_sink_with_eval(port, table, None, None, shutdown).await
}

/// Runs the local UDP + TCP DNS sink with an optional live `lockin-netcore` evaluator
/// and per-socket process attribution.
///
/// `note`, when set, sees each allowed upstream answer before it is sent. That is
/// how learned addresses reach the session: the sink itself forwards outside the tunnel.
///
/// # Errors
/// Returns an IO error if binding `127.0.0.1:<port>` fails.
pub async fn run_dns_sink_with_eval(
    port: u16,
    table: Arc<RwLock<DnsBlockTable>>,
    eval: Option<DnsEvalCallback>,
    note: Option<DnsNoteCallback>,
    shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    let owners = Arc::new(Mutex::new(SocketOwnerCache::default()));
    run_dns_sink_with_owners(port, table, eval, note, owners, shutdown).await
}

/// Runs the local UDP + TCP DNS sink sharing an existing [`SocketOwnerCache`]
/// with the TUN carrier so `/proc` hot-PID and inode caches are reused.
///
/// # Errors
/// Returns an IO error if binding `127.0.0.1:<port>` fails.
pub async fn run_dns_sink_with_owners(
    port: u16,
    table: Arc<RwLock<DnsBlockTable>>,
    eval: Option<DnsEvalCallback>,
    note: Option<DnsNoteCallback>,
    owners: Arc<Mutex<SocketOwnerCache>>,
    shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    let addr: SocketAddr = format!("127.0.0.1:{port}")
        .parse()
        .map_err(io::Error::other)?;
    let udp = Arc::new(UdpSocket::bind(addr).await?);
    let tcp = TcpListener::bind(addr).await?;
    let tcp_limit = Arc::new(Semaphore::new(64));

    let udp_table = Arc::clone(&table);
    let udp_eval = eval.clone();
    let udp_note = note.clone();
    let udp_owners = Arc::clone(&owners);
    let mut udp_shut = shutdown.clone();
    let udp_task = tokio::spawn(async move {
        let mut buf = [0u8; 4096];
        loop {
            tokio::select! {
                res = udp.recv_from(&mut buf) => {
                    if let Ok((len, peer)) = res {
                        let query = buf[..len].to_vec();
                        let sock = Arc::clone(&udp);
                        let tbl = Arc::clone(&udp_table);
                        let ev = udp_eval.clone();
                        let noted = udp_note.clone();
                        let owner = udp_owners
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .resolve_port_shared(17, peer.port());
                        tokio::spawn(async move {
                            if let Some(reply) = handle_dns_query(
                                &query,
                                owner.uid,
                                &owner.app_id,
                                &tbl,
                                ev.as_ref(),
                                noted.as_ref(),
                            )
                            .await
                            {
                                let _ = sock.send_to(&reply, peer).await;
                            }
                        });
                    }
                }
                _ = udp_shut.changed() => break,
            }
        }
    });

    let mut tcp_shut = shutdown;
    loop {
        tokio::select! {
            res = tcp.accept() => {
                if let Ok((stream, peer)) = res {
                    let Ok(permit) = tcp_limit.clone().try_acquire_owned() else {
                        continue;
                    };
                    let tbl = Arc::clone(&table);
                    let ev = eval.clone();
                    let noted = note.clone();
                    let owner = owners
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .resolve_port_shared(6, peer.port());
                    tokio::spawn(async move {
                        let _permit = permit;
                        let _ = timeout(
                            Duration::from_secs(5),
                            handle_tcp_dns(
                                stream,
                                owner.uid,
                                &owner.app_id,
                                &tbl,
                                ev.as_ref(),
                                noted.as_ref(),
                            ),
                        )
                        .await;
                    });
                }
            }
            _ = tcp_shut.changed() => break,
        }
    }
    udp_task.abort();
    Ok(())
}

async fn handle_tcp_dns(
    mut stream: TcpStream,
    uid: u32,
    app_id: &str,
    table: &Arc<RwLock<DnsBlockTable>>,
    eval: Option<&DnsEvalCallback>,
    note: Option<&DnsNoteCallback>,
) -> io::Result<()> {
    let mut len_buf = [0u8; 2];
    stream.read_exact(&mut len_buf).await?;
    let len = usize::from(u16::from_be_bytes(len_buf));
    if len == 0 || len > 4096 {
        return Ok(());
    }
    let mut query = vec![0u8; len];
    stream.read_exact(&mut query).await?;
    if let Some(reply) = handle_dns_query(&query, uid, app_id, table, eval, note).await
        && let Ok(reply_len) = u16::try_from(reply.len())
    {
        stream.write_all(&reply_len.to_be_bytes()).await?;
        stream.write_all(&reply).await?;
    }
    Ok(())
}

async fn handle_dns_query(
    query: &[u8],
    uid: u32,
    app_id: &str,
    table: &Arc<RwLock<DnsBlockTable>>,
    eval: Option<&DnsEvalCallback>,
    note: Option<&DnsNoteCallback>,
) -> Option<Vec<u8>> {
    if let Some(cb) = eval {
        if let Some(blocked_reply) = cb(uid, app_id, query) {
            return Some(blocked_reply);
        }
    } else {
        let qname = parse_qname(query)?;
        let blocked = table.read().ok()?.is_blocked(&qname);
        if blocked {
            return Some(nxdomain_reply(query));
        }
    }
    let upstream = {
        let guard = table.read().ok()?;
        if guard.upstream.is_empty() {
            "1.1.1.1:53".to_owned()
        } else {
            guard.upstream.clone()
        }
    };
    let reply = resolve_allowed_query(query, &upstream).await?;
    Some(apply_dns_note(reply, note))
}

/// Ask the usual resolver first. If that path is blocked, as on a captive
/// portal, ask the Wi-Fi network's own DNS so the login page can load.
/// `.ts.net` names go to Tailscale `MagicDNS` first so they resolve to tailnet
/// addresses. Other names stay on the filtered upstream path.
async fn resolve_allowed_query(query: &[u8], upstream: &str) -> Option<Vec<u8>> {
    if tailscale_magic_query(query)
        && let Ok(reply) = forward_udp_marked(
            query,
            &TAILSCALE_MAGIC_DNS.to_string(),
            Duration::from_secs(1),
        )
        .await
    {
        return Some(reply);
    }
    let trimmed = upstream.trim();
    let encrypted = trimmed.starts_with("https://")
        || trimmed.starts_with("tls://")
        || trimmed.starts_with("doh ")
        || trimmed.starts_with("dot ");
    let primary = if encrypted {
        resolve_dns_spec(trimmed, query, true).await
    } else {
        forward_udp_marked(query, trimmed, Duration::from_secs(1)).await
    };
    if let Ok(reply) = primary {
        return Some(reply);
    }
    if encrypted {
        return None;
    }
    for server in crate::resolv::fallback_dns_servers(upstream) {
        if let Ok(reply) = forward_udp_marked(query, &server, Duration::from_secs(2)).await {
            return Some(reply);
        }
    }
    None
}

/// A note replaces the answer the app receives. An empty note keeps the original,
/// so a failed rewrite still returns the lookup.
fn apply_dns_note(reply: Vec<u8>, note: Option<&DnsNoteCallback>) -> Vec<u8> {
    let Some(note) = note else {
        return reply;
    };
    let noted = note(&reply);
    if noted.is_empty() { reply } else { noted }
}

async fn forward_udp_marked(
    query: &[u8],
    upstream: &str,
    timeout: Duration,
) -> io::Result<Vec<u8>> {
    let sock = UdpSocket::bind("0.0.0.0:0").await?;
    let _ = set_fwmark(sock.as_raw_fd());
    sock.send_to(query, upstream).await?;
    let mut buf = [0u8; 4096];
    let (len, _) = tokio::time::timeout(timeout, sock.recv_from(&mut buf))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "dns upstream timeout"))??;
    Ok(buf[..len].to_vec())
}

/// Parses the first question domain name from a DNS wire message.
#[must_use]
pub fn parse_qname(msg: &[u8]) -> Option<String> {
    if msg.len() < 12 {
        return None;
    }
    let mut pos = 12usize;
    let mut labels = Vec::new();
    while pos < msg.len() {
        let len = usize::from(msg[pos]);
        pos += 1;
        if len == 0 {
            break;
        }
        if len > 63 || pos + len > msg.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&msg[pos..pos + len]).into_owned());
        pos += len;
    }
    (!labels.is_empty()).then(|| labels.join("."))
}

/// Builds a minimal RFC 1035 NXDOMAIN reply copying the query header & question section.
#[must_use]
pub fn nxdomain_reply(query: &[u8]) -> Vec<u8> {
    let mut out = query.to_vec();
    if out.len() >= 12 {
        out[2] |= 0x80; // QR = 1 (response)
        out[3] = (out[3] & 0xF0) | 0x83; // RA = 1, RCODE = 3 (NXDOMAIN)
        out[6] = 0;
        out[7] = 0;
        out[8] = 0;
        out[9] = 0;
        out[10] = 0;
        out[11] = 0;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dns_qname_and_blocks_subdomains() {
        let query = [
            0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 3, b'w', b'w',
            b'w', 7, b'y', b'o', b'u', b't', b'u', b'b', b'e', 3, b'c', b'o', b'm', 0, 0, 1, 0, 1,
        ];
        let qname = parse_qname(&query).expect("qname");
        assert_eq!(qname, "www.youtube.com");
        let tbl = DnsBlockTable {
            blocked_suffixes: vec!["youtube.com".into()],
            exception_suffixes: vec!["music.youtube.com".into()],
            upstream: String::new(),
        };
        assert!(tbl.is_blocked(&qname));
        assert!(!tbl.is_blocked("music.youtube.com"));
        let nx = nxdomain_reply(&query);
        assert_eq!(nx[3] & 0x0F, 3);
    }

    #[test]
    fn a_note_replaces_the_upstream_answer_and_an_empty_note_keeps_it() {
        let note: DnsNoteCallback = Arc::new(|bytes| {
            let mut out = bytes.to_vec();
            out.push(0x4c);
            out
        });
        assert_eq!(
            apply_dns_note(vec![1, 2, 3], Some(&note)),
            vec![1, 2, 3, 0x4c]
        );
        assert_eq!(apply_dns_note(vec![1, 2, 3], None), vec![1, 2, 3]);
        let empty: DnsNoteCallback = Arc::new(|_| Vec::new());
        assert_eq!(apply_dns_note(vec![9], Some(&empty)), vec![9]);
    }
}
