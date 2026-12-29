//! DNS forwarder for the Mac carrier and the relay origin lookup.
//!
//! Direct queries bind `IP_BOUND_IF` so they leave on the physical interface.
//! `https://` DoH specs fail closed; they are never rewritten to plaintext UDP.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::os::fd::AsRawFd;
use std::time::Duration;

use tokio::net::UdpSocket;

/// Resolve `spec` (`ip`, `ip:port`, or `https://…`) for `query`.
///
/// # Errors
/// Socket, bind, timeout, parse failure, or a DoH spec that this UDP forwarder
/// cannot satisfy.
pub async fn resolve_dns_spec(spec: &str, query: &[u8], protected: bool) -> io::Result<Vec<u8>> {
    let _ = protected;
    if spec.trim().starts_with("https://") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "DoH spec refused; plaintext UDP fallback is disabled",
        ));
    }
    udp_query(parse_dns_addr(spec)?, query).await
}

fn parse_dns_addr(spec: &str) -> io::Result<SocketAddr> {
    let spec = spec.trim();
    if let Ok(addr) = spec.parse::<SocketAddr>() {
        return Ok(addr);
    }
    if let Ok(ip) = spec.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, 53));
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, "bad dns spec"))
}

async fn udp_query(addr: SocketAddr, query: &[u8]) -> io::Result<Vec<u8>> {
    let sock = UdpSocket::bind("0.0.0.0:0").await?;
    lockin_netmacos::bind_physical(sock.as_raw_fd())?;
    sock.send_to(query, addr).await?;
    let mut buf = vec![0u8; 4096];
    let (n, _) = tokio::time::timeout(Duration::from_secs(5), sock.recv_from(&mut buf))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "dns timeout"))??;
    buf.truncate(n);
    Ok(buf)
}
