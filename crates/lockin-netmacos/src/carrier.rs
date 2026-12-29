//! Async utun loop that feeds packets into the process-wide `lockin_ffi::net` session.
//!
//! Direct / Relay packets go through the smoltcp forwarder. DNS is answered or
//! forwarded. Upstream datagrams leave on a physical UDP socket (`IP_BOUND_IF`).

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use lockin_ffi::net::{
    ForwardSend, NetIo, net_forward_advance, net_forward_offer, net_forward_reply,
    net_forward_reset, net_forward_take_released, net_on_packet, net_poll, net_receive_dns,
    net_receive_upstream,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream, UdpSocket};
use tokio::sync::{mpsc, watch};

use crate::attrib::SocketOwnerCache;
use crate::bind::bind_physical;
use crate::utun::{Utun, strip_af_prefix};

const PACKET_BUF: usize = 65_536;
const MAX_FLOWS: usize = 2048;
const FLOW_QUEUE: usize = 512;

enum FlowHandle {
    Tcp { tx: mpsc::Sender<Vec<u8>> },
    Udp(Arc<UdpSocket>),
}

/// One-shot helper used by tests and the daemon.
pub struct CarrierLoop;

impl CarrierLoop {
    /// Runs until `shutdown` is true.
    ///
    /// # Errors
    /// IO error from the utun fd.
    pub async fn run(
        tun: Utun,
        session: Arc<Mutex<lockin_netcore::Session>>,
        shutdown: watch::Receiver<bool>,
    ) -> io::Result<()> {
        let _ = session;
        run_async_carrier(tun, shutdown, 1).await
    }
}

