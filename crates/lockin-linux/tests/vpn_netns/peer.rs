//! Peer-namespace servers: HTTP, HTTPS, DNS, DoH, and a userspace WireGuard endpoint.

use std::io::{Read, Write};
use std::net::{TcpListener, UdpSocket};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};

use super::client::{
    DIRECT_HTTP_PORT, DOH_IP, HOLD_PORT, HTTPS_PORT, PEER_VETH, SERVICE_IP, SERVICE_IP6,
    TUNNEL_HTTP_PORT, TUNNEL_HTTPS_PORT, UDP_PORT, WG_PEER, run_cmd,
};

pub fn peer_requested() -> bool {
    std::env::var_os("LOCKIN_VPN_PEER").is_some()
}

pub fn run_peer() {
    serve_http("0.0.0.0", DIRECT_HTTP_PORT, "direct");
    serve_http6(SERVICE_IP6, DIRECT_HTTP_PORT, "direct6");
    serve_https(SERVICE_IP, HTTPS_PORT);
    serve_hold(HOLD_PORT);
    serve_udp(SERVICE_IP, UDP_PORT);
    serve_udp6(SERVICE_IP6, UDP_PORT);
    serve_doh();
    serve_dns("0.0.0.0");
    if std::env::var_os("LOCKIN_VPN_OVPN").is_some() {
        start_openvpn_peer();
    }
    if std::env::var_os("LOCKIN_VPN_WG").is_some() {
        start_wireguard_peer();
        wait_addr(WG_PEER);
        serve_http(WG_PEER, TUNNEL_HTTP_PORT, "tunnel");
        serve_https(WG_PEER, TUNNEL_HTTPS_PORT);
        serve_https(WG_PEER, HTTPS_PORT);
        serve_dns(WG_PEER);
    }
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

fn serve_http(bind: &str, port: u16, label: &'static str) {
    let listener = TcpListener::bind((bind, port)).unwrap_or_else(|err| {
        panic!("http bind {bind}:{port}: {err}");
    });
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || handle_http(stream, label));
        }
    });
}

fn serve_http6(bind: &str, port: u16, label: &'static str) {
    let addr = format!("[{bind}]:{port}");
    let mut listener = None;
    for _ in 0..40 {
        match TcpListener::bind(&addr) {
            Ok(bound) => {
                listener = Some(bound);
                break;
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
    let listener = listener.unwrap_or_else(|| panic!("http6 bind {addr}"));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || handle_http(stream, label));
        }
    });
}

fn serve_hold(port: u16) {
    let listener = TcpListener::bind(("0.0.0.0", port)).expect("hold bind");
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut stream = stream;
                let mut buf = [0u8; 64];
                while stream.read(&mut buf).unwrap_or(0) > 0 {}
            });
        }
    });
}

fn serve_udp(bind: &str, port: u16) {
    let Ok(socket) = UdpSocket::bind((bind, port)) else {
        return;
    };
    thread::spawn(move || {
        let mut buf = [0u8; 2048];
        while let Ok((n, from)) = socket.recv_from(&mut buf) {
            let _ = socket.send_to(&buf[..n], from);
        }
    });
}

fn serve_udp6(bind: &str, port: u16) {
    let addr = format!("[{bind}]:{port}");
    let Ok(socket) = UdpSocket::bind(&addr) else {
        return;
    };
    thread::spawn(move || {
        let mut buf = [0u8; 2048];
        while let Ok((n, from)) = socket.recv_from(&mut buf) {
            let _ = socket.send_to(&buf[..n], from);
        }
    });
}

fn handle_http(mut stream: std::net::TcpStream, label: &'static str) {
    note_source(&stream);
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut tmp) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
        if buf.len() > 8192 {
            break;
        }
    }
    let header_end = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map_or(buf.len(), |pos| pos + 4);
    let req = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let body = if req.starts_with("POST /upload") {
        let expected: usize = req
            .lines()
            .find_map(|line| {
                let (k, v) = line.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case("Content-Length")
                    .then(|| v.trim().parse().ok())
                    .flatten()
            })
            .unwrap_or(0);
        let mut received = buf.len().saturating_sub(header_end);
        let mut drain = [0u8; 32_768];
        while received < expected {
            match stream.read(&mut drain) {
                Ok(0) | Err(_) => break,
                Ok(n) => received += n,
            }
        }
        format!("uploaded={received}")
    } else if req.contains("GET /big") {
        "x".repeat(400 * 1024)
    } else {
        format!("lockin-{label}")
    };
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes());
}

fn note_source(stream: &std::net::TcpStream) {
    let Ok(dir) = std::env::var("LOCKIN_VPN_SEEN") else {
        return;
    };
    if let Ok(addr) = stream.peer_addr() {
        let _ = std::fs::write(format!("{dir}/source"), addr.ip().to_string());
    }
}

fn serve_https(bind: &str, port: u16) {
    let cert = std::env::var("LOCKIN_VPN_CERT").expect("cert");
    let key = std::env::var("LOCKIN_VPN_KEY").expect("key");
    let listener = TcpListener::bind((bind, port)).unwrap_or_else(|err| {
        panic!("https bind {bind}:{port}: {err}");
    });
    thread::spawn(move || {
        let config = tls_server_config(&cert, &key);
        for stream in listener.incoming().flatten() {
            let config = Arc::clone(&config);
            thread::spawn(move || {
                note_source(&stream);
                let conn = rustls::ServerConnection::new(config).expect("tls");
                let mut tls = rustls::StreamOwned::new(conn, stream);
                let mut buf = [0u8; 1024];
                let _ = tls.read(&mut buf);
                let body = "lockin-tls";
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tls.write_all(reply.as_bytes());
            });
        }
    });
}

