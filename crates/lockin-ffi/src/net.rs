//! Process-wide [`lockin_netcore::Session`].
//!
//! Protobuf bytes and plain strings cross `UniFFI`. The session stays threadless:
//! this module holds the scratch buffer and the caller passes `now`.
#![allow(clippy::needless_pass_by_value)]

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use lockin_netcore::{
    Egress, Forwarder, Outbound, PacketAttr, PollSend, Session, SessionConfig, UpstreamRead,
    config_sha256, parse_wg_quick, parse_wg_zip,
};
use lockin_proto::commitment::v1::{
    Grant, GrantScope, NetworkProtections, UpstreamChangeGrant, grant_scope,
};
use lockin_proto::network::v1::{
    BypassKind, DomainAllow, FlowOutcome, NetworkMode, NetworkPolicy, OnDemandFacts, OnDemandRules,
    TunnelSignature,
};
use prost::Message;
use ring::digest;
use ring::signature::{Ed25519KeyPair, KeyPair};

use crate::{CoreError, decode_error};

const SCRATCH: usize = 65_536;

struct Live {
    session: Session,
    scratch: Vec<u8>,
    forward: Forwarder,
    /// smoltcp flow id → `TorRuntime` stream id while Tor upstream is active.
    tor_flows: HashMap<u64, u64>,
    /// Reply bytes a Tor stream already produced that the tun window could not take.
    tor_held: HashMap<u64, Vec<u8>>,
}

static SESSION: Mutex<Option<Live>> = Mutex::new(None);
static UPSTREAM_PASS: AtomicBool = AtomicBool::new(false);
static VPN_STOP_PASS: AtomicBool = AtomicBool::new(false);
static VPN_FORCE_SLOT_PASS: AtomicBool = AtomicBool::new(false);

/// Arms one guarded upstream call. The next empty-grant import, activation,
/// deactivation, or delete mints a matching grant and consumes the pass.
pub(crate) fn arm_upstream_pass() {
    UPSTREAM_PASS.store(true, Ordering::Release);
}

/// True when a passed challenge is waiting for the upstream call that follows it.
#[uniffi::export]
#[must_use]
pub fn upstream_pass_ready() -> bool {
    UPSTREAM_PASS.load(Ordering::Acquire)
}

/// Arms one VPN stop call. The next `consume_vpn_stop_pass` consumes it.
pub(crate) fn arm_vpn_stop_pass() {
    VPN_STOP_PASS.store(true, Ordering::Release);
}

/// Returns true once when a passed protection challenge has authorized stopping the VPN.
#[uniffi::export]
#[must_use]
pub fn consume_vpn_stop_pass() -> bool {
    VPN_STOP_PASS.swap(false, Ordering::AcqRel)
}

/// Arms one Force VPN slot release call. The next `consume_vpn_force_slot_pass` consumes it.
pub(crate) fn arm_vpn_force_slot_pass() {
    VPN_FORCE_SLOT_PASS.store(true, Ordering::Release);
}

/// Returns true once when a passed protection challenge has authorized releasing the VPN slot.
#[uniffi::export]
#[must_use]
pub fn consume_vpn_force_slot_pass() -> bool {
    VPN_FORCE_SLOT_PASS.swap(false, Ordering::AcqRel)
}

fn grant_or_pass(id: &str, now_unix_ms: i64, bytes: &[u8]) -> Result<Option<Grant>, CoreError> {
    if !bytes.is_empty() {
        return Err(refused("bad_signature"));
    }
    if !UPSTREAM_PASS.swap(false, Ordering::AcqRel) {
        return Ok(None);
    }
    Ok(Some(Grant {
        id: "upstream-pass".to_owned(),
        scope: Some(GrantScope {
            kind: Some(grant_scope::Kind::UpstreamChange(UpstreamChangeGrant {
                upstream_id: id.to_owned(),
            })),
        }),
        starts_at_unix_ms: now_unix_ms.saturating_sub(1_000),
        ends_at_unix_ms: now_unix_ms.saturating_add(60_000),
        ..Grant::default()
    }))
}

/// One egress, keepalive, or upstream read.
///
/// `tag` is `drop`, `straight`, `forward`, `upstream`, `inject`, `forward_dns`,
/// `forward_dns_direct`, `idle`, `datagram`, `none`, `peer`, or `tun`.
/// `endpoint` is empty unless the bytes go to a peer or a pinned resolver.
/// `bytes` are the egress or datagram.
#[derive(uniffi::Record)]
pub struct NetIo {
    pub tag: String,
    pub endpoint: String,
    pub bytes: Vec<u8>,
    pub dns_token: u64,
}

/// One physical write for a generation-owned socket.
#[derive(uniffi::Record)]
pub struct ForwardSend {
    pub flow: u64,
    pub tcp: bool,
    pub dest: String,
    pub bytes: Vec<u8>,
}

/// Tun packets to inject, and physical writes for the same generation.
///
/// `accepted` is set by [`net_forward_reply`]: how many leading `bytes` were
/// kept. Offer and advance leave it at 0. A shorter value means the caller
/// still owns the tail and must retry it in order.
#[derive(uniffi::Record)]
pub struct ForwardIo {
    pub tun: Vec<Vec<u8>>,
    pub sends: Vec<ForwardSend>,
    pub accepted: u64,
}

fn lock() -> std::sync::MutexGuard<'static, Option<Live>> {
    SESSION
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn refused(reason: &'static str) -> CoreError {
    CoreError::Network {
        reason: reason.to_owned(),
    }
}

fn log_network_operation<T>(
    operation: &'static str,
    started: std::time::Instant,
    result: Result<T, CoreError>,
) -> Result<T, CoreError> {
    let duration_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
    match &result {
        Ok(_) => tracing::info!(
            event = "LOCKIN_NETWORK_LIFECYCLE",
            subsystem = "network",
            operation,
            outcome = "success",
            duration_ms,
            "network operation completed"
        ),
        Err(error) => {
            let reason = match error {
                CoreError::Decode { .. } => "invalid_input",
                CoreError::Network { .. } => "network_refused",
                CoreError::Transition { .. } => "transition_refused",
                CoreError::Extension { .. } => "extension_failure",
                CoreError::Store { .. } => "store_failure",
            };
            tracing::warn!(
                event = "LOCKIN_NETWORK_LIFECYCLE",
                subsystem = "network",
                operation,
                outcome = "error",
                reason,
                duration_ms,
                "network operation failed"
            );
        }
    }
    result
}

pub(crate) fn network_error(error: lockin_netcore::Error) -> CoreError {
    let reason = match error {
        lockin_netcore::Error::BadDeviceKey => "bad_device_key",
        lockin_netcore::Error::BadSignature => "bad_signature",
        lockin_netcore::Error::MissingGrant => "missing_grant",
        lockin_netcore::Error::GrantMismatch => "grant_mismatch",
        lockin_netcore::Error::GrantWindow => "grant_window",
        lockin_netcore::Error::UnknownTunnel => "unknown_tunnel",
        lockin_netcore::Error::DuplicateTunnel => "duplicate_tunnel",
        lockin_netcore::Error::BadConfig => "bad_config",
        lockin_netcore::Error::BadPacket => "bad_packet",
        lockin_netcore::Error::BadDns => "bad_dns",
        lockin_netcore::Error::ShortBuffer => "short_buffer",
        lockin_netcore::Error::NoEndpoint => "no_endpoint",
        lockin_netcore::Error::TorUnavailable => "tor_unavailable",
        lockin_netcore::Error::UdpOverTor => "udp_over_tor",
        lockin_netcore::Error::OpenVpn(_) => "openvpn_error",
    };
    refused(reason)
}

fn key32(bytes: &[u8]) -> Result<[u8; 32], CoreError> {
    bytes.try_into().map_err(|_| refused("bad_device_key"))
}

#[cfg(test)]
pub(crate) fn session_policy() -> Result<NetworkPolicy, CoreError> {
    with_live(|session, _scratch| Ok(session.policy().clone()))
}

pub(crate) fn with_live<T>(
    body: impl FnOnce(&mut Session, &mut [u8]) -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    let mut slot = lock();
    let live = slot.as_mut().ok_or_else(|| refused("not_open"))?;
    body(&mut live.session, &mut live.scratch)
}

fn taken(scratch: &[u8], len: usize) -> Result<Vec<u8>, CoreError> {
    scratch
        .get(..len)
        .map(<[u8]>::to_vec)
        .ok_or_else(|| refused("short_buffer"))
}

fn idle() -> NetIo {
    NetIo {
        tag: "idle".to_owned(),
        endpoint: String::new(),
        bytes: Vec::new(),
        dns_token: 0,
    }
}

fn tagged(tag: &str, endpoint: String, bytes: Vec<u8>) -> NetIo {
    NetIo {
        tag: tag.to_owned(),
        endpoint,
        bytes,
        dns_token: 0,
    }
}

pub(crate) fn from_egress(egress: Egress, scratch: &[u8]) -> Result<NetIo, CoreError> {
    let io = match egress {
        Egress::Drop => tagged("drop", String::new(), Vec::new()),
        Egress::Straight { len } => tagged("straight", String::new(), taken(scratch, len)?),
        Egress::Inject { len } => tagged("inject", String::new(), taken(scratch, len)?),
        Egress::Upstream { len, endpoint } => {
            tagged("upstream", endpoint.to_string(), taken(scratch, len)?)
        }
        Egress::ForwardDns => tagged("forward_dns", String::new(), Vec::new()),
        Egress::DirectDns => tagged("forward_dns_direct", String::new(), Vec::new()),
        Egress::Relay { len } => tagged("forward", String::new(), taken(scratch, len)?),
    };
    Ok(io)
}

/// Opens the process-wide session. A later call replaces it.
///
/// `public_key` is the device ed25519 public key. The private half never enters
/// `lockin-netcore`. `policy` is an encoded `NetworkPolicy`. `protections` is an
/// encoded `NetworkProtections`.
///
/// # Errors
///
/// `bad_device_key` when the public key is not 32 bytes.
/// [`CoreError::Decode`] when either message is not valid protobuf.
#[uniffi::export]
pub fn net_open(
    public_key: Vec<u8>,
    policy: Vec<u8>,
    protections: Vec<u8>,
) -> Result<(), CoreError> {
    crate::android_logging::init();
    let started = std::time::Instant::now();
    let result = (|| {
        let device_public_key = key32(&public_key)?;
        let policy = NetworkPolicy::decode(policy.as_slice())
            .map_err(|error| decode_error("NetworkPolicy", &error))?;
        let protections = NetworkProtections::decode(protections.as_slice())
            .map_err(|error| decode_error("NetworkProtections", &error))?;
        let session = Session::open(SessionConfig {
            device_public_key,
            protections,
            policy,
        });
        crate::blocked_persist::flush_if_dirty();
        *lock() = Some(Live {
            session,
            scratch: vec![0; SCRATCH],
            forward: Forwarder::default(),
            tor_flows: HashMap::new(),
            tor_held: HashMap::new(),
        });
        crate::blocked_persist::restore_open_session();
        Ok(())
    })();
    log_network_operation("session_open", started, result)
}

