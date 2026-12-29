//! Encrypted upstream DNS forwarder (`DoH` / `DoT` / UDP fallback) for the Linux TUN carrier.
//!
//! Mirrors Android `DnsForward.kt` and `DirectForward.kt`:
//! - `protected == false` (`forward_dns`): opens an unmarked TCP socket so DNS traffic enters
//!   `lockin0` and rides inside the active `WireGuard`/`OpenVPN` tunnel (zero DNS leaks).
//! - `protected == true` (`forward_dns_direct`): sets `SO_MARK = 0x4c49` BEFORE `connect()` so
//!   DNS traffic bypasses `lockin0` in Local-Direct mode without hairpin loops.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use tokio::net::{TcpSocket, UdpSocket};

use crate::dns_sink::parse_qname;
use crate::tun::set_fwmark;

const DNS_TIMEOUT: Duration = Duration::from_secs(5);
const DOH_POOL_IDLE_TTL: Duration = Duration::from_secs(30);
const DOH_POOL_MAX_PER_KEY: usize = 4;

type DohPoolKey = (SocketAddr, String, bool);
type DohTlsStream = StreamOwned<ClientConnection, std::net::TcpStream>;

struct PooledDoh {
    stream: DohTlsStream,
    last_used: Instant,
}

fn doh_pool() -> &'static Mutex<HashMap<DohPoolKey, Vec<PooledDoh>>> {
    static POOL: OnceLock<Mutex<HashMap<DohPoolKey, Vec<PooledDoh>>>> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(HashMap::new()))
}

fn take_pooled_doh(key: &DohPoolKey) -> Option<DohTlsStream> {
    let now = Instant::now();
    let mut pool = doh_pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let list = pool.get_mut(key)?;
    while let Some(entry) = list.pop() {
        if now.saturating_duration_since(entry.last_used) < DOH_POOL_IDLE_TTL {
            return Some(entry.stream);
        }
    }
    None
}

fn return_pooled_doh(key: DohPoolKey, stream: DohTlsStream) {
    let mut pool = doh_pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let list = pool.entry(key).or_default();
    if list.len() < DOH_POOL_MAX_PER_KEY {
        list.push(PooledDoh {
            stream,
            last_used: Instant::now(),
        });
    }
}

/// Tailscale `MagicDNS`. `.ts.net` lookups go here on a marked socket.
pub const TAILSCALE_MAGIC_DNS: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(100, 100, 100, 100)), 53);

/// True when this DNS query asks for `ts.net` or a name under it.
#[must_use]
pub fn tailscale_magic_query(query: &[u8]) -> bool {
    parse_qname(query).is_some_and(|qname| {
        let lower = qname.trim().trim_end_matches('.').to_ascii_lowercase();
        lower == "ts.net" || lower.ends_with(".ts.net")
    })
}

fn tls_config() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    Arc::clone(CONFIG.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
        #[cfg_attr(not(any(test, feature = "test-hooks")), allow(unused_mut))]
        let mut roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        // Namespace tests serve a local DoH fixture. Production never sets this.
        #[cfg(any(test, feature = "test-hooks"))]
        if let Ok(path) = std::env::var("LOCKIN_TEST_DNS_CA")
            && let Ok(file) = std::fs::File::open(path)
        {
            let mut reader = std::io::BufReader::new(file);
            for cert in rustls_pemfile::certs(&mut reader).flatten() {
                let _ = roots.add(cert);
            }
        }
        Arc::new(
            ClientConfig::builder()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    }))
}

