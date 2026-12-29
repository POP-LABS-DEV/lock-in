//! Daemon relay calls to `https://lockin.poplabs.dev:443`.
//!
//! The UI supplies a relative path, a method, a few headers, and a body.
//! This module builds the URL, checks the peer already passed `require_ui`,
//! and dials on a socket bound to the physical interface (`IP_BOUND_IF`).
//! macOS has no `SO_MARK`; binding keeps the call off utun while Direct mode
//! is on and while a WireGuard handshake is down.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use lockin_proto::ipc::v1::{
    GetTunnelReadinessResponse, RelayCallRequest, RelayCallResponse, RelayWatchRequest,
    RelayWatchResponse, TunnelPlane,
};
use lockin_proto::network::v1::NetworkHealth;
use prost::Message;
use rustls::ClientConfig;
use rustls::RootCertStore;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpSocket;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio_rustls::TlsConnector;
use tokio_stream::Stream;
use tokio_stream::wrappers::ReceiverStream;
use tonic::Status;

use super::DaemonState;

const ORIGIN_HOST: &str = "lockin.poplabs.dev";
const ORIGIN_PORT: u16 = 443;
const WATCH_PATH: &str = "/lockin.relay.v1.SyncService/WatchAccount";
const MAX_REQUEST_BYTES: usize = 2 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MAX_IN_FLIGHT: usize = 8;
const MAX_HEADERS: usize = 32;
const MAX_HEADER_VALUE: usize = 8 * 1024;
const UNARY_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const WATCH_IDLE: Duration = Duration::from_secs(300);

const ALLOWED_HEADERS: &[&str] = &[
    "authorization",
    "content-type",
    "grpc-accept-encoding",
    "grpc-encoding",
    "grpc-message",
    "grpc-status",
    "grpc-timeout",
    "te",
    "user-agent",
];

const RELAY_SERVICES: &[&str] = &[
    "Catalog",
    "Device",
    "Emergency",
    "Pairing",
    "Relay",
    "Share",
    "Sync",
];

pub(crate) type WatchStream =
    Pin<Box<dyn Stream<Item = Result<RelayWatchResponse, Status>> + Send>>;

#[derive(Debug)]
struct CheckedCall {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

/// Carrier flag plus the packet session. Does not open a socket.
pub(crate) fn tunnel_readiness(state: &DaemonState) -> GetTunnelReadinessResponse {
    let (service_running, dns_only, saved_upstream) = {
        let meta = state
            .net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (meta.running, meta.dns_only, meta.active_id.clone())
    };
    let session_upstream = lockin_ffi::net::net_active_id().unwrap_or_default();
    let handshake_live = lockin_ffi::net::net_health(DaemonState::now_unix_ms())
        .ok()
        .and_then(|bytes| NetworkHealth::decode(bytes.as_slice()).ok())
        .is_some_and(|health| health.upstream_connected);
    let (handshake_live, plane) = readiness_from(
        service_running,
        dns_only,
        &session_upstream,
        &saved_upstream,
        handshake_live,
    );
    GetTunnelReadinessResponse {
        handshake_live,
        plane: i32::from(plane),
    }
}

/// `handshake_live` is the boringtun bit only while a full-VPN upstream is selected.
///
/// Off ignores a saved profile. Direct (no upstream) and DNS-only do not report
/// the full-VPN plane. A selected upstream with no handshake stays `FullVpn`.
fn readiness_from(
    service_running: bool,
    dns_only: bool,
    session_upstream: &str,
    saved_upstream: &str,
    handshake_live: bool,
) -> (bool, TunnelPlane) {
    if !service_running {
        return (false, TunnelPlane::Off);
    }
    let selected = !dns_only && (!session_upstream.is_empty() || !saved_upstream.is_empty());
    if !selected {
        return (false, TunnelPlane::LocalDirect);
    }
    (handshake_live, TunnelPlane::FullVpn)
}

/// One HTTPS call on a physical-interface socket.
///
/// # Errors
///
/// `invalid_argument` for a bad method, path, header, or body.
/// `resource_exhausted` when eight calls are in flight or the response exceeds 16 MiB.
/// `deadline_exceeded` after 20 seconds.
/// `unavailable` when the bind, DNS, TCP, or TLS step fails. A failed bind does not connect.
pub(crate) async fn relay_call(request: RelayCallRequest) -> Result<RelayCallResponse, Status> {
    let checked = validate_request(request, false)?;
    let _permit = acquire()?;
    match tokio::time::timeout(UNARY_TIMEOUT, unary_exchange(checked)).await {
        Ok(result) => result,
        Err(_) => Err(Status::deadline_exceeded("relay timeout")),
    }
}

/// `WatchAccount` only. Other paths are `invalid_argument`.
///
/// # Errors
///
/// Same codes as [`relay_call`], plus `deadline_exceeded` when the stream is idle for 5 minutes.
pub(crate) fn relay_watch(request: RelayWatchRequest) -> Result<WatchStream, Status> {
    let checked = validate_request(
        RelayCallRequest {
            method: request.method,
            path: request.path,
            headers: request.headers,
            body: request.body,
        },
        true,
    )?;
    let permit = acquire()?;
    let (tx, rx) = mpsc::channel(8);
    let tx_err = tx.clone();
    tokio::spawn(async move {
        let _permit = permit;
        if let Err(err) = watch_loop(checked, tx).await {
            let _ = tx_err.send(Err(err)).await;
        }
    });
    Ok(Box::pin(ReceiverStream::new(rx)))
}

fn in_flight() -> &'static Arc<Semaphore> {
    static SLOTS: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SLOTS.get_or_init(|| Arc::new(Semaphore::new(MAX_IN_FLIGHT)))
}