/// Imports one signed wg-quick config.
///
/// `grant` is an encoded [`Grant`]. Empty means no grant. With `guard_upstreams`
/// the session refuses a missing, mismatched, or expired grant.
///
/// # Errors
///
/// [`CoreError::Decode`] when `signature` is not a `TunnelSignature` or `grant`
/// is not a `Grant`. A stable `Network` reason when netcore rejects the import.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_import_wg_quick(
    id: String,
    display_name: String,
    text: String,
    signature: Vec<u8>,
    now_unix_ms: i64,
    grant: Vec<u8>,
) -> Result<(), CoreError> {
    let signature = TunnelSignature::decode(signature.as_slice())
        .map_err(|error| decode_error("TunnelSignature", &error))?;
    let grant = grant_or_pass(&id, now_unix_ms, &grant)?;
    with_live(|session, _scratch| {
        session
            .import_wg_quick(
                &id,
                &display_name,
                &text,
                signature,
                now_unix_ms,
                grant.as_ref(),
            )
            .map_err(network_error)
    })
}

/// Tunnel ids in storage order.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_list_ids() -> Result<Vec<String>, CoreError> {
    with_live(|session, _scratch| Ok(session.list().into_iter().map(|tunnel| tunnel.id).collect()))
}

/// Switches the active upstream. Filtering stays as it was.
///
/// `grant` is ignored. A stored upstream was already signed at import, and
/// selecting it does not lower protection. No upstream is the same kind of
/// selection. Import, update, and delete still honor `guard_upstreams`.
///
/// # Errors
///
/// A stable `Network` reason when netcore rejects the switch.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_activate(id: String, now_unix_ms: i64, grant: Vec<u8>) -> Result<(), CoreError> {
    let _ = grant;
    let started = std::time::Instant::now();
    let result = (|| {
        with_live_full(|live| {
            live.session
                .activate(&id, now_unix_ms, None)
                .map_err(network_error)?;
            if !live.session.tor_active() {
                clear_tor(live);
            }
            Ok(())
        })?
    })();
    log_network_operation("upstream_activate", started, result)
}

/// Drops the active upstream. Filtering stays on, and allowed packets go straight out.
///
/// `grant` is ignored. No upstream is a selection, the same as switching among
/// stored servers. Import, update, and delete still honor `guard_upstreams`.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_deactivate(now_unix_ms: i64, grant: Vec<u8>) -> Result<(), CoreError> {
    let _ = grant;
    let started = std::time::Instant::now();
    let result = (|| {
        with_live_full(|live| {
            live.session
                .deactivate(now_unix_ms, None)
                .map_err(network_error)?;
            clear_tor(live);
            Ok(())
        })?
    })();
    log_network_operation("upstream_deactivate", started, result)
}

/// Sets the Arti state/cache directory and starts bootstrap when Tor is Stopped.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run. `bad_config` when `data_dir` is empty.
#[uniffi::export]
pub fn net_tor_prepare(data_dir: String) -> Result<(), CoreError> {
    if data_dir.is_empty() {
        return Err(refused("bad_config"));
    }
    with_live(|session, _scratch| {
        let tor = session.tor_runtime_mut();
        tor.set_data_dir(data_dir);
        if matches!(
            tor.status(),
            lockin_netcore::tor::TorStatus::Stopped | lockin_netcore::tor::TorStatus::Failed
        ) {
            tor.start_bootstrap();
        }
        Ok(())
    })
}

/// Tor lifecycle status for UI: `stopped`, `bootstrapping`, `ready`, `dormant`, `failed`.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_tor_status() -> Result<String, CoreError> {
    with_live(|session, _scratch| {
        let status = session
            .tor_runtime()
            .map(lockin_netcore::tor::TorRuntime::status)
            .unwrap_or(lockin_netcore::tor::TorStatus::Stopped);
        Ok(match status {
            lockin_netcore::tor::TorStatus::Stopped => "stopped".into(),
            lockin_netcore::tor::TorStatus::Bootstrapping { percent } => {
                format!("bootstrapping:{percent}")
            }
            lockin_netcore::tor::TorStatus::Ready => "ready".into(),
            lockin_netcore::tor::TorStatus::Dormant => "dormant".into(),
            lockin_netcore::tor::TorStatus::Failed => "failed".into(),
        })
    })
}

/// Puts a bootstrapped Tor client to sleep, or wakes it.
///
/// The screen-off watch already waited out the grace. `Dormant` is not `ready`.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_tor_set_dormant(dormant: bool) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.tor_runtime_mut().set_dormant(dormant);
        Ok(())
    })
}

/// Registers `VpnService.protect(fd)` so Arti sockets do not hairpin into the TUN.
#[uniffi::export(with_foreign)]
pub trait TorSocketProtector: Send + Sync {
    /// Return true when the fd is protected onto the physical network.
    fn protect_fd(&self, fd: i32) -> bool;
}

/// Installs the Android `VpnService.protect` callback for Arti sockets.
#[uniffi::export]
pub fn net_tor_set_protector(protector: std::sync::Arc<dyn TorSocketProtector>) {
    lockin_netcore::tor::set_socket_protect(Some(std::sync::Arc::new(move |fd| {
        protector.protect_fd(fd)
    })));
}

/// Clears the protect callback when the VPN loop stops.
#[uniffi::export]
pub fn net_tor_clear_protector() {
    lockin_netcore::tor::set_socket_protect(None);
}

/// Registers `VpnService.protect(fd)` so `OpenVPN` sockets do not hairpin into the TUN.
#[uniffi::export(with_foreign)]
pub trait OpenVpnSocketProtector: Send + Sync {
    /// Return true when the fd is protected onto the physical network.
    fn protect_fd(&self, fd: i32) -> bool;
}

/// Installs the Android `VpnService.protect` callback for `OpenVPN` sockets.
#[uniffi::export]
pub fn net_openvpn_set_protector(protector: std::sync::Arc<dyn OpenVpnSocketProtector>) {
    lockin_netcore::openvpn::set_socket_protect(std::sync::Arc::new(move |fd| {
        protector.protect_fd(fd)
    }));
}

/// Clears the protect callback when the VPN loop stops.
#[uniffi::export]
pub fn net_openvpn_clear_protector() {
    lockin_netcore::openvpn::clear_socket_protect();
}

/// Sets the `OpenVPN` data directory and starts bootstrap when `OpenVPN` is `Stopped`.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run. `bad_config` when `data_dir` is empty.
#[uniffi::export]
pub fn net_openvpn_prepare(data_dir: String) -> Result<(), CoreError> {
    if data_dir.is_empty() {
        return Err(refused("bad_config"));
    }
    with_live(|session, _scratch| {
        let openvpn = session.openvpn_runtime_mut();
        openvpn.set_data_dir(data_dir);
        if matches!(
            openvpn.status(),
            lockin_netcore::openvpn::OpenVpnStatus::Stopped
                | lockin_netcore::openvpn::OpenVpnStatus::Failed
        ) {
            openvpn.start_bootstrap();
        }
        Ok(())
    })
}

/// `OpenVPN` lifecycle status for UI: `stopped`, `connecting`, `ready`, `failed`.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_openvpn_status() -> Result<String, CoreError> {
    with_live(|session, _scratch| {
        let status = session
            .openvpn_runtime()
            .map(lockin_netcore::openvpn::OpenVpnRuntime::status)
            .unwrap_or(lockin_netcore::openvpn::OpenVpnStatus::Stopped);
        Ok(match status {
            lockin_netcore::openvpn::OpenVpnStatus::Stopped => "stopped".into(),
            lockin_netcore::openvpn::OpenVpnStatus::Connecting => "connecting".into(),
            lockin_netcore::openvpn::OpenVpnStatus::Ready => "ready".into(),
            lockin_netcore::openvpn::OpenVpnStatus::Failed => "failed".into(),
        })
    })
}

/// Imports an `OpenVPN` upstream profile.
///
/// # Errors
///
/// Stable `Network` reasons from netcore. `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_import_openvpn(
    id: String,
    display_name: String,
    raw_ovpn: String,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session
            .import_openvpn(&id, &display_name, &raw_ovpn, now_unix_ms)
            .map_err(network_error)
    })
}

/// Imports a Tor upstream profile (storage only until Ready + activate).
///
/// # Errors
///
/// Stable `Network` reasons from netcore. `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_import_tor(id: String, display_name: String, now_unix_ms: i64) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session
            .import_tor(&id, &display_name, now_unix_ms)
            .map_err(network_error)
    })
}

/// Removes one imported tunnel.
///
/// No grant is passed. With `guard_upstreams` the session refuses this when
/// the tunnel is stored. Deleting the active tunnel clears it.
///
/// # Errors
///
/// A stable `Network` reason when netcore rejects the delete.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_delete(id: String, now_unix_ms: i64, grant: Vec<u8>) -> Result<(), CoreError> {
    let grant = grant_or_pass(&id, now_unix_ms, &grant)?;
    with_live(|session, _scratch| {
        session
            .delete(&id, now_unix_ms, grant.as_ref())
            .map_err(network_error)
    })
}

/// Changes the display name of an existing tunnel. The signed config is unchanged.
///
/// No grant is required because the `WireGuard` config and its signature are not
/// modified. This is intended for user-visible renames only.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run. `unknown_tunnel` when `id` is not stored.
#[uniffi::export]
pub fn net_set_display_name(id: String, display_name: String) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session
            .set_display_name(&id, &display_name)
            .map_err(network_error)
    })
}

/// Updates the `WireGuard` config of an existing tunnel. The id stays stable.
///
/// Verifies the new config and signature. With `guard_upstreams` a matching
/// [`UpstreamChangeGrant`] is required. If the tunnel is currently live, it is
/// reopened with the new config before the stored tunnel is committed, so a
/// failure leaves the old tunnel intact.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run. `unknown_tunnel` when `id` is not
/// stored. `bad_config` when `text` is not a valid wg-quick config.
/// `bad_signature` when the signature does not verify. With `guard_upstreams`,
/// `missing_grant`, `grant_mismatch`, or `grant_window` when the grant is absent,
/// mismatched, or expired.
#[uniffi::export]
pub fn net_update_wg_quick(
    id: String,
    display_name: String,
    text: String,
    signature: Vec<u8>,
    now_unix_ms: i64,
    grant: Vec<u8>,
) -> Result<(), CoreError> {
    let signature = TunnelSignature::decode(signature.as_slice())
        .map_err(|error| decode_error("TunnelSignature", &error))?;
    let grant = grant_or_pass(&id, now_unix_ms, &grant)?;
    with_live(|session, _scratch| {
        session
            .update_wg_quick(
                &id,
                &display_name,
                &text,
                signature,
                now_unix_ms,
                grant.as_ref(),
            )
            .map_err(network_error)
    })
}

/// The active tunnel id, or an empty string when none is active.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_active_id() -> Result<String, CoreError> {
    with_live(|session, _scratch| Ok(session.active_id().unwrap_or("").to_owned()))
}

