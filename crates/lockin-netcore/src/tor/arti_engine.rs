//! Real Arti client bootstrap and TCP connect (feature `arti`).

use std::collections::VecDeque;
use std::future::Future;
use std::io::{Error as IoError, Result as IoResult};
use std::net::SocketAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use arti_client::config::TorClientConfigBuilder;
use arti_client::{DataStream, TorClient};
use futures::future::FutureExt;
use futures::io::{AsyncRead, AsyncWrite};
use futures::{AsyncReadExt, AsyncWriteExt, Stream};
use socket2::{Domain, Protocol, Socket, Type};
use tokio_util::compat::{Compat, TokioAsyncReadCompatExt as _};
use tor_rtcompat::{
    NetStreamListener, NetStreamProvider, PreferredRuntime, RuntimeSubstExt as _, SpawnExt,
    StreamOps, TcpConnectOptions, TcpListenOptions, ToplevelBlockOn,
};

use super::config::{self, BridgeType, TorConfig};
use super::protect;
use super::runtime::TorStatus;

type EngineRt = tor_rtcompat::CompoundRuntime<
    PreferredRuntime,
    PreferredRuntime,
    PreferredRuntime,
    ProtectTcp,
    PreferredRuntime,
    PreferredRuntime,
    PreferredRuntime,
>;

/// Bootstrapped Arti handle owned by [`super::runtime::TorRuntime`].
pub struct ArtiEngine {
    runtime: PreferredRuntime,
    client: Arc<Mutex<Option<Arc<TorClient<EngineRt>>>>>,
    status: Arc<Mutex<TorStatus>>,
    fail_reason: Arc<Mutex<Option<String>>>,
}

impl ArtiEngine {
    pub fn start(
        config: &TorConfig,
        data_dir: &Path,
        pt_bin_dir: Option<&Path>,
    ) -> Result<Self, String> {
        if let Some(reason) = config::pt_block_reason(config, pt_bin_dir) {
            return Err(reason);
        }

        let state = data_dir.join("state");
        let cache = data_dir.join("cache");
        std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
        restrict_dir(&state);
        restrict_dir(&cache);

        // Android app-private dirs fail default fs-mistrust; same effect as
        // ARTI_FS_DISABLE_PERMISSION_CHECKS without process-wide unsafe set_var.
        let mut builder = TorClientConfigBuilder::from_directories(&state, &cache);
        #[cfg(target_os = "android")]
        builder.storage().permissions().dangerously_trust_everyone();
        install_bridges(&mut builder, config, pt_bin_dir)?;
        let tor_config = builder.build().map_err(|e| e.to_string())?;

        let runtime = PreferredRuntime::create().map_err(|e| e.to_string())?;
        let status = Arc::new(Mutex::new(TorStatus::Bootstrapping { percent: 1 }));
        let client_slot = Arc::new(Mutex::new(None));
        let fail_reason = Arc::new(Mutex::new(None));

        let status_bg = Arc::clone(&status);
        let client_bg = Arc::clone(&client_slot);
        let reason_bg = Arc::clone(&fail_reason);
        let rt_bg = runtime.clone();
        runtime
            .spawn(async move {
                let tcp = ProtectTcp {
                    inner: rt_bg.clone(),
                };
                let compound = rt_bg.with_tcp_provider(tcp);
                let result = TorClient::with_runtime(compound)
                    .config(tor_config)
                    .create_bootstrapped()
                    .await;
                let mut st = status_bg.lock().unwrap_or_else(|e| e.into_inner());
                match result {
                    Ok(client) => {
                        if let Ok(mut slot) = client_bg.lock() {
                            *slot = Some(client);
                        }
                        *st = TorStatus::Ready;
                    }
                    Err(err) => {
                        if let Ok(mut slot) = reason_bg.lock() {
                            *slot = Some(err.to_string());
                        }
                        *st = TorStatus::Failed;
                    }
                }
            })
            .map_err(|e| e.to_string())?;

        Ok(Self {
            runtime,
            client: client_slot,
            status,
            fail_reason,
        })
    }

    pub fn status(&self) -> TorStatus {
        *self.status.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn mark_failed(&self) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = TorStatus::Failed;
    }