fn acquire() -> Result<OwnedSemaphorePermit, Status> {
    // Tokio 1.54 takes `Arc<Semaphore>` by value. Cloning the handle does not
    // add a permit; it only lets this call try to take one.
    Arc::clone(in_flight())
        .try_acquire_owned()
        .map_err(|_| Status::resource_exhausted("relay busy"))
}

fn validate_request(request: RelayCallRequest, watch: bool) -> Result<CheckedCall, Status> {
    let method = canonical_method(&request.method)?;
    let path = canonical_path(&request.path)?;
    if watch && path != WATCH_PATH {
        return Err(Status::invalid_argument("watch_path"));
    }
    if request.headers.len() > MAX_HEADERS {
        return Err(Status::invalid_argument("header"));
    }
    let mut headers = Vec::with_capacity(request.headers.len());
    for (name, value) in &request.headers {
        let name = name.trim().to_ascii_lowercase();
        if !ALLOWED_HEADERS.contains(&name.as_str())
            || value.len() > MAX_HEADER_VALUE
            || header_value_rejected(value)
        {
            return Err(Status::invalid_argument("header"));
        }
        headers.push((name, value.clone()));
    }
    if request.body.len() > MAX_REQUEST_BYTES {
        return Err(Status::invalid_argument("body"));
    }
    Ok(CheckedCall {
        method,
        path,
        headers,
        body: request.body,
    })
}

fn canonical_method(method: &str) -> Result<String, Status> {
    if method.len() > 16 {
        return Err(Status::invalid_argument("method"));
    }
    let method = method.to_ascii_uppercase();
    match method.as_str() {
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" => Ok(method),
        _ => Err(Status::invalid_argument("method")),
    }
}

fn canonical_path(path: &str) -> Result<String, Status> {
    if path.len() > 256 || path_rejected(path) || !service_path(path) {
        return Err(Status::invalid_argument("path"));
    }
    Ok(path.to_owned())
}

fn path_rejected(path: &str) -> bool {
    path.is_empty()
        || !path.starts_with('/')
        || path.contains("..")
        || path.contains('?')
        || path.contains("://")
        || path.contains('\\')
        || path.contains('%')
        || path.contains('#')
        || path.contains('@')
        || path.contains(':')
        || path.contains("//")
        || path.contains('\0')
        || path.chars().any(char::is_whitespace)
}

fn service_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/lockin.") else {
        return false;
    };
    let Some((service, method)) = rest.split_once('/') else {
        return false;
    };
    if !method_token(method) {
        return false;
    }
    if service == "author.v1.AuthorService" {
        return true;
    }
    let Some(name) = service
        .strip_prefix("relay.v1.")
        .and_then(|rest| rest.strip_suffix("Service"))
    else {
        return false;
    };
    RELAY_SERVICES.contains(&name)
}

fn method_token(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => chars.all(|c| c.is_ascii_alphanumeric()),
        _ => false,
    }
}