/// Records Linux attribution for the following [`net_on_packet`] calls.
///
/// `app_id` on the packet stays the executable basename. `desktop_id` is an
/// extra policy key. Display fields are labels and must already be sanitized.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_note_packet_attribution(
    binary_name: String,
    desktop_id: String,
    attribution_kind: i32,
    display_name: String,
    safe_target: String,
    icon_key: String,
) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.note_packet_attribution(PacketAttr {
            binary_name,
            desktop_id,
            attribution_kind,
            display_name,
            safe_target,
            icon_key,
        });
        Ok(())
    })
}

/// One pre-attributed TUN packet for in-process batch processing (`lockind`).
pub struct TunPacketIn<'a> {
    pub uid: u32,
    pub app_id: &'a str,
    pub attr: Option<&'a PacketAttr>,
    pub packet: &'a [u8],
}

/// Aggregated outputs produced by processing a TUN read batch under one `SESSION` lock.
#[derive(Default)]
pub struct TunBatchOut {
    pub tun: Vec<Vec<u8>>,
    pub upstream: Vec<(SocketAddr, Vec<u8>)>,
    pub sends: Vec<Outbound>,
    pub dns: Vec<(bool, u64, String, Vec<u8>)>,
}

/// Configures the virtual TUN MTU negotiated by `smoltcp` (e.g. `16_384` for Linux
/// Local-Direct to cut packet count by >10x, or `1280` for upstream VPNs / Android).
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
pub fn net_forward_set_mtu(mtu: usize) -> Result<(), CoreError> {
    with_forward(|forward| forward.set_mtu(mtu))
}

/// Fast in-process variant of [`net_forward_reply`] taking a borrowed slice to avoid
/// cloning reply chunks on every read in `lockind`.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
pub fn net_forward_reply_slice(
    generation: u64,
    flow: u64,
    bytes: &[u8],
    now_ms: i64,
) -> Result<ForwardIo, CoreError> {
    with_forward(|forward| {
        let paced = forward.reply_paced(generation, flow, bytes, now_ms);
        ForwardIo {
            tun: paced.tun,
            sends: Vec::new(),
            accepted: u64::try_from(paced.accepted).unwrap_or(u64::MAX),
        }
    })
}

/// Verdict classification returned for each packet inspected by the Linux `NFQUEUE` data plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NfqAction {
    /// Flow passed inspection (e.g. verified TLS SNI, allowed non-TLS payload, or allowed UDP).
    /// Accept and stamp `ct mark = allow_gen` so subsequent packets stay in-kernel.
    AllowFlow,
    /// Packet is permitted (e.g. TCP SYN or empty ACK), but flow payload/SNI has not yet been
    /// inspected. Accept without stamping `ct mark` so the next packet still enters `NFQUEUE`.
    InspectNext,
    /// Split TCP `ClientHello` fragment held in `Session::hello_holds`; defer verdict until the
    /// completing segment arrives or the hold times out.
    HoldSplitHello,
    /// Flow is blocked (domain/SNI/ECH/QUIC/app/UID/sinkhole). Stamp `ct mark = block_gen` so
    /// `nftables` drops UDP or sends an immediate kernel TCP RST.
    BlockFlow,
}

/// Current monotonic policy generation of the live `lockin-netcore` session.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
pub fn net_policy_gen() -> Result<u64, CoreError> {
    with_live(|session, _scratch| Ok(session.policy_gen()))
}

/// Evaluates a batch of Linux `NFQUEUE` packets under a single `SESSION` mutex lock.
///
/// Returns `(actions, policy_gen)` with one [`NfqAction`] per input packet.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
pub fn net_eval_nfqueue_batch(
    packets: &[TunPacketIn<'_>],
    now_unix_ms: i64,
) -> Result<(Vec<NfqAction>, u64), CoreError> {
    let mut actions = Vec::with_capacity(packets.len());
    let (policy_gen, blocked_grew) = with_live_full(|live| {
        let blocked_before = live.session.blocked_request_count();
        for item in packets {
            if let Some(attr) = item.attr {
                live.session.note_packet_attribution(attr.clone());
            }
            if item.packet.len() > live.scratch.len() && item.packet.len() <= 262_144 {
                live.scratch.resize(item.packet.len(), 0);
            }
            let Ok(decision) = live.session.on_packet(
                item.uid,
                item.app_id,
                item.packet,
                now_unix_ms,
                &mut live.scratch,
            ) else {
                actions.push(NfqAction::BlockFlow);
                continue;
            };
            let action = classify_nfqueue_decision(
                &live.session,
                item.uid,
                item.packet,
                decision.outcome,
                decision.egress,
            );
            actions.push(action);
        }
        (
            live.session.policy_gen(),
            live.session.blocked_request_count() > blocked_before,
        )
    })?;
    if blocked_grew {
        crate::blocked_persist::note();
    }
    Ok((actions, policy_gen))
}

fn classify_nfqueue_decision(
    session: &Session,
    uid: u32,
    packet: &[u8],
    outcome: FlowOutcome,
    egress: Egress,
) -> NfqAction {
    if matches!(outcome, FlowOutcome::Blocked | FlowOutcome::BypassBlocked) {
        return NfqAction::BlockFlow;
    }
    match egress {
        Egress::Drop => {
            if outcome == FlowOutcome::Allowed && session.has_hello_hold(uid, packet) {
                NfqAction::HoldSplitHello
            } else {
                NfqAction::BlockFlow
            }
        }
        Egress::Inject { .. } => {
            if outcome == FlowOutcome::Allowed {
                // `Session::ipv6_too_big` synthesizes ICMPv6 PTB for a 1420B virtual TUN;
                // on kernel-native NFQUEUE Direct the real NIC handles MTU/GSO directly.
                if tcp_is_handshake_or_empty(packet) {
                    NfqAction::InspectNext
                } else {
                    NfqAction::AllowFlow
                }
            } else {
                NfqAction::BlockFlow
            }
        }
        Egress::Relay { .. } | Egress::Straight { .. } | Egress::Upstream { .. } => {
            if tcp_is_handshake_or_empty(packet) {
                NfqAction::InspectNext
            } else {
                NfqAction::AllowFlow
            }
        }
        Egress::ForwardDns | Egress::DirectDns => NfqAction::InspectNext,
    }
}

fn tcp_is_handshake_or_empty(packet: &[u8]) -> bool {
    let Some(first) = packet.first() else {
        return false;
    };
    let (ip_len, proto) = match first >> 4 {
        4 => {
            if packet.len() < 20 {
                return false;
            }
            (usize::from(first & 0x0f) * 4, packet[9])
        }
        6 => {
            if packet.len() < 40 {
                return false;
            }
            (40, packet[6])
        }
        _ => return false,
    };
    if proto != 6 || ip_len < 20 || packet.len() < ip_len + 20 {
        return false;
    }
    let tcp = &packet[ip_len..];
    let data_off = usize::from(tcp[12] >> 4) * 4;
    if data_off < 20 || tcp.len() < data_off {
        return false;
    }
    let flags = tcp[13];
    let payload_len = tcp.len() - data_off;
    (flags & 0x02) != 0 || payload_len == 0
}

/// Processes a batch of Linux TUN packets under a single `SESSION` mutex lock,
/// bypassing `UniFFI` `Vec`/`String` cloning and feeding `Relay`/`Straight` packets
/// directly into the in-process `Forwarder`.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
pub fn net_on_tun_batch(
    generation: u64,
    packets: &[TunPacketIn<'_>],
    now_unix_ms: i64,
    now_mono_ms: i64,
) -> Result<TunBatchOut, CoreError> {
    let mut out = TunBatchOut::default();
    let blocked_grew = with_live_full(|live| {
        let blocked_before = live.session.blocked_request_count();
        let tor_active = live.session.tor_active();
        for item in packets {
            if let Some(attr) = item.attr {
                live.session.note_packet_attribution(attr.clone());
            }
            let Ok(decision) = live.session.on_packet(
                item.uid,
                item.app_id,
                item.packet,
                now_unix_ms,
                &mut live.scratch,
            ) else {
                continue;
            };
            match decision.egress {
                Egress::Drop => {}
                Egress::Inject { len } => {
                    if let Some(slice) = live.scratch.get(..len)
                        && !slice.is_empty()
                    {
                        out.tun.push(slice.to_vec());
                    }
                }
                Egress::Upstream { len, endpoint } => {
                    if let Some(slice) = live.scratch.get(..len)
                        && !slice.is_empty()
                    {
                        out.upstream.push((endpoint, slice.to_vec()));
                    }
                }
                Egress::ForwardDns | Egress::DirectDns => {
                    if let Some((token, spec, query)) = live.session.take_dns_forward_with_token() {
                        out.dns
                            .push((decision.egress == Egress::DirectDns, token, spec, query));
                    }
                }
                Egress::Relay { len } | Egress::Straight { len } => {
                    if let Some(slice) = live.scratch.get(..len) {
                        let forwarded = live.forward.offer_at(generation, slice, now_mono_ms);
                        out.tun.extend(forwarded.tun);
                        if tor_active {
                            tor_apply_outbound(live, &forwarded.sends);
                            out.tun
                                .extend(tor_pump_replies(live, generation, now_mono_ms));
                        } else {
                            out.sends.extend(forwarded.sends);
                        }
                    }
                }
            }
        }
        live.session.blocked_request_count() > blocked_before
    })?;
    if blocked_grew {
        crate::blocked_persist::note();
    }
    Ok(out)
}

/// Filters one packet. `tag` says where `bytes` go.
///
/// # Errors
///
/// A stable `Network` reason when the packet or the scratch buffer is refused.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_on_packet(
    uid: u32,
    app_id: String,
    packet: Vec<u8>,
    now_unix_ms: i64,
) -> Result<NetIo, CoreError> {
    let io = with_live(|session, scratch| {
        let decision = session
            .on_packet(uid, &app_id, &packet, now_unix_ms, scratch)
            .map_err(network_error)?;
        if matches!(decision.egress, Egress::ForwardDns | Egress::DirectDns) {
            let (token, spec, query) = session
                .take_dns_forward_with_token()
                .ok_or_else(|| refused("no_forward"))?;
            let tag = if decision.egress == Egress::DirectDns {
                "forward_dns_direct"
            } else {
                "forward_dns"
            };
            return Ok(NetIo {
                tag: tag.to_owned(),
                endpoint: spec,
                bytes: query,
                dns_token: token,
            });
        }
        from_egress(decision.egress, scratch)
    })?;
    if net_blocked_request_count() > 0 {
        crate::blocked_persist::note();
    }
    Ok(io)
}

/// Copies the coordinator snapshot onto the packet session. The coordinator is unchanged.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_apply_observed() -> Result<(), CoreError> {
    let state = crate::lifecycle::runtime_state();
    with_live(|session, _scratch| {
        session.note_runtime(&state);
        Ok(())
    })
}