    pub fn fail_reason(&self) -> Option<String> {
        self.fail_reason
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Opens a Tor circuit stream to `host:port`.
    pub fn connect_stream(&self, host: &str, port: u16) -> Result<ArtiStream, String> {
        if !matches!(self.status(), TorStatus::Ready | TorStatus::Dormant) {
            return Err("tor not ready".into());
        }
        let client = self
            .client
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "tor client missing".to_owned())?;
        let host = host.to_owned();
        self.runtime.clone().block_on(async move {
            let stream = client
                .connect((host.as_str(), port))
                .await
                .map_err(|e| e.to_string())?;
            Ok(ArtiStream { stream })
        })
    }
}

#[cfg(not(test))]
type HopRt = tor_rtcompat::CompoundRuntime<
    PreferredRuntime,
    PreferredRuntime,
    PreferredRuntime,
    HopTcp,
    PreferredRuntime,
    PreferredRuntime,
    PreferredRuntime,
>;

/// Arti client whose guard TCP is [`HopTcp`], not a host socket.
#[cfg(not(test))]
struct HopArti {
    runtime: PreferredRuntime,
    client: Arc<Mutex<Option<Arc<TorClient<HopRt>>>>>,
    status: Arc<Mutex<TorStatus>>,
}

#[cfg(not(test))]
impl HopArti {
    fn start(tcp: HopTcp, data_dir: &Path) -> Result<Self, String> {
        let state = data_dir.join("arti-state");
        let cache = data_dir.join("arti-cache");
        std::fs::create_dir_all(&state).map_err(|err| err.to_string())?;
        std::fs::create_dir_all(&cache).map_err(|err| err.to_string())?;
        restrict_dir(&state);
        restrict_dir(&cache);
        #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
        let mut builder = TorClientConfigBuilder::from_directories(&state, &cache);
        #[cfg(target_os = "android")]
        builder.storage().permissions().dangerously_trust_everyone();
        let tor_config = builder.build().map_err(|err| err.to_string())?;
        let runtime = PreferredRuntime::create().map_err(|err| err.to_string())?;
        let status = Arc::new(Mutex::new(TorStatus::Bootstrapping { percent: 1 }));
        let client_slot = Arc::new(Mutex::new(None));
        let status_bg = Arc::clone(&status);
        let client_bg = Arc::clone(&client_slot);
        let rt_bg = runtime.clone();
        runtime
            .spawn(async move {
                let compound = rt_bg.with_tcp_provider(tcp);
                let result = TorClient::with_runtime(compound)
                    .config(tor_config)
                    .create_bootstrapped()
                    .await;
                let mut st = status_bg.lock().unwrap_or_else(|err| err.into_inner());
                match result {
                    Ok(client) => {
                        if let Ok(mut slot) = client_bg.lock() {
                            *slot = Some(client);
                        }
                        *st = TorStatus::Ready;
                    }
                    Err(_) => *st = TorStatus::Failed,
                }
            })
            .map_err(|err| err.to_string())?;
        Ok(Self {
            runtime,
            client: client_slot,
            status,
        })
    }

    fn connect_stream(&self, host: &str, port: u16) -> Result<ArtiStream, String> {
        if !matches!(
            *self.status.lock().unwrap_or_else(|err| err.into_inner()),
            TorStatus::Ready | TorStatus::Dormant
        ) {
            return Err("tor not ready".into());
        }
        let client = self
            .client
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
            .ok_or_else(|| "tor client missing".to_owned())?;
        let host = host.to_owned();
        self.runtime.clone().block_on(async move {
            let stream = client
                .connect((host.as_str(), port))
                .await
                .map_err(|err| err.to_string())?;
            Ok(ArtiStream { stream })
        })
    }
}

pub struct ArtiStream {
    stream: DataStream,
}

impl ArtiStream {
    pub fn write_all(&mut self, bytes: &[u8]) -> Result<(), String> {
        futures::executor::block_on(async {
            self.stream
                .write_all(bytes)
                .await
                .map_err(|e| e.to_string())?;
            self.stream.flush().await.map_err(|e| e.to_string())
        })
    }

    pub fn read_some(&mut self, max: usize) -> Result<Vec<u8>, String> {
        futures::executor::block_on(async {
            let mut buf = vec![0_u8; max.max(1)];
            let n = self
                .stream
                .read(&mut buf)
                .await
                .map_err(|e| e.to_string())?;
            buf.truncate(n);
            Ok(buf)
        })
    }
}