/// Executes one DNS wire query against `spec` (`"doh <ip> <sni> <path>"`, `"dot <ip> <sni>"`,
/// or `"<ip>[:port]"`). Tailscale `.ts.net` names are forwarded to `MagicDNS` (`100.100.100.100:53`) // gitleaks:allow
/// over a marked UDP socket so overlay hostnames continue resolving seamlessly.
///
/// # Errors
/// Returns an IO error if connecting, TLS handshaking, or reading the DNS answer fails.
pub async fn resolve_dns_spec(spec: &str, query: &[u8], protected: bool) -> io::Result<Vec<u8>> {
    if tailscale_magic_query(query)
        && let Ok(ans) = forward_udp_dns(TAILSCALE_MAGIC_DNS, query, true).await
    {
        return Ok(ans);
    }

    let trimmed = spec.trim();
    if let Some(rest) = trimmed.strip_prefix("https://") {
        return resolve_doh_url(rest, query, protected).await;
    }
    if let Some(rest) = trimmed.strip_prefix("tls://") {
        return resolve_dot_url(rest, query, protected).await;
    }

    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    match parts.first().copied() {
        Some("doh") if parts.len() >= 4 => {
            let sni = parts[2].to_owned();
            let path = parts[3].to_owned();
            if !doh_path_ok(&path) {
                return Err(io::Error::other("invalid DoH path"));
            }
            let ip = resolve_spec_ip(parts[1], &sni, protected).await?;
            let addr = SocketAddr::new(ip, 443);
            let q = query.to_vec();
            doh_exchange(addr, sni, path, q, protected).await
        }
        Some("dot") if parts.len() >= 3 => {
            let sni = parts[2].to_owned();
            let ip = resolve_spec_ip(parts[1], &sni, protected).await?;
            let addr = SocketAddr::new(ip, 853);
            let q = query.to_vec();
            dot_exchange(addr, sni, q, protected).await
        }
        Some("doh" | "dot" | "https" | "tls") => {
            Err(io::Error::other("unparseable encrypted DNS upstream"))
        }
        _ if trimmed.starts_with("https:") || trimmed.starts_with("tls:") => {
            Err(io::Error::other("unparseable encrypted DNS upstream"))
        }
        _ => {
            let addr = parse_udp_addr(spec);
            forward_udp_dns(addr, query, protected).await
        }
    }
}

fn doh_path_ok(path: &str) -> bool {
    path.starts_with('/')
        && !path
            .bytes()
            .any(|b| b == b'\r' || b == b'\n' || b.is_ascii_whitespace())
}

async fn resolve_doh_url(rest: &str, query: &[u8], protected: bool) -> io::Result<Vec<u8>> {
    let (hostport, path) = match rest.split_once('/') {
        Some((h, p)) => (h, format!("/{p}")),
        None => (rest, "/dns-query".to_owned()),
    };
    if !doh_path_ok(&path) {
        return Err(io::Error::other("invalid DoH path"));
    }
    let (host, port) = parse_host_port(hostport, 443)?;
    let ip = resolve_bootstrap_ip(&host, protected).await?;
    let addr = SocketAddr::new(ip, port);
    doh_exchange(addr, host, path, query.to_vec(), protected).await
}

async fn resolve_dot_url(rest: &str, query: &[u8], protected: bool) -> io::Result<Vec<u8>> {
    let hostport = rest.split('/').next().unwrap_or(rest);
    let (host, port) = parse_host_port(hostport, 853)?;
    let ip = resolve_bootstrap_ip(&host, protected).await?;
    let addr = SocketAddr::new(ip, port);
    dot_exchange(addr, host, query.to_vec(), protected).await
}

fn parse_host_port(raw: &str, default_port: u16) -> io::Result<(String, u16)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(io::Error::other("unparseable encrypted DNS upstream"));
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            return Err(io::Error::other("unparseable encrypted DNS upstream"));
        };
        if host.is_empty() {
            return Err(io::Error::other("unparseable encrypted DNS upstream"));
        }
        let port = if tail.is_empty() {
            default_port
        } else if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>()
                .map_err(|_| io::Error::other("invalid encrypted DNS port"))?
        } else {
            return Err(io::Error::other("unparseable encrypted DNS upstream"));
        };
        return Ok((host.to_owned(), port));
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok((ip.to_string(), default_port));
    }
    if let Some((host, port_str)) = trimmed.rsplit_once(':')
        && !host.is_empty()
        && !host.contains(':')
    {
        let port = port_str
            .parse::<u16>()
            .map_err(|_| io::Error::other("invalid encrypted DNS port"))?;
        return Ok((host.to_owned(), port));
    }
    Ok((trimmed.to_owned(), default_port))
}