/// Gives one allowed IPv4 packet to the generation that owns the forwarder.
///
/// `now_ms` is the caller's monotonic clock. Idle UDP follows that clock.
/// When Tor upstream is active, Outbound dials go through Arti and `sends` is empty
/// so Android `DirectForward` never clearnet-dials.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_forward_offer(
    generation: u64,
    packet: Vec<u8>,
    now_ms: i64,
) -> Result<ForwardIo, CoreError> {
    with_live_full(|live| {
        let forwarded = live.forward.offer_at(generation, &packet, now_ms);
        if live.session.tor_active() {
            tor_apply_outbound(live, &forwarded.sends);
            let mut tun = forwarded.tun;
            tun.extend(tor_pump_replies(live, generation, now_ms));
            ForwardIo {
                tun,
                sends: Vec::new(),
                accepted: 0,
            }
        } else {
            forward_io(forwarded)
        }
    })
}

/// Aborts one direct TCP flow and returns the reset to write into the tun.
///
/// The app finished its handshake inside the stack before the physical dial
/// returned. A failed dial has to reset that socket or the app waits out its
/// own timeout.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_forward_reset(generation: u64, flow: u64, now_ms: i64) -> Result<ForwardIo, CoreError> {
    with_forward(|forward| {
        let tun = forward.reset_flow(generation, flow, now_ms);
        ForwardIo {
            tun,
            sends: Vec::new(),
            accepted: 0,
        }
    })
}

/// Writes physical-socket bytes back through that generation's stack.
///
/// `accepted` is the leading prefix that was kept. The caller retains
/// `bytes[accepted..]` and retries that tail, in order, after the app ACKs.
/// `now_ms` is the caller's monotonic clock. Idle UDP follows that clock.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_forward_reply(
    generation: u64,
    flow: u64,
    bytes: Vec<u8>,
    now_ms: i64,
) -> Result<ForwardIo, CoreError> {
    with_forward(|forward| {
        let paced = forward.reply_paced(generation, flow, &bytes, now_ms);
        ForwardIo {
            tun: paced.tun,
            sends: Vec::new(),
            accepted: u64::try_from(paced.accepted).unwrap_or(u64::MAX),
        }
    })
}

/// Closes one generation. A different generation's sockets stay open.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_forward_close(generation: u64) -> Result<(), CoreError> {
    with_live_full(|live| {
        live.forward.close(generation);
        clear_tor(live);
    })
}

/// Moves one generation's caller clock and drops UDP flows past the idle interval.
///
/// When Tor upstream is active, also pumps Arti stream reads into tun replies.
///
/// `now_ms` is the caller's monotonic clock, `SystemClock.elapsedRealtime()`.
/// Idle UDP follows that clock.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_forward_advance(generation: u64, now_ms: i64) -> Result<ForwardIo, CoreError> {
    with_live_full(|live| {
        let mut tun = live.forward.advance_tun(generation, now_ms);
        if live.session.tor_active() {
            tun.extend(tor_pump_replies(live, generation, now_ms));
        }
        ForwardIo {
            tun,
            sends: Vec::new(),
            accepted: 0,
        }
    })
}

/// Takes the flow IDs released by one generation.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_forward_take_released(generation: u64) -> Result<Vec<u64>, CoreError> {
    with_live_full(|live| {
        let released = live.forward.take_released(generation);
        for flow in &released {
            live.tor_held.remove(flow);
            if let Some(stream_id) = live.tor_flows.remove(flow) {
                live.session.tor_runtime_mut().close_stream(stream_id);
            }
        }
        released
    })
}

fn with_forward<T>(body: impl FnOnce(&mut Forwarder) -> T) -> Result<T, CoreError> {
    let mut slot = lock();
    let live = slot.as_mut().ok_or_else(|| refused("not_open"))?;
    Ok(body(&mut live.forward))
}

fn with_live_full<T>(body: impl FnOnce(&mut Live) -> T) -> Result<T, CoreError> {
    let mut slot = lock();
    let live = slot.as_mut().ok_or_else(|| refused("not_open"))?;
    Ok(body(live))
}

fn forward_io(forwarded: lockin_netcore::Forwarded) -> ForwardIo {
    ForwardIo {
        tun: forwarded.tun,
        sends: forwarded
            .sends
            .into_iter()
            .map(|send| ForwardSend {
                flow: send.flow,
                tcp: send.tcp,
                dest: send.dest.to_string(),
                bytes: send.bytes,
            })
            .collect(),
        accepted: 0,
    }
}

fn clear_tor(live: &mut Live) {
    live.tor_flows.clear();
    live.tor_held.clear();
}

fn tor_dest_host(session: &Session, dest: SocketAddr) -> String {
    session
        .tor_runtime()
        .and_then(|tor| tor.dns().reverse_lookup(&dest.ip()).map(str::to_owned))
        .unwrap_or_else(|| dest.ip().to_string())
}

fn tor_apply_outbound(live: &mut Live, sends: &[Outbound]) {
    for send in sends {
        if !send.tcp {
            // Tor is TCP-only; never clearnet-dial UDP while upstream is Tor.
            continue;
        }
        if let Some(&stream_id) = live.tor_flows.get(&send.flow) {
            let _ = live
                .session
                .tor_runtime_mut()
                .stream_write(stream_id, &send.bytes);
            continue;
        }
        let host = tor_dest_host(&live.session, send.dest);
        let Some(stream_id) = live
            .session
            .tor_runtime_mut()
            .open_stream(0, host, send.dest.port())
        else {
            continue;
        };
        live.tor_flows.insert(send.flow, stream_id);
        if !send.bytes.is_empty() {
            let _ = live
                .session
                .tor_runtime_mut()
                .stream_write(stream_id, &send.bytes);
        }
    }
}

fn tor_pump_replies(live: &mut Live, generation: u64, now_ms: i64) -> Vec<Vec<u8>> {
    let mut tun = Vec::new();
    let held: Vec<u64> = live.tor_held.keys().copied().collect();
    for flow in held {
        let Some(bytes) = live.tor_held.remove(&flow) else {
            continue;
        };
        tun.extend(pace_tor_reply(live, generation, flow, bytes, now_ms));
    }
    let pairs: Vec<(u64, u64)> = live
        .tor_flows
        .iter()
        .filter(|(flow, _)| !live.tor_held.contains_key(flow))
        .map(|(&flow, &stream)| (flow, stream))
        .collect();
    for (flow, stream_id) in pairs {
        let Some(bytes) = live.session.tor_runtime_mut().stream_read(stream_id) else {
            continue;
        };
        tun.extend(pace_tor_reply(live, generation, flow, bytes, now_ms));
    }
    tun
}

fn pace_tor_reply(
    live: &mut Live,
    generation: u64,
    flow: u64,
    bytes: Vec<u8>,
    now_ms: i64,
) -> Vec<Vec<u8>> {
    let paced = live.forward.reply_paced(generation, flow, &bytes, now_ms);
    if paced.accepted < bytes.len() {
        live.tor_held.insert(flow, bytes[paced.accepted..].to_vec());
    }
    paced.tun
}

/// Returns the pinned forwarder spec for an in-tunnel DNS reachability probe.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_dns_probe_spec(now_unix_ms: i64) -> Result<String, CoreError> {
    with_live(|session, _scratch| Ok(session.dns_probe_spec(now_unix_ms).unwrap_or_default()))
}

/// Turns one upstream DNS answer into a tun reply. `none` when the question is gone.
///
/// # Errors
///
/// A stable `Network` reason from netcore.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_receive_dns(message: Vec<u8>, now_unix_ms: i64, token: u64) -> Result<NetIo, CoreError> {
    with_live(|session, scratch| {
        let read = session
            .receive_dns_with_token(token, &message, now_unix_ms, scratch)
            .map_err(network_error)?;
        match read {
            Some(len) => Ok(tagged("inject", String::new(), taken(scratch, len)?)),
            None => Ok(tagged("none", String::new(), Vec::new())),
        }
    })
}

/// Feeds one datagram from the peer. `source` is `host:port`.
///
/// # Errors
///
/// `bad_endpoint` when `source` is not a socket address.
/// A stable `Network` reason from netcore.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_receive_upstream(
    datagram: Vec<u8>,
    source: String,
    now_unix_ms: i64,
) -> Result<NetIo, CoreError> {
    let from: SocketAddr = source.parse().map_err(|_| refused("bad_endpoint"))?;
    with_live(|session, scratch| {
        let read = session
            .receive_upstream(from, &datagram, now_unix_ms, scratch)
            .map_err(network_error)?;
        let io = match read {
            UpstreamRead::None => tagged("none", String::new(), Vec::new()),
            UpstreamRead::ToTun { len } => tagged("tun", String::new(), taken(scratch, len)?),
            UpstreamRead::ToPeer { len, endpoint } => {
                tagged("peer", endpoint.to_string(), taken(scratch, len)?)
            }
        };
        Ok(io)
    })
}

/// The selected peer's endpoint host. Empty when that endpoint is numeric or absent.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_selected_endpoint_host() -> Result<String, CoreError> {
    with_live(|session, _scratch| Ok(session.selected_endpoint_host().unwrap_or_default()))
}

/// Stores one resolved address on the selected peer. A numeric endpoint is unchanged.
///
/// `address` is the numeric host, without a port. The peer keeps its port.
/// This does not rotate peers, change the selected profile, or mark a route.
///
/// # Errors
///
/// `bad_endpoint` when `address` is not an IP address.
/// `no_endpoint` when no named peer is selected.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_selected_endpoint(address: String) -> Result<(), CoreError> {
    let ip: IpAddr = address.parse().map_err(|_| refused("bad_endpoint"))?;
    with_live(|session, _scratch| session.set_selected_address(ip).map_err(network_error))
}

/// Registers the host VPN process UID so Lock-In's own in-tunnel DNS sockets
/// are never dropped as third-party DoH/DoT leaks.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_own_uid(uid: u32) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_own_uid(uid);
        Ok(())
    })
}

/// Requests an immediate `WireGuard` handshake initiation on the next [`net_poll`],
/// used after network handovers or UDP socket rebinds.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_force_handshake() -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.force_handshake();
        Ok(())
    })
}

/// The next handshake or keepalive, or `idle`.
///
/// # Errors
///
/// A stable `Network` reason from netcore.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_poll(now_unix_ms: i64) -> Result<NetIo, CoreError> {
    with_live(|session, scratch| {
        let polled = session.poll(now_unix_ms, scratch).map_err(network_error)?;
        let io = match polled {
            PollSend::Idle => idle(),
            PollSend::Datagram { len, endpoint } => {
                tagged("datagram", endpoint.to_string(), taken(scratch, len)?)
            }
        };
        Ok(io)
    })
}

/// Encoded `NetworkHealth`.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_health(now_unix_ms: i64) -> Result<Vec<u8>, CoreError> {
    with_live(|session, _scratch| Ok(session.health(now_unix_ms).encode_to_vec()))
}

/// Handshake, DNS, and route-failure facts queued by the boringtun session.
///
/// Kinds are `handshake`, `peer_lost`, `peer_historical`, `dns_ready`,
/// `dns_failing`, and `route_failed`. A handshake is not a DNS or route fact.
/// There is no verified-route fact.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_take_facts(now_unix_ms: i64) -> Result<Vec<String>, CoreError> {
    with_live(|session, _scratch| Ok(session.take_facts(now_unix_ms)))
}