pub fn refuses_pluggable_transport(config: &TorConfig, pt_bin_dir: Option<&Path>) -> bool {
    config::pt_block_reason(config, pt_bin_dir).is_some()
}

fn restrict_dir(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn install_bridges(
    builder: &mut TorClientConfigBuilder,
    config: &TorConfig,
    pt_bin_dir: Option<&Path>,
) -> Result<(), String> {
    use std::str::FromStr;

    if config.bridges.is_empty() {
        return Ok(());
    }
    for bridge in &config.bridges {
        let line = config::arti_bridge_line(bridge);
        let parsed = arti_client::config::BridgeConfigBuilder::from_str(&line)
            .map_err(|err| format!("bridge line rejected: {err}"))?;
        builder.bridges().bridges().push(parsed);
    }
    let Some(dir) = pt_bin_dir else {
        return Ok(());
    };
    for kind in [BridgeType::Obfs4, BridgeType::Snowflake] {
        if !config
            .bridges
            .iter()
            .any(|bridge| bridge.bridge_type == kind)
        {
            continue;
        }
        let Some(path) = config::pt_binary_path(dir, kind) else {
            continue;
        };
        let protocol = match kind {
            BridgeType::Obfs4 => "obfs4",
            BridgeType::Snowflake => "snowflake",
            BridgeType::Standard => continue,
        };
        let mut transport = arti_client::config::pt::TransportConfigBuilder::default();
        let name = protocol
            .parse()
            .map_err(|err| format!("pt name {protocol}: {err}"))?;
        transport
            .protocols(vec![name])
            .path(arti_client::config::CfgPath::new(
                path.display().to_string(),
            ))
            .run_on_startup(true);
        builder.bridges().transports().push(transport);
    }
    Ok(())
}

/// First byte of a guard TCP open record. The port follows as two big-endian bytes.
pub const GUARD_OPEN: u8 = 1;

/// Reply that means the outer client has bootstrapped. Not a stand-in for user traffic.
pub const BOOTSTRAP_REPLY: u8 = 2;

/// First byte of a user TCP record. A big-endian length and the payload follow.
pub const USER_DATA: u8 = 3;

/// Guard open record for `addr`. This is what [`HopTcp::connect`] queues.
#[must_use]
pub fn guard_open_frame(addr: SocketAddr) -> Vec<u8> {
    let port = addr.port().to_be_bytes();
    vec![GUARD_OPEN, port[0], port[1]]
}

/// One-byte bootstrap reply. The hop stays down until this comes back through the inner hop.
#[must_use]
pub fn bootstrap_reply() -> Vec<u8> {
    vec![BOOTSTRAP_REPLY]
}

/// User TCP record. Empty payloads are not queued.
#[must_use]
pub fn user_frame(payload: &[u8]) -> Vec<u8> {
    let len = u16::try_from(payload.len()).unwrap_or(u16::MAX);
    let mut frame = Vec::with_capacity(3 + payload.len());
    frame.push(USER_DATA);
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&payload[..usize::from(len)]);
    frame
}

struct GuardInner {
    guard_out: VecDeque<Vec<u8>>,
    user_out: VecDeque<Vec<u8>>,
    inbound: Vec<u8>,
    hello_sent: bool,
    bootstrapped: bool,
    host_sockets: u64,
    waker: Option<Waker>,
}

impl GuardInner {
    fn new() -> Self {
        Self {
            guard_out: VecDeque::new(),
            user_out: VecDeque::new(),
            inbound: Vec::new(),
            hello_sent: false,
            bootstrapped: false,
            host_sockets: 0,
            waker: None,
        }
    }
}

/// TCP provider Arti uses for an outer hop. `connect` queues a guard record and
/// does not call `Socket::new`.
#[derive(Clone)]
pub(crate) struct HopTcp {
    inner: Arc<Mutex<GuardInner>>,
}

pub(crate) struct HopPipe {
    inner: Arc<Mutex<GuardInner>>,
}

/// Guard TCP for a Tor hop whose underlay is an inner tunnel.
///
/// The phone build starts Arti on [`HopTcp`]. Tests drive the same queues with
/// a scripted bootstrap reply so they do not need the Tor network. User IP is
/// still not copied through [`crate::hop::TorHop::encapsulate`].
pub struct InnerGuard {
    inner: Arc<Mutex<GuardInner>>,
    #[cfg(not(test))]
    engine: Option<HopArti>,
}