async fn resolve_spec_ip(raw_ip: &str, sni: &str, protected: bool) -> io::Result<IpAddr> {
    if raw_ip != "?"
        && !raw_ip.is_empty()
        && let Ok(ip) = raw_ip.parse::<IpAddr>()
    {
        return Ok(ip);
    }
    resolve_bootstrap_ip(sni, protected).await
}

const BOOTSTRAP_TTL: Duration = Duration::from_secs(300);

fn bootstrap_cache() -> &'static Mutex<HashMap<String, (IpAddr, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (IpAddr, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

async fn resolve_bootstrap_ip(host: &str, protected: bool) -> io::Result<IpAddr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(ip);
    }
    let key = host.to_ascii_lowercase();
    {
        let cache = bootstrap_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((ip, at)) = cache.get(&key)
            && at.elapsed() < BOOTSTRAP_TTL
        {
            return Ok(*ip);
        }
    }
    let query = build_a_query(&key)?;
    for server in [
        SocketAddr::from(([1, 1, 1, 1], 53)),
        SocketAddr::from(([9, 9, 9, 9], 53)),
        SocketAddr::from(([8, 8, 8, 8], 53)),
    ] {
        if let Ok(reply) = forward_udp_dns(server, &query, protected).await
            && let Some(ip) = parse_first_a_answer(&reply)
        {
            let mut cache = bootstrap_cache()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.insert(key, (ip, Instant::now()));
            return Ok(ip);
        }
    }
    Err(io::Error::other(format!(
        "could not bootstrap encrypted DNS host {host}"
    )))
}

fn build_a_query(host: &str) -> io::Result<Vec<u8>> {
    let mut pkt = vec![
        0x12, 0x34, // ID
        0x01, 0x00, // RD=1
        0x00, 0x01, // QDCOUNT=1
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    for label in host.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(io::Error::other("invalid DNS bootstrap host"));
        }
        pkt.push(u8::try_from(label.len()).map_err(|_| io::Error::other("label too long"))?);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.extend_from_slice(&[0x00, 0x00, 0x01, 0x00, 0x01]); // QTYPE=A, QCLASS=IN
    Ok(pkt)
}

fn parse_first_a_answer(msg: &[u8]) -> Option<IpAddr> {
    if msg.len() < 12 {
        return None;
    }
    let qdcount = u16::from_be_bytes([msg[4], msg[5]]);
    let ancount = u16::from_be_bytes([msg[6], msg[7]]);
    let mut off = 12usize;
    for _ in 0..qdcount {
        off = skip_dns_name(msg, off)?;
        off = off.checked_add(4)?;
        if off > msg.len() {
            return None;
        }
    }
    for _ in 0..ancount {
        off = skip_dns_name(msg, off)?;
        if off + 10 > msg.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([msg[off], msg[off + 1]]);
        let rclass = u16::from_be_bytes([msg[off + 2], msg[off + 3]]);
        let rdlen = usize::from(u16::from_be_bytes([msg[off + 8], msg[off + 9]]));
        off += 10;
        let rdata = msg.get(off..off + rdlen)?;
        if rtype == 1 && rclass == 1 && rdlen == 4 {
            return Some(IpAddr::V4(Ipv4Addr::new(
                rdata[0], rdata[1], rdata[2], rdata[3],
            )));
        }
        off += rdlen;
    }
    None
}

fn skip_dns_name(msg: &[u8], mut off: usize) -> Option<usize> {
    for _ in 0..64 {
        let len = *msg.get(off)?;
        if len == 0 {
            return Some(off + 1);
        }
        if len & 0xc0 == 0xc0 {
            msg.get(off + 1)?;
            return Some(off + 2);
        }
        if len & 0xc0 != 0 {
            return None;
        }
        off = off.checked_add(1 + usize::from(len))?;
    }
    None
}

fn parse_udp_addr(spec: &str) -> SocketAddr {
    let trimmed = spec
        .trim()
        .strip_prefix("udp ")
        .unwrap_or(spec.trim())
        .trim();
    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        return addr;
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return SocketAddr::new(ip, 53);
    }
    SocketAddr::from(([1, 1, 1, 1], 53))
}