/// Stores the revision `begin_hop` assigned to the profile this session just activated.
pub(crate) fn note_session_hop(revision: u64) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.note_hop(revision);
        Ok(())
    })
}

/// Revision stamped on the activated session. Zero before the first hop.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn stamped_hop() -> Result<u64, CoreError> {
    with_live(|session, _scratch| Ok(session.hop_revision()))
}

/// What the session did with one Private DNS observation.
///
/// `running` is `dns-only` or `full-vpn`. `degraded` is 1 when health has a
/// reason. `tampers` is how many private-DNS records exist. `kind` is the
/// latest record's name, or empty.
/// The question from the last DNS packet handled by the session.
#[derive(uniffi::Record)]
pub struct DnsNote {
    pub uid: u32,
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct PrivateDnsState {
    pub running: String,
    pub degraded: u32,
    pub tampers: u32,
    pub kind: String,
}

/// Records the platform Private DNS switch and returns the session's view of it.
///
/// Private DNS does not select a transport mode. The first transition to on
/// writes one tamper. A repeat on does not write again. Off leaves the
/// configured mode alone.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_note_private_dns(on: bool, now_unix_ms: i64) -> Result<PrivateDnsState, CoreError> {
    with_live(|session, _scratch| {
        session.note_private_dns(on, now_unix_ms);
        Ok(private_dns_state(session, now_unix_ms))
    })
}

fn private_dns_state(session: &Session, now_unix_ms: i64) -> PrivateDnsState {
    let health = session.health(now_unix_ms);
    let records = session.private_dns_tampers();
    let kind = records
        .last()
        .map_or("", |record| record.kind().as_str_name());
    PrivateDnsState {
        running: mode_label(health.running_mode()).to_owned(),
        degraded: u32::from(!health.degraded_reason.is_empty()),
        tampers: u32::try_from(records.len()).unwrap_or(u32::MAX),
        kind: kind.to_owned(),
    }
}

fn mode_label(mode: NetworkMode) -> &'static str {
    match mode {
        NetworkMode::DnsOnly => "dns-only",
        NetworkMode::FullVpn => "full-vpn",
        NetworkMode::Off => "off",
        NetworkMode::Unspecified => "unspecified",
    }
}

/// Ed25519 public key for a 32-byte seed. The seed is not logged.
///
/// # Errors
///
/// `bad_device_key` when `seed` is not 32 bytes or `ring` rejects it.
#[uniffi::export]
pub fn device_public_key(seed: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    Ok(device_pair(&seed)?.public_key().as_ref().to_vec())
}

/// One picked file: its name and its bytes. A `.zip` name or a `PK\x03\x04`
/// magic means the bytes are an archive; anything else is one wg-quick config.
#[derive(uniffi::Record)]
pub struct WgFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// One parsed config from a picked file: the display name and the text.
#[derive(uniffi::Record)]
pub struct ParsedWgFile {
    pub name: String,
    pub text: String,
}

/// Parses picked files into wg-quick configs without signing or importing.
///
/// A zip is expanded by [`parse_wg_zip`] and every `.conf` in it is returned.
/// Any other file is read as one wg-quick config. No device key is used.
///
/// # Errors
///
/// `bad_config` when a file is not a zip or a wg-quick config.
/// `empty_files` when nothing was picked.
#[uniffi::export]
pub fn net_parse_wg_files(files: Vec<WgFile>) -> Result<Vec<ParsedWgFile>, CoreError> {
    let mut out = Vec::new();
    for file in files {
        let entries = if file.bytes.starts_with(b"PK\x03\x04") || is_zip(&file.name) {
            parse_wg_zip(&file.bytes).map_err(|_| refused("bad_config"))?
        } else {
            let text = std::str::from_utf8(&file.bytes)
                .map_err(|_| refused("bad_config"))?
                .to_owned();
            vec![(file.name.clone(), text)]
        };
        for (name, text) in entries {
            out.push(ParsedWgFile {
                name: display_name(&name),
                text,
            });
        }
    }
    if out.is_empty() {
        return Err(refused("empty_files"));
    }
    Ok(out)
}

/// One config ready to import: the tunnel id, the display name, and the text
/// the device key signed.
struct Draft {
    id: String,
    name: String,
    text: String,
    signature: TunnelSignature,
}

/// Imports the wg-quick configs in picked files.
///
/// A zip is expanded by [`parse_wg_zip`] and every `.conf` in it is imported.
/// Any other file is read as one wg-quick config. The device key signs each
/// config here, so `seed` is the same seed [`sign_wg_quick`] takes. The result
/// is the tunnel ids in import order.
///
/// With `guard_upstreams` one upstream pass covers one config, so a
/// multi-config archive imports its first config and then refuses. Pick the
/// archive again for the rest.
///
/// # Errors
///
/// `bad_device_key` when `seed` is not 32 bytes. `bad_config` when a file is
/// not a zip or a wg-quick config, and `empty_files` when nothing was picked.
/// A stable `Network` reason when netcore refuses one import.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_import_wg_files(
    files: Vec<WgFile>,
    seed: Vec<u8>,
    now_unix_ms: i64,
    grant: Vec<u8>,
) -> Result<Vec<String>, CoreError> {
    let pair = device_pair(&seed)?;
    let drafts = drafts(&files, &pair, now_unix_ms)?;
    let first = drafts.first().ok_or_else(|| refused("empty_files"))?;
    let grant = grant_or_pass(&first.id, now_unix_ms, &grant)?;
    with_live(|session, _scratch| {
        let mut ids = Vec::with_capacity(drafts.len());
        for draft in &drafts {
            session
                .import_wg_quick(
                    &draft.id,
                    &draft.name,
                    &draft.text,
                    draft.signature.clone(),
                    now_unix_ms,
                    grant.as_ref(),
                )
                .map_err(network_error)?;
            ids.push(draft.id.clone());
        }
        Ok(ids)
    })
}

/// Reads every picked file into drafts. Nothing is imported yet, so a refused
/// file leaves the session alone.
fn drafts(
    files: &[WgFile],
    pair: &Ed25519KeyPair,
    now_unix_ms: i64,
) -> Result<Vec<Draft>, CoreError> {
    let mut out = Vec::new();
    for file in files {
        let entries = if file.bytes.starts_with(b"PK\x03\x04") || is_zip(&file.name) {
            parse_wg_zip(&file.bytes).map_err(|_| refused("bad_config"))?
        } else {
            let text = std::str::from_utf8(&file.bytes)
                .map_err(|_| refused("bad_config"))?
                .to_owned();
            vec![(file.name.clone(), text)]
        };
        for (name, text) in entries {
            out.push(Draft {
                id: tunnel_id(&text),
                name: display_name(&name),
                text: text.clone(),
                signature: sign_config(pair, &text, now_unix_ms)?,
            });
        }
    }
    Ok(out)
}

fn is_zip(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".zip")
}

/// First six bytes of the config digest, hex. The same id the Android host
/// derives from the config text, so a re-import does not duplicate a tunnel.
fn tunnel_id(text: &str) -> String {
    use std::fmt::Write;
    let digest = digest::digest(&digest::SHA256, text.as_bytes());
    let mut id = String::with_capacity(12);
    for byte in digest.as_ref().iter().take(6) {
        let _ = write!(id, "{byte:02x}");
    }
    id
}

/// The file name without its directories or extension.
fn display_name(name: &str) -> String {
    let stem = name.rsplit('/').next().unwrap_or(name);
    let bare = stem
        .strip_suffix(".conf")
        .or_else(|| stem.strip_suffix(".zip"))
        .unwrap_or(stem);
    bare.to_owned()
}

fn sign_config(
    pair: &Ed25519KeyPair,
    text: &str,
    now_unix_ms: i64,
) -> Result<TunnelSignature, CoreError> {
    let config = parse_wg_quick(text).map_err(|e| network_error(e.into()))?;
    let digest = config_sha256(&config).map_err(network_error)?;
    let signature = pair.sign(&digest);
    Ok(TunnelSignature {
        device_public_key: pair.public_key().as_ref().to_vec(),
        config_sha256: digest.to_vec(),
        signature: signature.as_ref().to_vec(),
        signed_at_unix_ms: now_unix_ms,
    })
}

/// Encoded `TunnelSignature` over the canonical config hash.
///
/// The signature is ed25519 over the SHA-256 of the canonical wg-quick config,
/// the same construction `lockin-netcore` verifies. The seed is not logged and
/// does not enter that crate.
///
/// # Errors
///
/// `bad_device_key` when `seed` is not 32 bytes.
/// `bad_config` when `text` is not wg-quick.
#[uniffi::export]
pub fn sign_wg_quick(seed: Vec<u8>, text: String, now_unix_ms: i64) -> Result<Vec<u8>, CoreError> {
    let pair = device_pair(&seed)?;
    Ok(sign_config(&pair, &text, now_unix_ms)?.encode_to_vec())
}

/// Replaces the excluded uids. Those packets go straight out unless the VPN is required.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_excluded(uids: Vec<u32>) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_excluded_uids(&uids);
        Ok(())
    })
}

/// Replaces the include-only uid set. Empty turns include-only off.
/// A uid in both sets stays excluded.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_included(uids: Vec<u32>) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_included_uids(&uids);
        Ok(())
    })
}

/// Split tunneling policy for per-app UIDs and destination CIDRs.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NetSplitPolicy {
    pub excluded_uids: Vec<u32>,
    pub included_uids: Vec<u32>,
    pub bypass_cidrs: Vec<String>,
    pub default_tunneled: bool,
}

/// Configures split tunneling policy across UIDs and CIDR bypass ranges.
///
/// # Errors
///
/// `invalid_cidr` when a CIDR entry in `bypass_cidrs` cannot be parsed.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_split_policy(policy: NetSplitPolicy) -> Result<(), CoreError> {
    let mut bypass_cidrs = Vec::with_capacity(policy.bypass_cidrs.len());
    for cidr in &policy.bypass_cidrs {
        let net = lockin_netcore::IpNet::parse(cidr).ok_or_else(|| refused("invalid_cidr"))?;
        bypass_cidrs.push(net);
    }
    let split = lockin_netcore::SplitPolicy {
        excluded_uids: policy.excluded_uids.into_iter().collect(),
        included_uids: policy.included_uids.into_iter().collect(),
        bypass_cidrs,
        default_tunneled: policy.default_tunneled,
        ..Default::default()
    };
    with_live(|session, _scratch| {
        session.set_split_policy(split);
        Ok(())
    })
}

/// Sets domain allow mode from an encoded `DomainAllow`.
/// The block list is left as it was.
///
/// # Errors
///
/// [`CoreError::Decode`] when `allow` is not a `DomainAllow`.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_domain_allow(allow: Vec<u8>) -> Result<(), CoreError> {
    let allow = DomainAllow::decode(allow.as_slice())
        .map_err(|error| decode_error("DomainAllow", &error))?;
    with_live(|session, _scratch| {
        session.set_domain_allow_mode(allow.enabled);
        session.set_allow_names(&allow.names);
        Ok(())
    })
}