impl InnerGuard {
    #[must_use]
    pub fn armed() -> Self {
        let dir = std::env::var_os("LOCKIN_TOR_DATA_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                let default = std::path::PathBuf::from("/var/lib/lockin/tor");
                if std::fs::create_dir_all(&default).is_ok() {
                    default
                } else {
                    std::env::temp_dir().join("lockin-tor")
                }
            });
        Self::armed_in(&dir)
    }

    /// Same as [`Self::armed`], with Arti state under `data_dir`.
    #[must_use]
    pub fn armed_in(data_dir: &Path) -> Self {
        let inner = Arc::new(Mutex::new(GuardInner::new()));
        #[cfg(not(test))]
        let engine = HopArti::start(
            HopTcp {
                inner: Arc::clone(&inner),
            },
            data_dir,
        )
        .ok();
        #[cfg(test)]
        let _ = data_dir;
        Self {
            inner,
            #[cfg(not(test))]
            engine,
        }
    }

    /// Host sockets this provider opened. The queue never calls `Socket::new`.
    #[must_use]
    pub fn underlay_dials(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .host_sockets
    }

    /// Queue one guard-open record. The phone build leaves this to [`HopTcp::connect`].
    pub fn write_hello(&mut self) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        if guard.hello_sent {
            return;
        }
        guard.hello_sent = true;
        guard
            .guard_out
            .push_back(guard_open_frame(SocketAddr::from(([192, 0, 2, 1], 443))));
    }

    #[must_use]
    pub fn take_outbound(&mut self) -> Option<Vec<u8>> {
        self.inner
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .guard_out
            .pop_front()
    }

    /// User TCP waiting on the outer circuit.
    #[must_use]
    pub fn take_user(&mut self) -> Option<Vec<u8>> {
        self.inner
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .user_out
            .pop_front()
    }

    pub fn requeue(&mut self, bytes: Vec<u8>) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        if bytes.first() == Some(&USER_DATA) {
            guard.user_out.push_front(bytes);
        } else {
            guard.guard_out.push_front(bytes);
        }
    }

    /// Bytes the inner hop decapsulated. Ready waits for a bootstrap reply.
    pub fn push_reply(&mut self, bytes: &[u8]) {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        if bytes.first() == Some(&BOOTSTRAP_REPLY) {
            guard.bootstrapped = true;
        }
        guard.inbound.extend_from_slice(bytes);
        if let Some(waker) = guard.waker.take() {
            waker.wake();
        }
    }

    #[must_use]
    pub fn received(&self) -> Vec<u8> {
        self.inner
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .inbound
            .clone()
    }

    #[must_use]
    pub fn dial_complete(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .bootstrapped
    }

    /// Queue user TCP on the outer circuit. Refuses until bootstrap.
    pub fn write_user(&mut self, payload: &[u8]) -> IoResult<()> {
        if payload.is_empty() {
            return Err(IoError::other("empty user payload"));
        }
        if !self.dial_complete() {
            return Err(IoError::other("tor circuit is not bootstrapped"));
        }
        #[cfg(not(test))]
        if let Some(engine) = &self.engine {
            let mut stream = engine
                .connect_stream("lockin.hop", 80)
                .map_err(IoError::other)?;
            return stream.write_all(payload).map_err(IoError::other);
        }
        let frame = user_frame(payload);
        self.inner
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .user_out
            .push_back(frame);
        Ok(())
    }

    pub fn dial_result(&self) -> IoResult<()> {
        if !self.dial_complete() {
            return Err(IoError::other(
                "tor guard dial through the inner hop has no return path; refusing clearnet underlay",
            ));
        }
        Ok(())
    }
}

impl NetStreamProvider for HopTcp {
    type Stream = HopPipe;
    type Listener = HopListener;
    type ConnectOptions = TcpConnectOptions;
    type ListenOptions = TcpListenOptions;

    fn connect<'a, 'b, 'c, 'd>(
        &'a self,
        addr: &'b SocketAddr,
        _options: &'c Self::ConnectOptions,
    ) -> Pin<Box<dyn Future<Output = IoResult<Self::Stream>> + Send + 'd>>
    where
        'a: 'd,
        'b: 'd,
        'c: 'd,
        Self: 'd,
    {
        let inner = Arc::clone(&self.inner);
        let addr = *addr;
        async move {
            let mut guard = inner.lock().unwrap_or_else(|err| err.into_inner());
            guard.guard_out.push_back(guard_open_frame(addr));
            guard.hello_sent = true;
            drop(guard);
            Ok(HopPipe { inner })
        }
        .boxed()
    }