async fn connect_tcp(addr: SocketAddr, protected: bool) -> io::Result<std::net::TcpStream> {
    let sock = match addr {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    if protected {
        set_fwmark(sock.as_raw_fd())?;
    }
    let stream = tokio::time::timeout(DNS_TIMEOUT, sock.connect(addr))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "dns tcp connect timeout"))??;
    let std_stream = stream.into_std()?;
    std_stream.set_nonblocking(false)?;
    std_stream.set_read_timeout(Some(DNS_TIMEOUT))?;
    std_stream.set_write_timeout(Some(DNS_TIMEOUT))?;
    Ok(std_stream)
}

async fn doh_exchange(
    addr: SocketAddr,
    sni: String,
    path: String,
    query: Vec<u8>,
    protected: bool,
) -> io::Result<Vec<u8>> {
    let key: DohPoolKey = (addr, sni.clone(), protected);
    if let Some(pooled) = take_pooled_doh(&key) {
        let sni_try = sni.clone();
        let path_try = path.clone();
        let query_try = query.clone();
        let key_try = key.clone();
        let reused = tokio::task::spawn_blocking(move || {
            run_doh_on_stream(pooled, &sni_try, &path_try, &query_try, key_try)
        })
        .await
        .map_err(|e| io::Error::other(e.to_string()))?;
        if let Ok(body) = reused {
            return Ok(body);
        }
    }
    let std_stream = connect_tcp(addr, protected).await?;
    tokio::task::spawn_blocking(move || {
        let server_name = ServerName::try_from(sni.clone())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        let conn = ClientConnection::new(tls_config(), server_name)
            .map_err(|e| io::Error::other(e.to_string()))?;
        let tls = StreamOwned::new(conn, std_stream);
        run_doh_on_stream(tls, &sni, &path, &query, key)
    })
    .await
    .map_err(|e| io::Error::other(e.to_string()))?
}

fn run_doh_on_stream(
    mut tls: DohTlsStream,
    host_header: &str,
    path: &str,
    query: &[u8],
    pool_key: DohPoolKey,
) -> io::Result<Vec<u8>> {
    if !doh_path_ok(path) {
        return Err(io::Error::other("invalid DoH path"));
    }
    let path_clean = path.to_owned();
    let req = format!(
        "POST {path_clean} HTTP/1.1\r\n\
         Host: {host_header}\r\n\
         Content-Type: application/dns-message\r\n\
         Accept: application/dns-message\r\n\
         Connection: keep-alive\r\n\
         Content-Length: {}\r\n\r\n",
        query.len()
    );
    tls.write_all(req.as_bytes())?;
    tls.write_all(query)?;
    tls.flush()?;
    let mut reader = BufReader::with_capacity(4096, tls);
    let (body, keep_alive) = read_http_dns_body(&mut reader)?;
    if keep_alive && reader.buffer().is_empty() {
        return_pooled_doh(pool_key, reader.into_inner());
    }
    Ok(body)
}

async fn dot_exchange(
    addr: SocketAddr,
    sni: String,
    query: Vec<u8>,
    protected: bool,
) -> io::Result<Vec<u8>> {
    let std_stream = connect_tcp(addr, protected).await?;
    tokio::task::spawn_blocking(move || {
        let server_name = ServerName::try_from(sni)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        let conn = ClientConnection::new(tls_config(), server_name)
            .map_err(|e| io::Error::other(e.to_string()))?;
        let mut tls = StreamOwned::new(conn, std_stream);
        let len = u16::try_from(query.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "dns query too large"))?;
        tls.write_all(&len.to_be_bytes())?;
        tls.write_all(&query)?;
        tls.flush()?;
        let mut resp_len_buf = [0u8; 2];
        tls.read_exact(&mut resp_len_buf)?;
        let resp_len = usize::from(u16::from_be_bytes(resp_len_buf));
        if resp_len == 0 || resp_len > 65_535 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid dot response length",
            ));
        }
        let mut body = vec![0u8; resp_len];
        tls.read_exact(&mut body)?;
        Ok(body)
    })
    .await
    .map_err(|e| io::Error::other(e.to_string()))?
}