fn header_value_rejected(value: &str) -> bool {
    value
        .bytes()
        .any(|byte| byte == b'\r' || byte == b'\n' || byte == 0)
        || value.contains("://")
        || value.contains('\\')
        || hyper::header::HeaderValue::from_str(value).is_err()
}

fn pinned_uri(path: &str) -> String {
    format!("https://{ORIGIN_HOST}{path}")
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(key, _)| key == name)
}

fn build_request(checked: CheckedCall) -> Result<hyper::Request<Full<Bytes>>, Status> {
    let mut builder = hyper::Request::builder()
        .method(checked.method.as_str())
        .uri(pinned_uri(&checked.path))
        .header(hyper::header::HOST, ORIGIN_HOST);
    if !has_header(&checked.headers, "te") {
        builder = builder.header("te", "trailers");
    }
    if !has_header(&checked.headers, "user-agent") {
        builder = builder.header(hyper::header::USER_AGENT, "lockind");
    }
    for (name, value) in &checked.headers {
        builder = builder.header(name, value);
    }
    builder
        .body(Full::new(Bytes::from(checked.body)))
        .map_err(|err| Status::internal(format!("relay request: {err}")))
}

async fn unary_exchange(checked: CheckedCall) -> Result<RelayCallResponse, Status> {
    let response = open_response(checked).await?;
    let http_status = i32::from(response.status().as_u16());
    let headers = response.headers().clone();
    let (body, trailers) = read_capped(response.into_body(), MAX_RESPONSE_BYTES).await?;
    Ok(RelayCallResponse {
        http_status,
        headers: copy_headers(&headers, &trailers),
        body,
    })
}

async fn watch_loop(
    checked: CheckedCall,
    tx: mpsc::Sender<Result<RelayWatchResponse, Status>>,
) -> Result<(), Status> {
    let response = match tokio::time::timeout(UNARY_TIMEOUT, open_response(checked)).await {
        Ok(result) => result?,
        Err(_) => return Err(Status::deadline_exceeded("relay timeout")),
    };
    let http_status = i32::from(response.status().as_u16());
    let headers = response.headers().clone();
    let mut body = response.into_body();
    let mut sent = false;
    loop {
        // Headers already arrived. WatchAccount can sit quiet until the account
        // changes, so the idle cap covers that wait. Dropping the IPC stream
        // closes the channel and releases the in-flight permit.
        let frame = tokio::select! {
            () = tx.closed() => return Ok(()),
            result = tokio::time::timeout(WATCH_IDLE, body.frame()) => result,
        };
        let frame = match frame {
            Ok(next) => next
                .transpose()
                .map_err(|err| Status::unavailable(format!("relay watch: {err}")))?,
            Err(_) => return Err(Status::deadline_exceeded("relay watch idle")),
        };
        let Some(frame) = frame else {
            break;
        };
        match frame.into_data() {
            Ok(data) => {
                if data.len() > MAX_RESPONSE_BYTES {
                    return Err(Status::resource_exhausted("relay response too large"));
                }
                let chunk = RelayWatchResponse {
                    data: data.to_vec(),
                    http_status: if sent { 0 } else { http_status },
                    headers: if sent {
                        HashMap::new()
                    } else {
                        copy_headers(&headers, &hyper::HeaderMap::new())
                    },
                };
                sent = true;
                if tx.send(Ok(chunk)).await.is_err() {
                    return Ok(());
                }
            }
            Err(frame) => {
                if let Ok(trailers) = frame.into_trailers() {
                    let chunk_headers = if sent {
                        copy_headers(&hyper::HeaderMap::new(), &trailers)
                    } else {
                        copy_headers(&headers, &trailers)
                    };
                    sent = true;
                    let chunk = RelayWatchResponse {
                        data: Vec::new(),
                        http_status,
                        headers: chunk_headers,
                    };
                    if tx.send(Ok(chunk)).await.is_err() {
                        return Ok(());
                    }
                }
            }
        }
    }
    if !sent {
        let chunk = RelayWatchResponse {
            data: Vec::new(),
            http_status,
            headers: copy_headers(&headers, &hyper::HeaderMap::new()),
        };
        let _ = tx.send(Ok(chunk)).await;
    }
    Ok(())
}

