//! Full async `tokio` TUN carrier driving `lockin_netcore::Session` on Linux.
//!
//! Multiplexes non-blocking `/dev/net/tun` reads/writes, `SO_MARK = 0x4c49` UDP/TCP upstream
//! sockets (`WireGuard`, `OpenVPN`, Multi-Hop), embedded Arti Tor (`set_socket_protect`),
//! `smoltcp` userspace forwarding, real `/proc` UID/app attribution, and live policy reloads.

use std::io;
use std::net::SocketAddr;
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lockin_netcore::{Egress, PollSend, Session, UpstreamRead};
use tokio::io::unix::AsyncFd;
use tokio::net::UdpSocket;
use tokio::sync::watch;

use crate::sock_owner::SocketOwnerCache;
use crate::tun::{Tun, set_fwmark};

const PACKET_BUF: usize = 65_536;

/// Registers `set_fwmark` as the Linux socket-protect hook for `lockin_netcore` (Arti Tor guards).
pub fn install_linux_socket_protect() {
    lockin_netcore::tor::set_socket_protect(Some(Arc::new(|fd| set_fwmark(fd).is_ok())));
}

/// Runs the async TUN + marked upstream UDP carrier loop until `shutdown` fires.
///
/// # Errors
/// Returns an IO error if the TUN or marked UDP socket cannot be configured.
pub async fn run_async_carrier(
    tun: Tun,
    session: Arc<Mutex<Session>>,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    install_linux_socket_protect();
    tun.set_nonblocking(true)?;
    // SAFETY/SOUNDNESS: `Tun` owns its `std::fs::File` fd for the entire lifetime of `AsyncFd`.
    #[allow(deprecated)]
    let async_tun = Arc::new(AsyncFd::new(tun)?);

    let upstream_udp = UdpSocket::bind("0.0.0.0:0").await?;
    set_fwmark(upstream_udp.as_raw_fd())?;

    let mut pkt_buf = vec![0u8; PACKET_BUF];
    let mut udp_buf = vec![0u8; PACKET_BUF];
    let mut scratch = vec![0u8; PACKET_BUF];
    let mut owner_cache = SocketOwnerCache::default();
    let mut tick = tokio::time::interval(Duration::from_millis(250));

    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            ready = async_tun.readable() => {
                let mut guard = ready?;
                match guard.try_io(|inner| inner.get_ref().read_packet_ref(&mut pkt_buf)) {
                    Ok(Ok(n)) if n > 0 => {
                        let owner = owner_cache.resolve_packet(&pkt_buf[..n]);
                        let now = now_unix_ms();
                        let action = {
                            let mut s = session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            s.on_packet(owner.uid, &owner.app_id, &pkt_buf[..n], now, &mut scratch)
                        };
                        match action {
                            Ok(dec) => match dec.egress {
                                Egress::Inject { len } => {
                                    let _ = write_tun_blocking(&async_tun, &scratch[..len]).await;
                                }
                                Egress::Upstream { len, endpoint } => {
                                    let _ = upstream_udp.send_to(&scratch[..len], endpoint).await;
                                }
                                Egress::ForwardDns | Egress::DirectDns => {
                                    let query = {
                                        let mut s = session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                        s.take_dns_forward()
                                    };
                                    if let Some((spec, query_bytes)) = query {
                                        let sess_clone = Arc::clone(&session);
                                        let tun_clone = Arc::clone(&async_tun);
                                        tokio::spawn(async move {
                                            let _ = forward_session_dns(
                                                &spec,
                                                query_bytes,
                                                sess_clone,
                                                tun_clone,
                                            )
                                            .await;
                                        });
                                    }
                                }
                                Egress::Drop | Egress::Straight { .. } | Egress::Relay { .. } => {}
                            },
                            Err(err) => tracing::debug!(%err, "netcore packet error"),
                        }
                    }
                    Ok(Ok(_)) => {}
                    Ok(Err(err)) if err.kind() == io::ErrorKind::WouldBlock => {}
                    Ok(Err(err)) => return Err(err),
                    Err(_would_block) => {}
                }
            }
            res = upstream_udp.recv_from(&mut udp_buf) => {
                if let Ok((len, from)) = res {
                    let now = now_unix_ms();
                    let read = {
                        let mut s = session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        s.receive_upstream(from, &udp_buf[..len], now, &mut scratch)
                    };
                    match read {
                        Ok(UpstreamRead::ToTun { len }) => {
                            let _ = write_tun_blocking(&async_tun, &scratch[..len]).await;
                        }
                        Ok(UpstreamRead::ToPeer { len, endpoint }) => {
                            let _ = upstream_udp.send_to(&scratch[..len], endpoint).await;
                        }
                        Ok(UpstreamRead::None) => {}
                        Err(err) => tracing::debug!(%err, "netcore receive_upstream error"),
                    }
                }
            }
            _ = tick.tick() => {
                let now = now_unix_ms();
                let poll = {
                    let mut s = session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    s.poll(now, &mut scratch)
                };
                if let Ok(PollSend::Datagram { len, endpoint }) = poll {
                    let _ = upstream_udp.send_to(&scratch[..len], endpoint).await;
                }
            }
        }
    }
    Ok(())
}

async fn write_tun_blocking(tun: &AsyncFd<Tun>, bytes: &[u8]) -> io::Result<()> {
    loop {
        let mut guard = tun.writable().await?;
        match guard.try_io(|inner| inner.get_ref().write_packet_ref(bytes)) {
            Ok(Ok(_)) => return Ok(()),
            Ok(Err(err)) if err.kind() == io::ErrorKind::WouldBlock => {}
            Ok(Err(err)) => return Err(err),
            Err(_would_block) => {}
        }
    }
}

async fn forward_session_dns(
    spec: &str,
    query: Vec<u8>,
    session: Arc<Mutex<Session>>,
    tun: Arc<AsyncFd<Tun>>,
) -> io::Result<()> {
    let sock = UdpSocket::bind("0.0.0.0:0").await?;
    set_fwmark(sock.as_raw_fd())?;
    let upstream: SocketAddr = parse_dns_spec(spec);
    sock.send_to(&query, upstream).await?;
    let mut buf = [0u8; 4096];
    let (len, _) = tokio::time::timeout(Duration::from_secs(3), sock.recv_from(&mut buf))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "dns timeout"))??;
    let mut scratch = vec![0u8; 4096];
    let now = now_unix_ms();
    let reply_len = {
        let mut s = session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        s.receive_dns(&buf[..len], now, &mut scratch).ok().flatten()
    };
    if let Some(n) = reply_len {
        let _ = write_tun_blocking(&tun, &scratch[..n]).await;
    }
    Ok(())
}

fn parse_dns_spec(spec: &str) -> SocketAddr {
    let trimmed = spec.trim();
    if let Ok(addr) = trimmed.parse::<SocketAddr>() {
        return addr;
    }
    if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
        return SocketAddr::new(ip, 53);
    }
    SocketAddr::from(([1, 1, 1, 1], 53))
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