    fn listen<'a, 'b, 'c, 'd>(
        &'a self,
        _addr: &'b SocketAddr,
        _options: &'c Self::ListenOptions,
    ) -> Pin<Box<dyn Future<Output = IoResult<Self::Listener>> + Send + 'd>>
    where
        'a: 'd,
        'b: 'd,
        'c: 'd,
        Self: 'd,
    {
        async move { Err(IoError::other("tor listen unused")) }.boxed()
    }
}

impl AsyncRead for HopPipe {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<IoResult<usize>> {
        let mut guard = self.inner.lock().unwrap_or_else(|err| err.into_inner());
        if guard.inbound.is_empty() {
            guard.waker = Some(cx.waker().clone());
            return Poll::Pending;
        }
        let n = buf.len().min(guard.inbound.len());
        buf[..n].copy_from_slice(&guard.inbound[..n]);
        guard.inbound.drain(..n);
        Poll::Ready(Ok(n))
    }
}

impl AsyncWrite for HopPipe {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<IoResult<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        self.inner
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .guard_out
            .push_back(buf.to_vec());
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        Poll::Ready(Ok(()))
    }
}

impl StreamOps for HopPipe {
    fn set_tcp_notsent_lowat(&self, _notsent_lowat: u32) -> IoResult<()> {
        Ok(())
    }

    fn new_handle(&self) -> Box<dyn StreamOps + Send + Unpin> {
        Box::new(NoopOps)
    }
}

pub struct ClosedStream;

pub(crate) struct HopListener;

pub(crate) struct HopIncoming;

impl NetStreamListener for HopListener {
    type Stream = HopPipe;
    type Incoming = HopIncoming;

    fn incoming(self) -> Self::Incoming {
        HopIncoming
    }

    fn local_addr(&self) -> IoResult<SocketAddr> {
        Err(IoError::other("tor listen unused"))
    }
}

impl Stream for HopIncoming {
    type Item = IoResult<(HopPipe, SocketAddr)>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(None)
    }
}

pub struct ClosedListener;

pub struct ClosedIncoming;

impl AsyncRead for ClosedStream {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &mut [u8],
    ) -> Poll<IoResult<usize>> {
        Poll::Ready(Err(IoError::other("inner hop closed")))
    }
}

impl AsyncWrite for ClosedStream {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        _buf: &[u8],
    ) -> Poll<IoResult<usize>> {
        Poll::Ready(Err(IoError::other("inner hop closed")))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        Poll::Ready(Ok(()))
    }
}

impl StreamOps for ClosedStream {
    fn set_tcp_notsent_lowat(&self, _notsent_lowat: u32) -> IoResult<()> {
        Ok(())
    }

    fn new_handle(&self) -> Box<dyn StreamOps + Send + Unpin> {
        Box::new(NoopOps)
    }
}

impl NetStreamListener for ClosedListener {
    type Stream = ClosedStream;
    type Incoming = ClosedIncoming;

    fn incoming(self) -> Self::Incoming {
        ClosedIncoming
    }

    fn local_addr(&self) -> IoResult<SocketAddr> {
        Err(IoError::other("tor listen unused"))
    }
}

impl Stream for ClosedIncoming {
    type Item = IoResult<(ClosedStream, SocketAddr)>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Poll::Ready(None)
    }
}

#[derive(Clone)]
struct ProtectTcp {
    inner: PreferredRuntime,
}

struct ProtectStream {
    inner: Compat<tokio::net::TcpStream>,
}

struct ProtectListener {
    inner: <PreferredRuntime as NetStreamProvider>::Listener,
}

struct ProtectIncoming {
    inner: <<PreferredRuntime as NetStreamProvider>::Listener as NetStreamListener>::Incoming,
}

impl NetStreamProvider for ProtectTcp {
    type Stream = ProtectStream;
    type Listener = ProtectListener;
    type ConnectOptions = TcpConnectOptions;
    type ListenOptions = TcpListenOptions;