/// Packet loop. Does not poll for policy; it reads the utun as packets arrive.
///
/// # Errors
/// IO error from the utun fd.
pub async fn run_async_carrier(
    mut tun: Utun,
    mut shutdown: watch::Receiver<bool>,
    generation: u64,
) -> io::Result<()> {
    let mut frame = vec![0u8; PACKET_BUF];
    let mut owners = SocketOwnerCache::default();
    let (tun_tx, mut tun_rx) = mpsc::channel::<Vec<u8>>(512);
    let flows: Arc<Mutex<HashMap<u64, FlowHandle>>> = Arc::new(Mutex::new(HashMap::new()));
    let start = Instant::now();
    let upstream = physical_udp_tokio().await.ok();
    let mut udp_buf = vec![0u8; PACKET_BUF];
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(50));
    loop {
        if *shutdown.borrow() {
            break;
        }
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            Some(packet) = tun_rx.recv() => {
                let _ = tun.write_ip_packet(&packet);
            }
            read = tokio::task::spawn_blocking(|| ()) => {
                let _ = read;
                match tun.read_packet(&mut frame) {
                    Ok(n) if n > 4 => {
                        let packet = strip_af_prefix(&frame[..n]).to_vec();
                        let owner = owners.resolve_packet(&packet);
                        let now = now_unix_ms();
                        if let Ok(io_step) = net_on_packet(owner.uid, owner.app_id, packet, now) {
                            route_net_io(
                                io_step,
                                generation,
                                start,
                                &tun_tx,
                                upstream.as_ref(),
                                &flows,
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                    Err(err) => return Err(err),
                }
            }
            res = recv_upstream(upstream.as_ref(), &mut udp_buf) => {
                if let Ok((len, from)) = res
                    && let Ok(io_step) = net_receive_upstream(udp_buf[..len].to_vec(), from.to_string(), now_unix_ms())
                {
                    route_net_io(io_step, generation, start, &tun_tx, upstream.as_ref(), &flows);
                }
            }
            _ = tick.tick() => {
                let now = now_unix_ms();
                let mono = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
                if let Ok(polled) = net_poll(now)
                    && polled.tag != "idle"
                    && polled.tag != "none"
                {
                    route_net_io(polled, generation, start, &tun_tx, upstream.as_ref(), &flows);
                }
                if let Ok(advanced) = net_forward_advance(generation, mono) {
                    for packet in advanced.tun {
                        let _ = tun_tx.try_send(packet);
                    }
                }
                if let Ok(released) = net_forward_take_released(generation) {
                    let mut map = flows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    for id in released {
                        map.remove(&id);
                    }
                }
            }
        }
    }
    Ok(())
}

async fn recv_upstream(
    sock: Option<&Arc<UdpSocket>>,
    buf: &mut [u8],
) -> io::Result<(usize, SocketAddr)> {
    match sock {
        Some(sock) => sock.recv_from(buf).await,
        None => std::future::pending().await,
    }
}

async fn physical_udp_tokio() -> io::Result<Arc<UdpSocket>> {
    let sock = UdpSocket::bind("0.0.0.0:0").await?;
    bind_physical(sock.as_raw_fd())?;
    Ok(Arc::new(sock))
}

fn route_net_io(
    io_step: NetIo,
    generation: u64,
    start: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
    upstream: Option<&Arc<UdpSocket>>,
    flows: &Arc<Mutex<HashMap<u64, FlowHandle>>>,
) {
    match io_step.tag.as_str() {
        "inject" | "tun" => {
            if !io_step.bytes.is_empty() {
                let _ = tun_tx.try_send(io_step.bytes);
            }
        }
        "upstream" | "datagram" | "peer" => {
            let Ok(addr) = io_step.endpoint.parse::<SocketAddr>() else {
                return;
            };
            if let Some(sock) = upstream {
                let sock = Arc::clone(sock);
                let bytes = io_step.bytes;
                tokio::spawn(async move {
                    let _ = sock.send_to(&bytes, addr).await;
                });
            }
        }
        "forward" | "straight" => {
            let now_mono = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
            if let Ok(fwd) = net_forward_offer(generation, io_step.bytes, now_mono) {
                for packet in fwd.tun {
                    let _ = tun_tx.try_send(packet);
                }
                for send in fwd.sends {
                    dispatch_forward_send(send, generation, start, tun_tx, flows);
                }
            }
        }
        "forward_dns" | "forward_dns_direct" => {
            let protected = io_step.tag == "forward_dns_direct";
            let spec = io_step.endpoint;
            let query = io_step.bytes;
            let token = io_step.dns_token;
            let tun_tx = tun_tx.clone();
            tokio::spawn(async move {
                if let Ok(answer) = resolve_dns(&spec, &query, protected).await
                    && let Ok(reply) = net_receive_dns(answer, now_unix_ms(), token)
                    && (reply.tag == "inject" || reply.tag == "tun")
                    && !reply.bytes.is_empty()
                {
                    let _ = tun_tx.send(reply.bytes).await;
                }
            });
        }
        _ => {}
    }
}

fn dispatch_forward_send(
    send: ForwardSend,
    generation: u64,
    start: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
    flows: &Arc<Mutex<HashMap<u64, FlowHandle>>>,
) {
    let Ok(dest) = send.dest.parse::<SocketAddr>() else {
        return;
    };
    if send.tcp {
        dispatch_tcp(send, dest, generation, start, tun_tx, flows);
    } else {
        dispatch_udp(send, dest, generation, start, tun_tx, flows);
    }
}

fn dispatch_tcp(
    send: ForwardSend,
    dest: SocketAddr,
    generation: u64,
    start: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
    flows: &Arc<Mutex<HashMap<u64, FlowHandle>>>,
) {
    let flow_id = send.flow;
    let existing = {
        let guard = flows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match guard.get(&flow_id) {
            Some(FlowHandle::Tcp { tx }) => Some(tx.clone()),
            _ => None,
        }
    };
    if let Some(tx) = existing {
        if send.bytes.is_empty() {
            flows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&flow_id);
        } else if let Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) =
            tx.try_send(send.bytes)
        {
            flows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&flow_id);
        }
        return;
    }
    {
        let guard = flows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() >= MAX_FLOWS {
            return;
        }
    }
    let (tx, rx) = mpsc::channel::<Vec<u8>>(FLOW_QUEUE);
    if !send.bytes.is_empty() {
        let _ = tx.try_send(send.bytes);
    }
    flows
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(flow_id, FlowHandle::Tcp { tx });
    let tun_tx = tun_tx.clone();
    let flows_clone = Arc::clone(flows);
    tokio::spawn(async move {
        let sock = match dest {
            SocketAddr::V4(_) => TcpSocket::new_v4(),
            SocketAddr::V6(_) => TcpSocket::new_v6(),
        };
        let Ok(sock) = sock else {
            reset_flow(generation, flow_id, start, &tun_tx, &flows_clone).await;
            return;
        };
        if bind_physical(sock.as_raw_fd()).is_err() {
            reset_flow(generation, flow_id, start, &tun_tx, &flows_clone).await;
            return;
        }
        let Ok(Ok(stream)) =
            tokio::time::timeout(std::time::Duration::from_secs(8), sock.connect(dest)).await
        else {
            reset_flow(generation, flow_id, start, &tun_tx, &flows_clone).await;
            return;
        };
        pump_tcp(stream, rx, generation, flow_id, start, &tun_tx).await;
        flows_clone
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&flow_id);
    });
}