async fn forward_udp_dns(addr: SocketAddr, query: &[u8], protected: bool) -> io::Result<Vec<u8>> {
    let bind_addr = match addr {
        SocketAddr::V4(_) => "0.0.0.0:0",
        SocketAddr::V6(_) => "[::]:0",
    };
    let sock = UdpSocket::bind(bind_addr).await?;
    if protected {
        set_fwmark(sock.as_raw_fd())?;
    }
    sock.send_to(query, addr).await?;
    let mut buf = [0u8; 4096];
    let (len, _) = tokio::time::timeout(DNS_TIMEOUT, sock.recv_from(&mut buf))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "dns udp timeout"))??;
    Ok(buf[..len].to_vec())
}

fn read_http_dns_body(reader: &mut impl BufRead) -> io::Result<(Vec<u8>, bool)> {
    let mut status_line = String::new();
    let n = reader.read_line(&mut status_line)?;
    if n == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "eof before http status line",
        ));
    }
    let status_ok =
        status_line.starts_with("HTTP/1.1 200") || status_line.starts_with("HTTP/1.0 200");
    if !status_ok {
        return Err(io::Error::other(format!(
            "doh non-200 status: {}",
            status_line.trim()
        )));
    }
    let mut content_len = None;
    let mut keep_alive = status_line.starts_with("HTTP/1.1");
    let mut total_header = status_line.len();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "eof before http header end",
            ));
        }
        total_header += read;
        if total_header > 8192 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "doh response headers too large",
            ));
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("content-length") {
                content_len = val.parse::<usize>().ok();
            } else if key.eq_ignore_ascii_case("connection") {
                if val.eq_ignore_ascii_case("close") {
                    keep_alive = false;
                } else if val.eq_ignore_ascii_case("keep-alive") {
                    keep_alive = true;
                }
            }
        }
    }
    if let Some(len) = content_len {
        if len == 0 || len > 65_535 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid doh content-length",
            ));
        }
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body)?;
        return Ok((body, keep_alive));
    }
    let mut body = Vec::new();
    reader.take(65_535).read_to_end(&mut body)?;
    if body.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "empty doh body",
        ));
    }
    Ok((body, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query_for(name: &str) -> Vec<u8> {
        let mut query = vec![
            0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        for label in name.split('.') {
            query.push(u8::try_from(label.len()).expect("label"));
            query.extend_from_slice(label.as_bytes());
        }
        query.extend_from_slice(&[0, 0, 1, 0, 1]);
        query
    }

    #[test]
    fn tailscale_names_use_magic_dns() {
        assert!(tailscale_magic_query(&query_for("deploy.example.ts.net")));
        assert!(tailscale_magic_query(&query_for("TS.NET")));
        assert!(!tailscale_magic_query(&query_for("example.com")));
        assert!(!tailscale_magic_query(&query_for("ts.net.example.com")));
        assert!(!tailscale_magic_query(&[0x12, 0x34]));
    }

    #[test]
    fn udp_spec_uses_port_53() {
        assert_eq!(
            parse_udp_addr("udp 162.252.172.57"),
            "162.252.172.57:53".parse().unwrap()
        );
        assert_eq!(
            parse_udp_addr("162.252.172.57:5353"),
            "162.252.172.57:5353".parse().unwrap()
        );
    }

    #[test]
    fn parses_http_dns_response_body() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: 4\r\n\r\n\x12\x34\x81\x80";
        let (body, keep_alive) = read_http_dns_body(&mut &raw[..]).expect("body");
        assert_eq!(body, vec![0x12, 0x34, 0x81, 0x80]);
        assert!(keep_alive);

        let closed =
            b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 4\r\n\r\n\x12\x34\x81\x80";
        let (body2, keep_alive2) = read_http_dns_body(&mut &closed[..]).expect("body2");
        assert_eq!(body2, vec![0x12, 0x34, 0x81, 0x80]);
        assert!(!keep_alive2);
    }
}