async fn open_response(
    checked: CheckedCall,
) -> Result<hyper::Response<hyper::body::Incoming>, Status> {
    let addrs = resolve_origin().await?;
    let request = build_request(checked)?;
    let mut sender = dial_marked_h2(&addrs).await?;
    sender
        .send_request(request)
        .await
        .map_err(|err| Status::unavailable(format!("relay http: {err}")))
}

async fn dial_marked_h2(
    addrs: &[SocketAddr],
) -> Result<hyper::client::conn::http2::SendRequest<Full<Bytes>>, Status> {
    if addrs.is_empty() {
        return Err(Status::unavailable("relay dns empty"));
    }
    let mut last = Status::unavailable("relay connect failed");
    for addr in addrs {
        match dial_one(*addr).await {
            Ok(sender) => return Ok(sender),
            Err(err) => {
                tracing::debug!(%addr, error = %err, "relay dial failed");
                last = Status::unavailable("relay connect failed");
            }
        }
    }
    Err(last)
}

async fn dial_one(
    addr: SocketAddr,
) -> io::Result<hyper::client::conn::http2::SendRequest<Full<Bytes>>> {
    let tcp = connect_marked(addr).await?;
    let tls = tls_handshake(tcp).await?;
    let io = TokioIo::new(tls);
    let mut builder = hyper::client::conn::http2::Builder::new(TokioExecutor::new());
    builder.timer(TokioTimer::new());
    let (sender, connection) = builder
        .handshake(io)
        .await
        .map_err(|err| io::Error::other(err.to_string()))?;
    tokio::spawn(async move {
        if let Err(err) = connection.await {
            tracing::debug!(error = %err, "relay http2 connection ended");
        }
    });
    Ok(sender)
}

/// Bind the control socket to the physical interface before `connect`.
fn mark_control_socket(fd: i32) -> io::Result<()> {
    lockin_netmacos::bind_physical(fd)
}

async fn connect_marked(addr: SocketAddr) -> io::Result<tokio::net::TcpStream> {
    let sock = match addr {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    // The default route may be utun. Fail closed if the physical bind is refused.
    mark_control_socket(sock.as_raw_fd())?;
    match tokio::time::timeout(CONNECT_TIMEOUT, sock.connect(addr)).await {
        Ok(result) => result,
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "relay connect timeout",
        )),
    }
}

async fn tls_handshake<S>(tcp: S) -> io::Result<tokio_rustls::client::TlsStream<S>>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let name = ServerName::try_from(ORIGIN_HOST)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err.to_string()))?;
    let connector = TlsConnector::from(tls_config()?);
    match tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(name, tcp)).await {
        Ok(result) => result.map_err(|err| io::Error::other(err.to_string())),
        Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, "relay tls timeout")),
    }
}

fn tls_config() -> io::Result<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if let Some(config) = CONFIG.get() {
        return Ok(Arc::clone(config));
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|err| io::Error::other(err.to_string()))?;
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let mut config = builder.with_root_certificates(roots).with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let config = Arc::new(config);
    let _ = CONFIG.set(Arc::clone(&config));
    Ok(config)
}

async fn read_capped(
    mut body: hyper::body::Incoming,
    cap: usize,
) -> Result<(Vec<u8>, hyper::HeaderMap), Status> {
    let mut buf = Vec::new();
    let mut trailers = hyper::HeaderMap::new();
    while let Some(frame) = body
        .frame()
        .await
        .transpose()
        .map_err(|err| Status::unavailable(format!("relay body: {err}")))?
    {
        match frame.into_data() {
            Ok(data) => {
                if buf.len().saturating_add(data.len()) > cap {
                    return Err(Status::resource_exhausted("relay response too large"));
                }
                buf.extend_from_slice(&data);
            }
            Err(frame) => {
                if let Ok(map) = frame.into_trailers() {
                    trailers.extend(map);
                }
            }
        }
    }
    Ok((buf, trailers))
}

fn copy_headers(
    headers: &hyper::HeaderMap,
    trailers: &hyper::HeaderMap,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for map in [headers, trailers] {
        for (name, value) in map {
            if !ALLOWED_HEADERS.contains(&name.as_str()) {
                continue;
            }
            let Ok(text) = value.to_str() else {
                continue;
            };
            out.insert(name.as_str().to_owned(), text.to_owned());
        }
    }
    out
}