fn dispatch_udp(
    send: ForwardSend,
    dest: SocketAddr,
    generation: u64,
    start: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
    flows: &Arc<Mutex<HashMap<u64, FlowHandle>>>,
) {
    let flow_id = send.flow;
    let existing = {
        let guard = flows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match guard.get(&flow_id) {
            Some(FlowHandle::Udp(sock)) => Some(Arc::clone(sock)),
            _ => None,
        }
    };
    if let Some(sock) = existing {
        let data = send.bytes;
        tokio::spawn(async move {
            let _ = sock.send_to(&data, dest).await;
        });
        return;
    }
    {
        let guard = flows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() >= MAX_FLOWS {
            return;
        }
    }
    let tun_tx = tun_tx.clone();
    let flows_clone = Arc::clone(flows);
    let data = send.bytes;
    tokio::spawn(async move {
        let bind_addr = match dest {
            SocketAddr::V4(_) => "0.0.0.0:0",
            SocketAddr::V6(_) => "[::]:0",
        };
        let Ok(sock) = UdpSocket::bind(bind_addr).await else {
            return;
        };
        if bind_physical(sock.as_raw_fd()).is_err() {
            return;
        }
        let sock = Arc::new(sock);
        flows_clone
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(flow_id, FlowHandle::Udp(Arc::clone(&sock)));
        let _ = sock.send_to(&data, dest).await;
        let mut buf = vec![0u8; 8192];
        loop {
            match tokio::time::timeout(std::time::Duration::from_secs(60), sock.recv_from(&mut buf))
                .await
            {
                Ok(Ok((n, _))) if n > 0 => {
                    let mono = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
                    if let Ok(rep) = net_forward_reply(generation, flow_id, buf[..n].to_vec(), mono)
                    {
                        for packet in rep.tun {
                            let _ = tun_tx.send(packet).await;
                        }
                    }
                }
                _ => break,
            }
        }
        flows_clone
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&flow_id);
    });
}

async fn pump_tcp(
    stream: TcpStream,
    mut rx: mpsc::Receiver<Vec<u8>>,
    generation: u64,
    flow_id: u64,
    start: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
) {
    let (mut reader, mut writer) = stream.into_split();
    let write_task = tokio::spawn(async move {
        while let Some(chunk) = rx.recv().await {
            if writer.write_all(&chunk).await.is_err() {
                break;
            }
        }
    });
    let mut buf = vec![0u8; 8192];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) => {
                let mono = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
                if let Ok(rep) = net_forward_reply(generation, flow_id, Vec::new(), mono) {
                    for packet in rep.tun {
                        let _ = tun_tx.send(packet).await;
                    }
                }
                break;
            }
            Ok(n) => {
                let mono = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
                if let Ok(rep) = net_forward_reply(generation, flow_id, buf[..n].to_vec(), mono) {
                    for packet in rep.tun {
                        let _ = tun_tx.send(packet).await;
                    }
                }
            }
            Err(_) => break,
        }
    }
    write_task.abort();
}

async fn reset_flow(
    generation: u64,
    flow_id: u64,
    start: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
    flows: &Mutex<HashMap<u64, FlowHandle>>,
) {
    flows
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&flow_id);
    let mono = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
    if let Ok(rep) = net_forward_reset(generation, flow_id, mono) {
        for packet in rep.tun {
            let _ = tun_tx.send(packet).await;
        }
    }
}

async fn resolve_dns(spec: &str, query: &[u8], protected: bool) -> io::Result<Vec<u8>> {
    let _ = protected;
    let addr = parse_dns_addr(spec)?;
    let sock = UdpSocket::bind("0.0.0.0:0").await?;
    bind_physical(sock.as_raw_fd())?;
    sock.send_to(query, addr).await?;
    let mut buf = vec![0u8; 4096];
    let (n, _) = tokio::time::timeout(std::time::Duration::from_secs(5), sock.recv_from(&mut buf))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "dns timeout"))??;
    buf.truncate(n);
    Ok(buf)
}

fn parse_dns_addr(spec: &str) -> io::Result<SocketAddr> {
    let spec = spec.trim();
    if spec.starts_with("https://") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "DoH spec refused; plaintext UDP fallback is disabled",
        ));
    }
    if let Ok(addr) = spec.parse::<SocketAddr>() {
        return Ok(addr);
    }
    if let Ok(ip) = spec.parse::<std::net::IpAddr>() {
        return Ok(SocketAddr::new(ip, 53));
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, "bad dns spec"))
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}