/// Private, link-local, and multicast go straight out when `enabled` is set
/// and the VPN is not required. DNS is not part of that bypass.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_lan_bypass(enabled: bool) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_lan_bypass(enabled);
        Ok(())
    })
}

/// Uses these imported tunnel ids as the hop chain, outer first.
/// An empty list uses the active tunnel. A missing id leaves the previous chain.
///
/// # Errors
///
/// A stable `Network` reason when an id is missing or the stored config is refused.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_hops(ids: Vec<String>, now_unix_ms: i64) -> Result<(), CoreError> {
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    with_live(|session, _scratch| session.set_hops(&refs, now_unix_ms).map_err(network_error))
}

/// Replaces the excluded app-ID set (lowercased binary/package names for Linux desktop split).
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_excluded_apps(apps: Vec<String>) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_excluded_apps(&apps);
        Ok(())
    })
}

/// Replaces the included app-ID set (include-only mode for Linux desktop split).
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_included_apps(apps: Vec<String>) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_included_apps(&apps);
        Ok(())
    })
}

/// Evaluates a raw DNS wire query against the live session's blocklists, host rules,
/// and per-app allow overrides, recording blocked hits in [`BlockedLog`].
///
/// Returns empty bytes when allowed, or a local DNS sinkhole/NXDOMAIN wire reply when blocked.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_eval_dns_query(
    uid: u32,
    app_id: String,
    query: Vec<u8>,
    now_unix_ms: i64,
) -> Result<Vec<u8>, CoreError> {
    let reply = with_live(|session, _scratch| {
        Ok(session
            .evaluate_dns_wire(uid, &app_id, &query, now_unix_ms)
            .unwrap_or_default())
    })?;
    if !reply.is_empty() {
        crate::blocked_persist::note();
    }
    Ok(reply)
}

/// Remembers addresses from an upstream DNS answer so the next connection to
/// one of those addresses is allowed through the tunnel.
///
/// The Linux DNS sink answers outside the tunnel. A following TCP SYN has no
/// name yet, and the filter drops that SYN unless this answer was remembered.
///
/// Returns the rewritten answer. When the message cannot be rewritten, the
/// original bytes are returned so the lookup still succeeds.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
pub fn net_note_dns_answer(message: Vec<u8>, now_unix_ms: i64) -> Result<Vec<u8>, CoreError> {
    with_live(|session, _scratch| {
        let mut out = vec![0_u8; message.len()];
        match session.take_upstream_dns(&message, now_unix_ms, &mut out) {
            Ok(len) => {
                out.truncate(len);
                Ok(out)
            }
            Err(_) => Ok(message),
        }
    })
}

/// Stores an encoded `OnDemandRules`.
///
/// # Errors
///
/// [`CoreError::Decode`] when `rules` is not `OnDemandRules`.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_on_demand(rules: Vec<u8>) -> Result<(), CoreError> {
    let rules = OnDemandRules::decode(rules.as_slice())
        .map_err(|error| decode_error("OnDemandRules", &error))?;
    with_live(|session, _scratch| {
        session.set_on_demand(rules);
        Ok(())
    })
}

/// Encoded `OnDemandDecision` for the stored rules and these `OnDemandFacts`.
///
/// # Errors
///
/// [`CoreError::Decode`] when `facts` is not `OnDemandFacts`.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_evaluate_on_demand(facts: Vec<u8>) -> Result<Vec<u8>, CoreError> {
    let facts = OnDemandFacts::decode(facts.as_slice())
        .map_err(|error| decode_error("OnDemandFacts", &error))?;
    with_live(|session, _scratch| Ok(session.evaluate_on_demand(&facts).encode_to_vec()))
}

/// Encoded `UidByteCounts` for uids this session has allowed or dropped.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_uid_counts() -> Result<Vec<u8>, CoreError> {
    with_live(|session, _scratch| Ok(session.uid_byte_counts().encode_to_vec()))
}

/// The decision for the packet [`net_on_packet`] just filtered.
///
/// `outcome` is `allowed`, `blocked`, `bypass_blocked`, or `unspecified`.
/// `bypass` is `none`, `unresolved`, `no_sni`, `ech`, `vpn_down`, `unsigned`, or `client_hello_timeout`.
///
/// # Errors
///
/// `no_packet` when nothing has been filtered yet.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_last() -> Result<NetDecision, CoreError> {
    with_live(|session, _scratch| {
        let decision = session
            .last_decision()
            .ok_or_else(|| refused("no_packet"))?;
        Ok(NetDecision {
            tag: decision_tag(decision.egress).to_owned(),
            outcome: outcome_token(decision.outcome).to_owned(),
            bypass: bypass_token(decision.bypass).to_owned(),
        })
    })
}

/// Drops packets from this uid. DNS answers for a blocked name still inject.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_block_uid(uid: u32) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.block_uid(uid);
        Ok(())
    })
}

/// Removes one uid from the block list.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_unblock_uid(uid: u32) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.unblock_uid(uid);
        Ok(())
    })
}

/// Question name from the last DNS packet. An empty name means that packet was not DNS.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_last_dns() -> Result<DnsNote, CoreError> {
    with_live(|session, _scratch| {
        let (uid, name) = session.last_dns().unwrap_or((0, ""));
        Ok(DnsNote {
            uid,
            name: name.to_owned(),
        })
    })
}

/// Sink every DNS question from these uids. Replaces the previous set.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn net_set_dns_sink_uids(uids: Vec<u32>) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_dns_sink_uids(&uids);
        Ok(())
    })
}

/// QUIC v1 Initial payload whose client hello carries `sni`.
#[uniffi::export]
#[must_use]
pub fn quic_initial(sni: String) -> Vec<u8> {
    lockin_netcore::client_initial(&sni)
}

/// Outcome and bypass of the last filtered packet. `tag` matches [`NetIo::tag`].
#[derive(uniffi::Record)]
pub struct NetDecision {
    pub tag: String,
    pub outcome: String,
    pub bypass: String,
}

fn decision_tag(egress: Egress) -> &'static str {
    match egress {
        Egress::Drop => "drop",
        Egress::Straight { .. } => "straight",
        Egress::Inject { .. } => "inject",
        Egress::Upstream { .. } => "upstream",
        Egress::ForwardDns => "forward_dns",
        Egress::DirectDns => "forward_dns_direct",
        Egress::Relay { .. } => "forward",
    }
}

pub(crate) fn outcome_token(outcome: FlowOutcome) -> &'static str {
    match outcome {
        FlowOutcome::Allowed => "allowed",
        FlowOutcome::Blocked => "blocked",
        FlowOutcome::BypassBlocked => "bypass_blocked",
        FlowOutcome::Unspecified => "unspecified",
    }
}

pub(crate) fn bypass_token(kind: BypassKind) -> &'static str {
    match kind {
        BypassKind::UnresolvedDestination => "unresolved",
        BypassKind::NoSni => "no_sni",
        BypassKind::Ech => "ech",
        BypassKind::VpnDown => "vpn_down",
        BypassKind::UpstreamUnsigned => "unsigned",
        BypassKind::ClientHelloTimeout => "client_hello_timeout",
        BypassKind::BrowserVpn => "browser_vpn",
        BypassKind::Unspecified => "none",
    }
}

/// DNS-only or full VPN. Any other value is refused and the session mode stays.
///
/// # Errors
///
/// `bad_mode` when `mode` is not one of those two.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_mode(mode: i32) -> Result<(), CoreError> {
    let started = std::time::Instant::now();
    let chosen = NetworkMode::try_from(mode).unwrap_or(NetworkMode::Unspecified);
    if !matches!(chosen, NetworkMode::DnsOnly | NetworkMode::FullVpn) {
        return log_network_operation("route_mode_change", started, Err(refused("bad_mode")));
    }
    let result = with_live(|session, _scratch| {
        let mut policy = session.policy().clone();
        policy.mode = i32::from(chosen);
        session.set_policy(policy);
        Ok(())
    });
    let operation = match chosen {
        NetworkMode::DnsOnly => "route_mode_dns_only",
        NetworkMode::FullVpn => "route_mode_full_vpn",
        _ => "route_mode_change",
    };
    log_network_operation(operation, started, result)
}

/// Replaces the rule-derived uid block list. A manual `block_uid` stays.
///
/// # Errors
///
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_set_rule_uids(uids: Vec<u32>) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.set_rule_uids(&uids);
        Ok(())
    })
}

/// Restores a tunnel that is already in `net_tunnels.json`. No grant is required.
///
/// # Errors
///
/// [`CoreError::Decode`] when `signature` is not a `TunnelSignature`.
/// A stable `Network` reason when the config does not verify.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_reload_wg_quick(
    id: String,
    display_name: String,
    text: String,
    signature: Vec<u8>,
    now_unix_ms: i64,
) -> Result<(), CoreError> {
    let signature = TunnelSignature::decode(signature.as_slice())
        .map_err(|error| decode_error("TunnelSignature", &error))?;
    with_live(|session, _scratch| {
        session
            .reload_wg_quick(&id, &display_name, &text, signature, now_unix_ms)
            .map_err(network_error)
    })
}

/// Restores the saved active id. A user switch still uses [`net_activate`].
///
/// # Errors
///
/// A stable `Network` reason when the id is missing or the signature fails.
/// `not_open` when [`net_open`] has not run.
#[uniffi::export]
pub fn net_reload_active(id: String, now_unix_ms: i64) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session
            .reload_active(&id, now_unix_ms)
            .map_err(network_error)
    })
}

/// Encoded [`BlockedRequests`] recorded by the live VPN session, newest first.
/// Returns an empty list when no session is open.
///
/// # Errors
/// Always returns `Ok`.
#[uniffi::export]
pub fn net_blocked_requests() -> Result<Vec<u8>, CoreError> {
    crate::blocked_persist::flush_if_dirty();
    blocked_requests_bytes()
}

pub(crate) fn blocked_requests_bytes() -> Result<Vec<u8>, CoreError> {
    let guard = lock();
    let Some(live) = guard.as_ref() else {
        return Ok(lockin_proto::network::v1::BlockedRequests::default().encode_to_vec());
    };
    Ok(live.session.blocked_requests().encode_to_vec())
}

pub(crate) fn restore_blocked_requests(
    snapshot: lockin_proto::network::v1::BlockedRequests,
) -> Result<(), CoreError> {
    with_live(|session, _scratch| {
        session.restore_blocked_requests(snapshot);
        Ok(())
    })
}

/// Remember the directory for the sealed blocked-request log and restore it.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn net_set_blocked_log_dir(dir: String) {
    crate::blocked_persist::set_dir(dir);
}

/// Distinct blocked request entries currently in the live VPN session log.
#[uniffi::export]
#[must_use]
pub fn net_blocked_request_count() -> u32 {
    let guard = lock();
    guard
        .as_ref()
        .map_or(0, |live| live.session.blocked_request_count())
}