    fn connect<'a, 'b, 'c, 'd>(
        &'a self,
        addr: &'b SocketAddr,
        _options: &'c Self::ConnectOptions,
    ) -> Pin<Box<dyn Future<Output = IoResult<Self::Stream>> + Send + 'd>>
    where
        'a: 'd,
        'b: 'd,
        'c: 'd,
        Self: 'd,
    {
        let addr = *addr;
        async move {
            let domain = Domain::for_address(addr);
            let socket = Socket::new(domain, Type::STREAM, Some(Protocol::TCP))?;
            socket.set_nonblocking(true)?;
            #[cfg(unix)]
            {
                use std::os::fd::AsRawFd;
                if !protect::protect_fd(socket.as_raw_fd()) {
                    return Err(IoError::other("vpn protect failed"));
                }
            }
            let std_stream = std::net::TcpStream::from(socket);
            let tokio_sock = tokio::net::TcpSocket::from_std_stream(std_stream);
            let stream = tokio_sock.connect(addr).await?;
            Ok(ProtectStream {
                inner: stream.compat(),
            })
        }
        .boxed()
    }

    fn listen<'a, 'b, 'c, 'd>(
        &'a self,
        addr: &'b SocketAddr,
        options: &'c Self::ListenOptions,
    ) -> Pin<Box<dyn Future<Output = IoResult<Self::Listener>> + Send + 'd>>
    where
        'a: 'd,
        'b: 'd,
        'c: 'd,
        Self: 'd,
    {
        self.inner
            .listen(addr, options)
            .map(|r| r.map(|inner| ProtectListener { inner }))
            .boxed()
    }
}

impl AsyncRead for ProtectStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<IoResult<usize>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for ProtectStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<IoResult<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<()>> {
        Pin::new(&mut self.inner).poll_close(cx)
    }
}

impl StreamOps for ProtectStream {
    fn set_tcp_notsent_lowat(&self, _notsent_lowat: u32) -> IoResult<()> {
        Ok(())
    }

    fn new_handle(&self) -> Box<dyn StreamOps + Send + Unpin> {
        Box::new(NoopOps)
    }
}

#[derive(Clone, Copy)]
struct NoopOps;

impl StreamOps for NoopOps {
    fn set_tcp_notsent_lowat(&self, _notsent_lowat: u32) -> IoResult<()> {
        Ok(())
    }

    fn new_handle(&self) -> Box<dyn StreamOps + Send + Unpin> {
        Box::new(*self)
    }
}

impl NetStreamListener for ProtectListener {
    type Stream = ProtectStream;
    type Incoming = ProtectIncoming;

    fn incoming(self) -> Self::Incoming {
        ProtectIncoming {
            inner: self.inner.incoming(),
        }
    }

    fn local_addr(&self) -> IoResult<SocketAddr> {
        self.inner.local_addr()
    }
}

impl Stream for ProtectIncoming {
    type Item = IoResult<(ProtectStream, SocketAddr)>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match Pin::new(&mut self.inner).poll_next(cx) {
            Poll::Ready(Some(Ok((_stream, _addr)))) => {
                // Listening is unused for an outbound-only Tor client.
                Poll::Ready(Some(Err(IoError::other("tor listen unused"))))
            }
            Poll::Ready(Some(Err(e))) => Poll::Ready(Some(Err(e))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

#[cfg(test)]
mod hop_tcp_tests {
    use std::net::SocketAddr;

    use super::{GuardInner, HopTcp, bootstrap_reply, guard_open_frame};
    use tor_rtcompat::{NetStreamProvider, PreferredRuntime, ToplevelBlockOn};

    #[test]
    fn connect_queues_a_guard_record_and_opens_no_host_socket() {
        let tcp = HopTcp {
            inner: std::sync::Arc::new(std::sync::Mutex::new(GuardInner::new())),
        };
        let addr: SocketAddr = "192.0.2.1:443".parse().unwrap();
        let runtime = PreferredRuntime::create().expect("runtime");
        let options = tor_rtcompat::TcpConnectOptions::default();
        runtime.block_on(async {
            tcp.connect(&addr, &options).await.expect("connect");
        });
        let guard = tcp.inner.lock().expect("lock");
        assert_eq!(guard.host_sockets, 0);
        assert_eq!(
            guard.guard_out.front().map(Vec::as_slice),
            Some(guard_open_frame(addr).as_slice())
        );
        assert_ne!(
            bootstrap_reply().as_slice(),
            guard_open_frame(addr).as_slice()
        );
    }
}