fn serve_doh() {
    let cert = std::env::var("LOCKIN_VPN_CERT").expect("cert");
    let key = std::env::var("LOCKIN_VPN_KEY").expect("key");
    let listener = TcpListener::bind((DOH_IP, 443)).expect("doh bind");
    thread::spawn(move || {
        let config = tls_server_config(&cert, &key);
        for stream in listener.incoming().flatten() {
            let config = Arc::clone(&config);
            thread::spawn(move || handle_doh(stream, config));
        }
    });
}

fn handle_doh(stream: std::net::TcpStream, config: Arc<rustls::ServerConfig>) {
    let conn = rustls::ServerConnection::new(config).expect("tls");
    let mut tls = rustls::StreamOwned::new(conn, stream);
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        match tls.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(_) => break,
        }
        if let Some(query) = http_body(&buf)
            && let Some(answer) = dns_answer(query)
        {
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                answer.len()
            );
            let _ = tls.write_all(reply.as_bytes());
            let _ = tls.write_all(&answer);
            return;
        }
    }
}

fn http_body(buf: &[u8]) -> Option<&[u8]> {
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    let header = std::str::from_utf8(&buf[..split]).ok()?;
    let len = header.lines().find_map(|line| {
        line.to_ascii_lowercase()
            .strip_prefix("content-length:")
            .and_then(|v| v.trim().parse::<usize>().ok())
    })?;
    let body = &buf[split + 4..];
    (body.len() >= len).then_some(&body[..len])
}

fn tls_server_config(cert: &str, key: &str) -> Arc<rustls::ServerConfig> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let certs = rustls_pemfile_certs(cert);
    let key = rustls_pemfile_key(key);
    Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .expect("server cert"),
    )
}

fn rustls_pemfile_certs(path: &str) -> Vec<rustls::pki_types::CertificateDer<'static>> {
    let file = std::fs::File::open(path).expect("cert file");
    let mut reader = std::io::BufReader::new(file);
    rustls_pemfile::certs(&mut reader)
        .collect::<Result<Vec<_>, _>>()
        .expect("certs")
}

fn rustls_pemfile_key(path: &str) -> rustls::pki_types::PrivateKeyDer<'static> {
    let file = std::fs::File::open(path).expect("key file");
    let mut reader = std::io::BufReader::new(file);
    rustls_pemfile::private_key(&mut reader)
        .expect("key read")
        .expect("key")
}

fn serve_dns(bind: &str) {
    let Ok(socket) = UdpSocket::bind((bind, 53)) else {
        return;
    };
    thread::spawn(move || {
        let mut buf = [0u8; 512];
        while let Ok((n, from)) = socket.recv_from(&mut buf) {
            if let Some(reply) = dns_answer(&buf[..n]) {
                let _ = socket.send_to(&reply, from);
            }
        }
    });
}

fn dns_answer(query: &[u8]) -> Option<Vec<u8>> {
    if query.len() < 12 {
        return None;
    }
    let qtype = question_type(query)?;
    let mut reply = query.to_vec();
    reply[2] = 0x81;
    reply[3] = 0x80;
    reply[6] = 0;
    reply[7] = 1;
    if qtype == 65 {
        reply.extend_from_slice(&[0xc0, 0x0c, 0x00, 0x41, 0x00, 0x01]);
        reply.extend_from_slice(&30u32.to_be_bytes());
        let ech = b"ech-secret-marker";
        let mut rdata = Vec::new();
        rdata.extend_from_slice(&1u16.to_be_bytes());
        rdata.push(0);
        rdata.extend_from_slice(&5u16.to_be_bytes());
        rdata.extend_from_slice(&u16::try_from(ech.len()).unwrap().to_be_bytes());
        rdata.extend_from_slice(ech);
        reply.extend_from_slice(&u16::try_from(rdata.len()).unwrap().to_be_bytes());
        reply.extend_from_slice(&rdata);
        return Some(reply);
    }
    let ip = dns_a();
    reply.extend_from_slice(&[0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01]);
    reply.extend_from_slice(&30u32.to_be_bytes());
    reply.extend_from_slice(&4u16.to_be_bytes());
    reply.extend_from_slice(&ip);
    Some(reply)
}

fn question_type(query: &[u8]) -> Option<u16> {
    let mut i = 12;
    while i < query.len() {
        let len = query[i] as usize;
        if len == 0 {
            i += 1;
            break;
        }
        i += 1 + len;
    }
    (i + 4 <= query.len()).then(|| u16::from_be_bytes([query[i], query[i + 1]]))
}

fn dns_a() -> [u8; 4] {
    let raw = std::env::var("LOCKIN_VPN_DNS_A").unwrap_or_else(|_| SERVICE_IP.to_owned());
    let mut out = [0u8; 4];
    for (i, part) in raw.split('.').enumerate() {
        out[i] = part.parse().unwrap_or(0);
    }
    out
}

include!("peer_hops.rs");