async fn resolve_origin() -> Result<Vec<SocketAddr>, Status> {
    let (txid, query) = dns_query(ORIGIN_HOST, 1);
    let mut saw_empty = false;
    for spec in resolver_specs() {
        match crate::dns::resolve_dns_spec(&spec, &query, true).await {
            Ok(bytes) => {
                let mut ips = parse_ips(&bytes, txid);
                ips.truncate(8);
                if !ips.is_empty() {
                    return Ok(ips
                        .into_iter()
                        .map(|ip| SocketAddr::new(ip, ORIGIN_PORT))
                        .collect());
                }
                saw_empty = true;
            }
            Err(err) => {
                tracing::debug!(resolver = %spec, error = %err, "relay dns lookup failed");
            }
        }
    }
    if saw_empty {
        Err(Status::unavailable("relay dns empty"))
    } else {
        Err(Status::unavailable("relay dns failed"))
    }
}

fn resolver_specs() -> Vec<String> {
    let text = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    resolvers_from(&text)
}

fn resolvers_from(text: &str) -> Vec<String> {
    let mut specs = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() != Some("nameserver") {
            continue;
        }
        let Some(addr) = parts.next() else {
            continue;
        };
        if usable_resolver(addr) {
            specs.push(addr.to_owned());
        }
        if specs.len() == 3 {
            break;
        }
    }
    for fallback in ["1.1.1.1", "9.9.9.9"] {
        if !specs.iter().any(|spec| spec == fallback) {
            specs.push(fallback.to_owned());
        }
    }
    specs
}

fn usable_resolver(addr: &str) -> bool {
    let addr = addr.trim();
    if addr.is_empty() || addr.starts_with("127.") || addr == "::1" || addr == "0.0.0.0" {
        return false;
    }
    addr.parse::<IpAddr>().is_ok()
}

fn dns_txid() -> u16 {
    let mut buf = [0u8; 2];
    for path in ["/dev/urandom", "/dev/random"] {
        if let Ok(mut file) = std::fs::File::open(path) {
            use std::io::Read;
            if file.read_exact(&mut buf).is_ok() {
                return u16::from_be_bytes(buf);
            }
        }
    }
    // Last resort still avoids the historical static 0x4c49 identifier.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(1);
    u16::try_from(nanos & 0xffff).unwrap_or(1) | 1
}