/// Clears the live VPN session's blocked request log.
///
/// # Errors
/// Always returns `Ok`.
#[uniffi::export]
pub fn net_clear_blocked_requests() -> Result<(), CoreError> {
    let mut guard = lock();
    if let Some(live) = guard.as_mut() {
        live.session.clear_blocked_requests();
    }
    drop(guard);
    crate::blocked_persist::flush();
    Ok(())
}

fn device_pair(seed: &[u8]) -> Result<Ed25519KeyPair, CoreError> {
    let seed = key32(seed)?;
    Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|_| refused("bad_device_key"))
}

#[cfg(test)]
static SESSION_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub(crate) fn lock_session() -> std::sync::MutexGuard<'static, ()> {
    SESSION_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Drops the process session so a lifecycle test cannot activate a tunnel another test left open.
#[cfg(test)]
pub(crate) fn close_test_session() {
    *lock() = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::commitment::v1::{
        GrantScope, LevelEditGrant, UpstreamChangeGrant, grant_scope,
    };
    use lockin_proto::network::v1::{
        NetworkHealth, NetworkMode, OnDemandAction, OnDemandDecision, OnDemandMode,
        OnDemandTransport, UidByteCounts, UnresolvedAction,
    };

    const SEED: [u8; 32] = [7; 32];

    /// Two deflated `.conf` entries.
    const ZIP: &str = "UEsDBBQAAAAIABKFal2BRVdqkgAAAPYAAAAJAAAAd2ctYS5jb25mjY5BCsIwEEX3c4qeoJ0kFIrQRREXoQhZ6Kq4iM0ogZCWJFa8vQl6gP7hbwYe70/SJwoPPdMNVLCbTjTSp+qrYX96GIwJFGPGGNbleCM4nC/X8uEdAkyKKGTF6+7s/Dc85XFnezh5sy7Wp8xxFNnAmKgZHlrWcYTBueVNRqoy4bcAGwRFIdqYyKeRaNXOblT4Fr5QSwMEFAAAAAgAEoVqXa7JHWx8AAAA0gAAAAkAAAB3Zy1iLmNvbmaL9swrSS1KS0xOjeUKKMosSyxJ9U6tVLBVcHIMdCUS23I5pqQUpRYXA7UZGugZ6BnqGekbG3FxRQekphYBzS1NyslMhhobGOpGJLblcs1LKcjPzCsBmWtpoWdqqGdoYKBnYmVqaGFkwOWYk5NfnpriGQCyF2QtEOobcAEAUEsBAhQDFAAAAAgAEoVqXYFFV2qSAAAA9gAAAAkAAAAAAAAAAAAAAIABAAAAAHdnLWEuY29uZlBLAQIUAxQAAAAIABKFal2uyR1sfAAAANIAAAAJAAAAAAAAAAAAAACAAbkAAAB3Zy1iLmNvbmZQSwUGAAAAAAIAAgBuAAAAXAEAAAAA";

    /// One `.conf` carrying a `PostUp` line.
    const ZIP_POSTUP: &str = "UEsDBBQAAAAIABKFal1yepVmmwAAAPkAAAAJAAAAd2ctYS5jb25mjY5BCsIwFET3/xS5QNskRRChi9BWKC4MRXFRXLTNVyKhKUlUvL0peoDOMJuB4U3XTAHdrR/xCtLpVx/wgB9SELFeBQilHHofZ4ymi3mWc5DWh/McSz2HfjDoSSLI/theRFuR5EFEWdbyBNBJRBfxz8Ho8U+/N+XKFFBParZ6CnHHaR7pjOUpo7sN23IKwhj7RtXI5d7vHc0ofAFQSwECFAMUAAAACAAShWpdcnqVZpsAAAD5AAAACQAAAAAAAAAAAAAAgAEAAAAAd2ctYS5jb25mUEsFBgAAAAABAAEANwAAAMIAAAAAAA==";

    fn zip(encoded: &str) -> Vec<u8> {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("zip decodes")
    }

    fn hold() -> std::sync::MutexGuard<'static, ()> {
        super::lock_session()
    }

    fn text() -> String {
        "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.0.0.2/32
MTU = 1280

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = 203.0.113.10:51820
AllowedIPs = 0.0.0.0/0
PersistentKeepalive = 25
"
        .to_owned()
    }

    fn policy() -> Vec<u8> {
        NetworkPolicy {
            mode: i32::from(NetworkMode::FullVpn),
            ..NetworkPolicy::default()
        }
        .encode_to_vec()
    }

    fn protections(guard: bool) -> Vec<u8> {
        NetworkProtections {
            guard_upstreams: guard,
            ..NetworkProtections::default()
        }
        .encode_to_vec()
    }

    fn open_session(guard: bool) {
        let public = device_public_key(SEED.to_vec()).expect("public key");
        net_open(public, policy(), protections(guard)).expect("session opens");
    }

    #[test]
    fn signed_import_activates_without_a_handshake() {
        let _guard = hold();
        open_session(false);
        let body = text();
        let signature = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");
        net_import_wg_quick(
            "fixture".to_owned(),
            "Fixture".to_owned(),
            body,
            signature,
            10,
            Vec::new(),
        )
        .expect("import");
        assert_eq!(net_list_ids().expect("ids"), vec!["fixture".to_owned()]);
        assert_eq!(net_active_id().expect("active"), "");
        net_activate("fixture".to_owned(), 10, Vec::new()).expect("activate");
        assert_eq!(net_active_id().expect("active"), "fixture");
        let health = NetworkHealth::decode(net_health(10).expect("health").as_slice())
            .expect("health decodes");
        assert!(!health.upstream_connected);
        assert_eq!(
            health.degraded_reason,
            "upstream has no completed handshake"
        );
        let polled = net_poll(10).expect("poll");
        assert_eq!(polled.tag, "datagram");
        assert_eq!(polled.endpoint, "203.0.113.10:51820");
        assert_ne!(polled.bytes, Vec::<u8>::new());
    }

    #[test]
    fn private_dns_on_keeps_full_vpn_and_writes_one_tamper() {
        let _guard = hold();
        open_session(false);
        let off = net_note_private_dns(false, 1_000).expect("off");
        assert_eq!(off.running, "full-vpn");
        assert_eq!(off.degraded, 0);
        assert_eq!(off.tampers, 0);
        assert_eq!(off.kind, "");
        let on = net_note_private_dns(true, 2_000).expect("on");
        assert_eq!(on.running, "full-vpn");
        assert_eq!(on.degraded, 0);
        assert_eq!(on.tampers, 1);
        assert_eq!(on.kind, "TAMPER_KIND_PRIVATE_DNS_CHANGE");
        let again = net_note_private_dns(true, 3_000).expect("again");
        assert_eq!(again.running, "full-vpn");
        assert_eq!(again.tampers, 1);
        let restored = net_note_private_dns(false, 3_000).expect("restored");
        assert_eq!(restored.running, "full-vpn");
        assert_eq!(restored.degraded, 0);
        assert_eq!(restored.tampers, 1);
    }

    #[test]
    fn a_bad_signature_is_refused() {
        let _guard = hold();
        open_session(false);
        let body = text();
        let encoded = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");
        let mut signature = TunnelSignature::decode(encoded.as_slice()).expect("signature");
        let first = signature
            .signature
            .first_mut()
            .expect("signature has a byte");
        *first ^= 1;
        let refused = net_import_wg_quick(
            "fixture".to_owned(),
            "Fixture".to_owned(),
            body,
            signature.encode_to_vec(),
            10,
            Vec::new(),
        );
        assert!(matches!(
            refused,
            Err(CoreError::Network { reason }) if reason == "bad_signature"
        ));
        assert_eq!(net_list_ids().expect("ids"), Vec::<String>::new());
    }

    #[test]
    fn guard_upstreams_refuses_import_without_a_grant() {
        let _guard = hold();
        open_session(true);
        let body = text();
        let signature = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");
        let refused = net_import_wg_quick(
            "fixture".to_owned(),
            "Fixture".to_owned(),
            body,
            signature,
            10,
            Vec::new(),
        );
        assert!(matches!(
            refused,
            Err(CoreError::Network { reason }) if reason == "missing_grant"
        ));
        assert_eq!(net_list_ids().expect("ids"), Vec::<String>::new());
    }

    #[test]
    fn a_passed_challenge_lets_one_empty_grant_import() {
        let _guard = hold();
        open_session(true);
        let body = text();
        let signature = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");
        arm_upstream_pass();
        net_import_wg_quick(
            "fixture".to_owned(),
            "Fixture".to_owned(),
            body,
            signature,
            10,
            Vec::new(),
        )
        .expect("pass");
        assert_eq!(net_list_ids().expect("ids"), vec!["fixture".to_owned()]);
        assert!(!upstream_pass_ready());
    }

    #[test]
    fn delete_removes_an_imported_tunnel() {
        let _guard = hold();
        open_session(false);
        let body = text();
        let signature = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");
        net_import_wg_quick(
            "fixture".to_owned(),
            "Fixture".to_owned(),
            body,
            signature,
            10,
            Vec::new(),
        )
        .expect("import");
        net_delete("fixture".to_owned(), 11, Vec::new()).expect("delete");
        assert_eq!(net_list_ids().expect("ids"), Vec::<String>::new());
        let missing = net_delete("fixture".to_owned(), 12, Vec::new());
        assert!(matches!(
            missing,
            Err(CoreError::Network { reason }) if reason == "unknown_tunnel"
        ));
    }

    #[test]
    fn straight_out_returns_the_packet_bytes() {
        let _guard = hold();
        let public = device_public_key(SEED.to_vec()).expect("public key");
        net_open(
            public,
            NetworkPolicy::default().encode_to_vec(),
            protections(false),
        )
        .expect("session opens");
        let packet = vec![1_u8, 2, 3, 4];
        let io = net_on_packet(7, "app".to_owned(), packet.clone(), 1).expect("packet");
        assert_eq!(io.tag, "straight");
        assert_eq!(io.bytes, packet);
        assert_eq!(io.endpoint, "");
    }

    #[test]
    fn client_controls_round_trip_without_a_private_key() {
        let _guard = hold();
        let public = device_public_key(SEED.to_vec()).expect("public key");
        net_open(
            public,
            NetworkPolicy {
                mode: i32::from(NetworkMode::FullVpn),
                unresolved: i32::from(UnresolvedAction::Allow),
                ..NetworkPolicy::default()
            }
            .encode_to_vec(),
            protections(false),
        )
        .expect("session opens");
        net_set_excluded(vec![4]).expect("exclude");
        net_set_included(vec![9]).expect("include");
        net_set_lan_bypass(true).expect("lan");
        let missing = net_set_hops(vec!["nope".to_owned()], 1);
        assert!(matches!(
            missing,
            Err(CoreError::Network { reason }) if reason == "unknown_tunnel"
        ));
        let body = text();
        let signature = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");
        net_import_wg_quick(
            "fixture".to_owned(),
            "Fixture".to_owned(),
            body,
            signature,
            10,
            Vec::new(),
        )
        .expect("import");
        net_set_hops(vec!["fixture".to_owned()], 10).expect("hops");
        net_set_hops(Vec::new(), 10).expect("clear hops");

        net_set_on_demand(
            OnDemandRules {
                mode: i32::from(OnDemandMode::WifiOnly),
                ..OnDemandRules::default()
            }
            .encode_to_vec(),
        )
        .expect("rules");
        let decision = OnDemandDecision::decode(
            net_evaluate_on_demand(
                OnDemandFacts {
                    transport: i32::from(OnDemandTransport::Cell),
                    screen_on: true,
                    ..OnDemandFacts::default()
                }
                .encode_to_vec(),
            )
            .expect("evaluate")
            .as_slice(),
        )
        .expect("decision");
        assert_eq!(decision.action(), OnDemandAction::Leave);

        net_set_domain_allow(
            DomainAllow {
                enabled: true,
                names: vec!["ok.example".to_owned()],
            }
            .encode_to_vec(),
        )
        .expect("allow");
        let denied = ipv4_tcp([1, 2, 3, 4], 443, &tls_hello("no.example"));
        let allowed = ipv4_tcp([1, 2, 3, 5], 443, &tls_hello("ok.example"));
        let dropped = net_on_packet(2, "app".to_owned(), denied.clone(), 1).expect("drop");
        assert_eq!(dropped.tag, "drop");
        let passed = net_on_packet(3, "app".to_owned(), allowed.clone(), 1).expect("pass");
        assert_eq!(passed.tag, "straight");
        let counts = UidByteCounts::decode(net_uid_counts().expect("counts").as_slice())
            .expect("counts decode");
        let row = |uid: u32| {
            counts
                .counts
                .iter()
                .find(|item| item.uid == uid)
                .unwrap_or_else(|| panic!("missing {uid}"))
        };
        assert_eq!(row(2).dropped_bytes, u64::try_from(denied.len()).unwrap());
        assert_eq!(row(2).allowed_bytes, 0);
        assert_eq!(row(3).allowed_bytes, u64::try_from(allowed.len()).unwrap());
        assert_eq!(row(3).dropped_bytes, 0);
    }

    fn ipv4_tcp(dst: [u8; 4], dport: u16, payload: &[u8]) -> Vec<u8> {
        let total = 40 + payload.len();
        let mut packet = vec![0_u8; total];
        packet[0] = 0x45;
        packet[2..4].copy_from_slice(&u16::try_from(total).unwrap().to_be_bytes());
        packet[8] = 64;
        packet[9] = 6;
        packet[12..16].copy_from_slice(&[10, 0, 0, 2]);
        packet[16..20].copy_from_slice(&dst);
        packet[20..22].copy_from_slice(&40_000_u16.to_be_bytes());
        packet[22..24].copy_from_slice(&dport.to_be_bytes());
        packet[32] = 0x50;
        packet[40..].copy_from_slice(payload);
        packet
    }

    fn tls_hello(sni: &str) -> Vec<u8> {
        let name = sni.as_bytes();
        let sni_body = 5 + name.len();
        let ext_total = 4 + sni_body;
        let mut body = Vec::new();
        body.extend_from_slice(&0x0303_u16.to_be_bytes());
        body.extend_from_slice(&[0x11; 32]);
        body.push(0);
        body.extend_from_slice(&2_u16.to_be_bytes());
        body.extend_from_slice(&0x1301_u16.to_be_bytes());
        body.push(1);
        body.push(0);
        body.extend_from_slice(&u16::try_from(ext_total).unwrap().to_be_bytes());
        body.extend_from_slice(&0_u16.to_be_bytes());
        body.extend_from_slice(&u16::try_from(sni_body).unwrap().to_be_bytes());
        body.extend_from_slice(&u16::try_from(sni_body - 2).unwrap().to_be_bytes());
        body.push(0);
        body.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
        body.extend_from_slice(name);
        let mut handshake = vec![0x01];
        let len = u32::try_from(body.len()).unwrap().to_be_bytes();
        handshake.extend_from_slice(&len[1..]);
        handshake.extend_from_slice(&body);
        let mut record = vec![0x16, 0x03, 0x01];
        record.extend_from_slice(&u16::try_from(handshake.len()).unwrap().to_be_bytes());
        record.extend_from_slice(&handshake);
        record
    }

    #[test]
    fn a_live_upstream_grant_imports_and_a_bad_grant_keeps_the_active_id() {
        let _guard = hold();
        open_session(true);
        let body = text();
        let signature = sign_wg_quick(SEED.to_vec(), body.clone(), 10).expect("sign");

        arm_upstream_pass();
        net_import_wg_quick(
            "fixture".to_owned(),
            "Fixture".to_owned(),
            body.clone(),
            signature.clone(),
            10,
            Vec::new(),
        )
        .expect("import");
        net_activate("fixture".to_owned(), 10, Vec::new()).expect("activate");
        assert_eq!(net_active_id().expect("active"), "fixture");

        for raw in [
            upstream_grant("fixture", 0, 100),
            level_edit_grant(),
            upstream_grant("other", 0, 5),
        ] {
            let refused = net_import_wg_quick(
                "other".to_owned(),
                "Other".to_owned(),
                body.clone(),
                signature.clone(),
                20,
                raw,
            );
            assert!(matches!(
                refused,
                Err(CoreError::Network { reason }) if reason == "bad_signature"
            ));
            assert_eq!(net_active_id().expect("active"), "fixture");
        }

        net_reload_wg_quick("saved".to_owned(), "Saved".to_owned(), body, signature, 30)
            .expect("reload");
        net_reload_active("saved".to_owned(), 30).expect("reload active");
        assert_eq!(net_active_id().expect("active"), "saved");
        net_activate("fixture".to_owned(), 40, Vec::new()).expect("switch");
        assert_eq!(net_active_id().expect("active"), "fixture");
        net_deactivate(50, Vec::new()).expect("direct");
        assert_eq!(net_active_id().expect("active"), "");
    }

    #[test]
    fn split_policy_configures_split_rules() {
        let _guard = hold();
        open_session(false);
        let policy = NetSplitPolicy {
            excluded_uids: vec![10001],
            included_uids: vec![10002],
            bypass_cidrs: vec!["192.168.1.0/24".to_owned()],
            default_tunneled: true,
        };
        net_set_split_policy(policy).expect("split policy sets");

        let bad_policy = NetSplitPolicy {
            excluded_uids: Vec::new(),
            included_uids: Vec::new(),
            bypass_cidrs: vec!["invalid_cidr".to_owned()],
            default_tunneled: true,
        };
        assert!(net_set_split_policy(bad_policy).is_err());
    }

    #[test]
    fn a_picked_conf_and_a_zip_import_every_config() {
        let _guard = hold();
        open_session(false);
        let other = text().replace("203.0.113.10", "192.0.2.30");
        let ids = net_import_wg_files(
            vec![
                WgFile {
                    name: "office.conf".to_owned(),
                    bytes: other.into_bytes(),
                },
                WgFile {
                    name: "provider.zip".to_owned(),
                    bytes: zip(ZIP),
                },
            ],
            SEED.to_vec(),
            10,
            Vec::new(),
        )
        .expect("import");
        assert_eq!(ids.len(), 3);
        let mut listed = net_list_ids().expect("ids");
        listed.sort();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(listed, sorted);
        assert_eq!(net_active_id().expect("active"), "");
        net_activate(ids[0].clone(), 10, Vec::new()).expect("activate");
        assert_eq!(net_active_id().expect("active"), ids[0]);
    }

    #[test]
    fn a_zip_with_postup_is_refused() {
        let _guard = hold();
        open_session(false);
        let refused = net_import_wg_files(
            vec![WgFile {
                name: "provider.zip".to_owned(),
                bytes: zip(ZIP_POSTUP),
            }],
            SEED.to_vec(),
            10,
            Vec::new(),
        );
        assert!(matches!(
            refused,
            Err(CoreError::Network { reason }) if reason == "bad_config"
        ));
        assert_eq!(net_list_ids().expect("ids"), Vec::<String>::new());
    }

    #[test]
    fn an_oversized_zip_is_refused() {
        let _guard = hold();
        open_session(false);
        let refused = net_import_wg_files(
            vec![WgFile {
                name: "provider.zip".to_owned(),
                bytes: vec![0_u8; 256 * 1024 + 1],
            }],
            SEED.to_vec(),
            10,
            Vec::new(),
        );
        assert!(matches!(
            refused,
            Err(CoreError::Network { reason }) if reason == "bad_config"
        ));
        assert_eq!(net_list_ids().expect("ids"), Vec::<String>::new());
    }

    #[test]
    fn a_bad_seed_or_an_empty_pick_is_refused() {
        let _guard = hold();
        open_session(false);
        assert!(matches!(
            net_import_wg_files(Vec::new(), SEED.to_vec(), 10, Vec::new()),
            Err(CoreError::Network { reason }) if reason == "empty_files"
        ));
        assert!(matches!(
            net_import_wg_files(
                vec![WgFile { name: "a.conf".to_owned(), bytes: b"nope".to_vec() }],
                vec![1_u8; 31],
                10,
                Vec::new(),
            ),
            Err(CoreError::Network { reason }) if reason == "bad_device_key"
        ));
        assert_eq!(net_list_ids().expect("ids"), Vec::<String>::new());
    }

    #[test]
    fn a_guarded_pick_needs_one_pass() {
        let _guard = hold();
        open_session(true);
        let pick = || {
            net_import_wg_files(
                vec![WgFile {
                    name: "a.conf".to_owned(),
                    bytes: text().into_bytes(),
                }],
                SEED.to_vec(),
                10,
                Vec::new(),
            )
        };
        assert!(matches!(
            pick(),
            Err(CoreError::Network { reason }) if reason == "missing_grant"
        ));
        assert_eq!(net_list_ids().expect("ids"), Vec::<String>::new());
        arm_upstream_pass();
        pick().expect("import");
        assert_eq!(net_list_ids().expect("ids").len(), 1);
    }

    fn upstream_grant(id: &str, start: i64, end: i64) -> Vec<u8> {
        Grant {
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::UpstreamChange(UpstreamChangeGrant {
                    upstream_id: id.to_owned(),
                })),
            }),
            starts_at_unix_ms: start,
            ends_at_unix_ms: end,
            ..Grant::default()
        }
        .encode_to_vec()
    }

    fn level_edit_grant() -> Vec<u8> {
        Grant {
            scope: Some(GrantScope {
                kind: Some(grant_scope::Kind::LevelEdit(LevelEditGrant {
                    level_id: "level".to_owned(),
                })),
            }),
            starts_at_unix_ms: 0,
            ends_at_unix_ms: 100,
            ..Grant::default()
        }
        .encode_to_vec()
    }

    #[test]
    fn client_hello_timeout_bypass_token() {
        assert_eq!(
            bypass_token(BypassKind::ClientHelloTimeout),
            "client_hello_timeout"
        );
        assert_eq!(bypass_token(BypassKind::Ech), "ech");
        assert_eq!(bypass_token(BypassKind::NoSni), "no_sni");
    }
}