fn dns_query(name: &str, qtype: u16) -> (u16, Vec<u8>) {
    let txid = dns_txid();
    let mut msg = Vec::with_capacity(64);
    msg.extend_from_slice(&txid.to_be_bytes());
    msg.extend_from_slice(&[0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in name.split('.') {
        let bytes = label.as_bytes();
        let len = u8::try_from(bytes.len()).unwrap_or(0);
        msg.push(len);
        msg.extend_from_slice(bytes);
    }
    msg.push(0);
    msg.extend_from_slice(&qtype.to_be_bytes());
    msg.extend_from_slice(&1u16.to_be_bytes());
    (txid, msg)
}

fn parse_ips(msg: &[u8], expected_id: u16) -> Vec<IpAddr> {
    if msg.len() < 12 {
        return Vec::new();
    }
    let id = u16::from_be_bytes([msg[0], msg[1]]);
    if id != expected_id {
        return Vec::new();
    }
    let flags = u16::from_be_bytes([msg[2], msg[3]]);
    if flags & 0x8000 == 0 {
        return Vec::new();
    }
    let questions = usize::from(u16::from_be_bytes([msg[4], msg[5]]));
    let records = usize::from(u16::from_be_bytes([msg[6], msg[7]]))
        .saturating_add(usize::from(u16::from_be_bytes([msg[8], msg[9]])))
        .saturating_add(usize::from(u16::from_be_bytes([msg[10], msg[11]])));
    let mut index = 12;
    for _ in 0..questions {
        let Some(next) = skip_name(msg, index) else {
            return Vec::new();
        };
        let Some(next) = next.checked_add(4) else {
            return Vec::new();
        };
        if next > msg.len() {
            return Vec::new();
        }
        index = next;
    }
    let mut ips = Vec::new();
    for _ in 0..records {
        let Some(next) = skip_name(msg, index) else {
            break;
        };
        if next + 10 > msg.len() {
            break;
        }
        let kind = u16::from_be_bytes([msg[next], msg[next + 1]]);
        let rdlen = usize::from(u16::from_be_bytes([msg[next + 8], msg[next + 9]]));
        let data = next + 10;
        let Some(end) = data.checked_add(rdlen) else {
            break;
        };
        if end > msg.len() {
            break;
        }
        if kind == 1 && rdlen == 4 {
            ips.push(IpAddr::V4(Ipv4Addr::new(
                msg[data],
                msg[data + 1],
                msg[data + 2],
                msg[data + 3],
            )));
        } else if kind == 28 && rdlen == 16 {
            let mut octets = [0_u8; 16];
            octets.copy_from_slice(&msg[data..end]);
            ips.push(IpAddr::V6(Ipv6Addr::from(octets)));
        }
        index = end;
    }
    ips
}

fn skip_name(msg: &[u8], start: usize) -> Option<usize> {
    let mut index = start;
    let mut hops = 0;
    loop {
        if index >= msg.len() || hops > 16 {
            return None;
        }
        let len = msg[index];
        if len == 0 {
            return Some(index + 1);
        }
        if len & 0xc0 == 0xc0 {
            if index + 1 >= msg.len() {
                return None;
            }
            return Some(index + 2);
        }
        if len > 63 {
            return None;
        }
        index = index.checked_add(1 + usize::from(len))?;
        hops += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ALLOWED_HEADERS, MAX_REQUEST_BYTES, ORIGIN_HOST, ORIGIN_PORT, WATCH_IDLE, WATCH_PATH,
        header_value_rejected, mark_control_socket, parse_ips, path_rejected, pinned_uri,
        readiness_from, resolvers_from, service_path, usable_resolver, validate_request,
    };
    use lockin_proto::ipc::v1::{RelayCallRequest, TunnelPlane};
    use std::collections::HashMap;
    use std::net::{IpAddr, Ipv4Addr};
    use std::os::fd::AsRawFd;
    use std::time::Duration;
    use tonic::Code;

    fn call(method: &str, path: &str, headers: HashMap<String, String>) -> RelayCallRequest {
        RelayCallRequest {
            method: method.to_owned(),
            path: path.to_owned(),
            headers,
            body: Vec::new(),
        }
    }

    fn reject(method: &str, path: &str, watch: bool) -> tonic::Status {
        validate_request(call(method, path, HashMap::new()), watch).expect_err("rejected")
    }

    fn assert_invalid(status: &tonic::Status, message: &str) {
        assert_eq!(status.code(), Code::InvalidArgument);
        assert_eq!(status.message(), message);
    }

    #[test]
    fn path_traversal_absolute_url_port_and_prefix_are_rejected() {
        let good = "/lockin.relay.v1.SyncService/PutSelfBlob";
        assert!(service_path(good));
        assert!(!path_rejected(good));
        validate_request(call("POST", good, HashMap::new()), false).unwrap();

        for path in [
            "/lockin.relay.v1.SyncService/../Admin",
            "/lockin.relay.v1.SyncService/../../etc/passwd",
            "../lockin.relay.v1.SyncService/Health",
            "/lockin.relay.v1.SyncService/%2e%2e/Health",
            "/lockin.relay.v1.SyncService/%2E%2E",
            "/lockin.relay.v1.SyncService/%252e%252e/Health",
            "https://lockin.poplabs.dev/lockin.relay.v1.SyncService/Health",
            "https://evil.example/lockin.relay.v1.SyncService/Health",
            "http://lockin.poplabs.dev/lockin.relay.v1.RelayService/Health",
            "https://lockin.poplabs.dev:444/lockin.relay.v1.RelayService/Health",
            "https://172.64.80.1:444/",
            "/lockin.relay.v1.RelayService/Health:444",
            "//evil.example/lockin.relay.v1.SyncService/Health",
            "/lockin.relay.v1.SyncService/Health?x=1",
            "/lockin.relay.v1.SyncService\\Health",
            "/lockin.other.v1.SyncService/Health",
            "/lockin.relay.v2.SyncService/Health",
            "/lockin.relay.v1.AdminService/Health",
            "/v1/lockin.relay.v1.SyncService/Health",
            "lockin.relay.v1.SyncService/Health",
            "/lockin.relay.v1.SyncService",
            "/lockin.author.v1.OtherService/Draft",
            "/lockin.author.v2.AuthorService/Draft",
        ] {
            assert_invalid(&reject("POST", path, false), "path");
        }
    }

    #[test]
    fn allowlisted_services_and_methods_pass() {
        for path in [
            "/lockin.relay.v1.DeviceService/RegisterDevice",
            "/lockin.relay.v1.PairingService/CreateLinkCode",
            "/lockin.relay.v1.SyncService/PutSelfBlob",
            "/lockin.relay.v1.CatalogService/GetSiteFavicon",
            "/lockin.relay.v1.RelayService/Health",
            "/lockin.relay.v1.ShareService/Ping",
            "/lockin.relay.v1.EmergencyService/Ping",
            "/lockin.author.v1.AuthorService/DraftRule",
        ] {
            validate_request(call("POST", path, HashMap::new()), false).unwrap();
        }
        for method in ["GET", "POST", "PUT", "PATCH", "DELETE", "get", "Post"] {
            validate_request(
                call(
                    method,
                    "/lockin.relay.v1.RelayService/Health",
                    HashMap::new(),
                ),
                false,
            )
            .unwrap();
        }
        for method in [
            "CONNECT", "TRACE", "OPTIONS", "HEAD", "", "PROPFIND", "post ",
        ] {
            assert_invalid(
                &reject(method, "/lockin.relay.v1.RelayService/Health", false),
                "method",
            );
        }
    }

    #[test]
    fn disallowed_headers_are_rejected() {
        for (name, value) in [
            ("cookie", "session=1"),
            ("Cookie", "session=1"),
            ("host", "evil.example"),
            (":authority", "evil.example"),
            ("x-forwarded-url", "https://evil.example/"),
            ("origin", "https://evil.example"),
            ("location", "https://evil.example/"),
            ("user-agent", "https://evil.example/browser"),
            ("authorization", "Bearer\r\nHost: evil.example"),
        ] {
            let mut headers = HashMap::new();
            headers.insert(name.to_owned(), value.to_owned());
            let status = validate_request(
                call("POST", "/lockin.relay.v1.SyncService/PutSelfBlob", headers),
                false,
            )
            .expect_err(name);
            assert_invalid(&status, "header");
        }
        let mut headers = HashMap::new();
        headers.insert("authorization".to_owned(), "Bearer token".to_owned());
        headers.insert("content-type".to_owned(), "application/grpc".to_owned());
        headers.insert("te".to_owned(), "trailers".to_owned());
        let checked = validate_request(
            call("POST", "/lockin.relay.v1.SyncService/PutSelfBlob", headers),
            false,
        )
        .unwrap();
        assert!(
            checked
                .headers
                .iter()
                .any(|(name, _)| name == "authorization")
        );
        assert!(!header_value_rejected("Bearer token"));
        assert!(ALLOWED_HEADERS.contains(&"grpc-timeout"));
    }

    #[test]
    fn relay_watch_accepts_only_watch_account() {
        validate_request(call("POST", WATCH_PATH, HashMap::new()), true).unwrap();
        assert_invalid(
            &reject("POST", "/lockin.relay.v1.SyncService/GetSelfBlob", true),
            "watch_path",
        );
        assert_invalid(
            &reject("POST", "/lockin.relay.v1.RelayService/Health", true),
            "watch_path",
        );
        assert_invalid(
            &reject(
                "POST",
                "https://lockin.poplabs.dev:444/lockin.relay.v1.SyncService/WatchAccount",
                true,
            ),
            "path",
        );
        assert_invalid(&reject("CONNECT", WATCH_PATH, true), "method");
    }

    #[test]
    fn request_body_cap_is_two_mib() {
        let mut request = call(
            "POST",
            "/lockin.relay.v1.RelayService/Health",
            HashMap::new(),
        );
        request.body = vec![0; MAX_REQUEST_BYTES];
        validate_request(request, false).unwrap();
        let mut over = call(
            "POST",
            "/lockin.relay.v1.RelayService/Health",
            HashMap::new(),
        );
        over.body = vec![0; MAX_REQUEST_BYTES + 1];
        let status = validate_request(over, false).expect_err("over cap");
        assert_invalid(&status, "body");
    }

    #[test]
    fn readiness_separates_off_direct_and_full_vpn() {
        assert_eq!(
            readiness_from(false, false, "wg", "wg", true),
            (false, TunnelPlane::Off)
        );
        assert_eq!(
            readiness_from(false, false, "", "saved-profile", false),
            (false, TunnelPlane::Off)
        );
        assert_eq!(
            readiness_from(true, false, "", "", false),
            (false, TunnelPlane::LocalDirect)
        );
        assert_eq!(
            readiness_from(true, true, "wg", "wg", false),
            (false, TunnelPlane::LocalDirect)
        );
        assert_eq!(
            readiness_from(true, false, "wg", "wg", false),
            (false, TunnelPlane::FullVpn)
        );
        assert_eq!(
            readiness_from(true, false, "", "wg", false),
            (false, TunnelPlane::FullVpn)
        );
        assert_eq!(
            readiness_from(true, false, "wg", "", true),
            (true, TunnelPlane::FullVpn)
        );
    }

    #[test]
    fn origin_is_pinned_to_port_443() {
        let uri = pinned_uri("/lockin.relay.v1.RelayService/Health");
        assert_eq!(
            uri,
            "https://lockin.poplabs.dev/lockin.relay.v1.RelayService/Health"
        );
        assert_eq!(ORIGIN_HOST, "lockin.poplabs.dev");
        assert_eq!(ORIGIN_PORT, 443);
        assert!(!uri.contains(":444"));
        assert!(!uri.contains("172.64.80.1"));
        assert_eq!(WATCH_IDLE, Duration::from_secs(300));
    }

    #[test]
    fn resolvers_skip_loopback_and_keep_a_public_fallback() {
        assert!(!usable_resolver("127.0.0.53"));
        assert!(!usable_resolver("127.0.0.1"));
        assert!(!usable_resolver("::1"));
        assert!(!usable_resolver(""));
        assert!(!usable_resolver("resolver.local"));
        assert!(usable_resolver("1.1.1.1"));
        assert!(usable_resolver("192.168.68.1"));
        let specs = resolvers_from("nameserver 127.0.0.53\nnameserver 192.168.68.1\n");
        assert_eq!(specs[0], "192.168.68.1");
        assert!(specs.contains(&"1.1.1.1".to_owned()));
        assert!(specs.iter().all(|spec| !spec.starts_with("127.")));
        let fallbacks = resolvers_from("");
        assert_eq!(fallbacks, vec!["1.1.1.1".to_owned(), "9.9.9.9".to_owned()]);
    }

    #[test]
    fn dns_answer_yields_the_address_and_ignores_a_query() {
        let (txid, mut msg) = super::dns_query("lockin.poplabs.dev", 1);
        msg[2] = 0x81;
        msg[3] = 0x80;
        msg[6] = 0;
        msg[7] = 2;
        msg.extend_from_slice(&[
            0xc0, 0x0c, 0x00, 0x05, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x01, 0x00,
        ]);
        msg.extend_from_slice(&[
            0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x04, 172, 64, 80, 1,
        ]);
        assert_eq!(
            parse_ips(&msg, txid),
            vec![IpAddr::V4(Ipv4Addr::new(172, 64, 80, 1))]
        );
        let (query_id, query) = super::dns_query("lockin.poplabs.dev", 1);
        assert_eq!(parse_ips(&query, query_id), Vec::<IpAddr>::new());
        assert_eq!(u16::from_be_bytes([query[0], query[1]]), query_id);
        let mut wrong = msg.clone();
        wrong[0] = 0;
        wrong[1] = 0;
        assert_eq!(parse_ips(&wrong, txid), Vec::<IpAddr>::new());
    }

    #[test]
    fn mark_control_socket_binds_physical_iface() {
        let sock = std::net::UdpSocket::bind("127.0.0.1:0").expect("udp");
        match mark_control_socket(sock.as_raw_fd()) {
            Ok(()) => {}
            Err(err) => {
                #[cfg(target_os = "macos")]
                assert!(
                    err.raw_os_error().is_some(),
                    "IP_BOUND_IF must succeed or return a Darwin errno, got {err}"
                );
                #[cfg(not(target_os = "macos"))]
                assert!(
                    err.raw_os_error().is_some()
                        || err.to_string().contains("no physical interface"),
                    "physical bind must succeed or fail closed, got {err}"
                );
            }
        }
    }
}
