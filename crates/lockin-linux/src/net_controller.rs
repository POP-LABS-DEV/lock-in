//! Production Linux desktop VPN controller driving `lockin_ffi::net`, `/dev/net/tun` (`lockin0`),
//! policy routing (`table 51820`, priority `6000` after Tailscale's `5270`), hardened `nftables`
//! (`inet lockin_net`), DNS management (`resolvectl` / `/etc/resolv.conf` backup), and a full
//! async packet carrier supporting WireGuard, OpenVPN, Tor, Local-Direct smoltcp forwarding,
//! in-tunnel DoH/DoT, and DNS-only mode.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use lockin_ffi::lifecycle::{
    NetCommand, NetFact, net_advance_coordinator, submit_command, submit_fact,
};
use lockin_ffi::net::{
    NetIo, NfqAction, TunPacketIn, net_active_id, net_apply_observed, net_dns_probe_spec,
    net_eval_nfqueue_batch, net_forward_advance, net_forward_close, net_forward_offer,
    net_forward_reply, net_forward_reply_slice, net_forward_reset, net_forward_set_mtu,
    net_forward_take_released, net_on_tun_batch, net_policy_gen, net_poll, net_receive_dns,
    net_receive_upstream, net_selected_endpoint_host, net_set_own_uid, net_set_selected_endpoint,
    net_take_facts,
};
use lockin_netcore::{Outbound, PacketAttr};
use lockin_netlinux::dns_forward::resolve_dns_spec;
use lockin_netlinux::{
    COEXIST_RULE_PRIORITY_BYPASS, COEXIST_RULE_PRIORITY_TUNNEL, COEXIST_RULE_PRIORITY_VPN_MARKS,
    DEFAULT_DNS_SINK_PORT, DEFAULT_NFQUEUE_NUM, DNS_ADDR, DnsBlockTable, DnsEvalCallback,
    DnsNoteCallback, EXTERNAL_VPN_MARKS, FWMARK, HardenedNetSpec, NFT_TABLE, NetSpec, NfqPacket,
    NfqSocket, NfqueueSpec, PacketOwner, ROUTE_TABLE, SocketOwnerCache, TUN_ADDR, Tun,
    competing_rule_ahead_of, detect_other_vpns, hardened_document, install_host_resolv_fallback,
    next_nfqueue_gen, nfqueue_marks_for_gen, nfqueue_rotate_document, primary_other_vpn_iface,
    restore_host_resolv_fallback, run_dns_sink_with_owners, set_fwmark, tailscale_exit_node_active,
};
use lockin_proto::ipc::v1::{WatchEventsResponse, watch_events_response};
use lockin_proto::network::v1::{
    AlwaysOnObservation, AttributionKind, LockdownObservation, TunnelProtocol,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use serde::{Deserialize, Serialize};
use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, UdpSocket};
use tokio::sync::{Notify, broadcast, mpsc, watch};

use crate::ipc::LinuxNetMeta;

const NET_STATE_FILE: &str = "linux-net-state.json";
const TUN_NAME: &str = "lockin0";
/// Local-Direct TUN MTU: packets only cross the local host TUN into `smoltcp`
/// before exiting on real kernel TCP/UDP sockets, so 16 KiB cuts syscalls and
/// `smoltcp` packet count by >10x compared to 1280 B.
const DIRECT_TUN_MTU: u32 = 16_384;
/// Marks the INPUT accepts that return redirected Tailscale DNS replies.
const TAILSCALE_DNS_REPLY_COMMENT: &str = "lockin-ts-dns";
const RULE_PRIORITY_LAN_BYPASS: u32 = 5950;
const RULE_PRIORITY_TUNNEL: u32 = 6000;
/// After Tailscale (5270) and the tunnel capture, before the main table.
/// Marked sockets keep the normal route. On-link routes stay. The default does not.
const FAMILY_OFF_MARK: u32 = 6080;
const FAMILY_OFF_LOCAL: u32 = 6081;
const FAMILY_OFF_DEAD: u32 = 6082;
const PACKET_BUF: usize = 65_536;
/// Fallback wait when a flow's pending_tx window is full (primary wakeup is via `Notify`).
const TCP_REPLY_PACE: Duration = Duration::from_millis(15);
/// Packets pulled from lockin0 before the carrier returns to its timers.
const TUN_DRAIN_BATCH: usize = 64;
/// Tun-bound packets waiting on the writer. The reader drops instead of waiting
/// when this is full, so one slow write cannot stall every other connection.
const TUN_WRITE_QUEUE: usize = 512;
/// How often a live handshake is checked by sending one DNS query through the tunnel.
const REACHABILITY_PROBE: Duration = Duration::from_secs(45);
/// DNS A query for dns.adguard-dns.com. Same bytes the phone probe sends.
const REACHABILITY_QUERY: &[u8] = &[
    0x4c, 0x49, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, b'd', b'n', b's',
    0x0b, b'a', b'd', b'g', b'u', b'a', b'r', b'd', b'-', b'd', b'n', b's', 0x03, b'c', b'o', b'm',
    0x00, 0x00, 0x01, 0x00, 0x01,
];

/// Persisted representation of one imported desktop tunnel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedTunnel {
    pub id: String,
    pub name: String,
    pub config: String,
    pub protocol: i32,
    #[serde(default)]
    pub signature_b64: String,
    #[serde(default)]
    pub imported_at: i64,
}

/// Persisted desktop network settings and tunnels stored under `/var/lib/lockin/linux-net-state.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PersistedNetState {
    pub running: bool,
    #[serde(default)]
    pub manual_disconnect: bool,
    pub dns_only: bool,
    pub force_slot: bool,
    pub lan_bypass: bool,
    #[serde(default)]
    pub coexist_mode: bool,
    #[serde(default)]
    pub domain_allow_enabled: bool,
    #[serde(default)]
    pub domain_allow_names: Vec<String>,
    #[serde(default)]
    pub on_demand_b64: String,
    pub active_id: String,
    #[serde(default)]
    pub hops: Vec<String>,
    #[serde(default)]
    pub included: Vec<String>,
    #[serde(default)]
    pub excluded: Vec<String>,
    #[serde(default)]
    pub tunnels: Vec<PersistedTunnel>,
}

/// Extracted TUN address and MTU configuration for `lockin0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunShape {
    pub v4_cidr: String,
    pub v6_cidr: Option<String>,
    pub mtu: u32,
    pub dns_addr: String,
}

impl Default for TunShape {
    fn default() -> Self {
        Self {
            v4_cidr: TUN_ADDR.to_owned(),
            v6_cidr: None,
            mtu: 1280,
            dns_addr: DNS_ADDR.to_owned(),
        }
    }
}

/// Parses `[Interface]` Address/MTU from a WireGuard config (or returns local-capture defaults).
#[must_use]
pub fn parse_tun_shape(config_text: Option<&str>) -> TunShape {
    let mut shape = TunShape::default();
    let Some(text) = config_text else {
        return shape;
    };
    if !text.contains("[Interface]") {
        return shape;
    }
    let mut in_interface = false;
    let mut found_v4 = None;
    let mut found_v6 = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_interface = line.eq_ignore_ascii_case("[Interface]");
            continue;
        }
        if !in_interface {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key.eq_ignore_ascii_case("Address") {
            for entry in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let (ip_part, prefix_part) = entry
                    .split_once('/')
                    .map_or((entry, None), |(a, p)| (a.trim(), Some(p.trim())));
                if let Ok(ip) = ip_part.parse::<IpAddr>() {
                    match ip {
                        IpAddr::V4(_) if found_v4.is_none() => {
                            let prefix = prefix_part
                                .and_then(|p| p.parse::<u8>().ok())
                                .filter(|&p| p <= 32)
                                .unwrap_or(32);
                            found_v4 = Some(format!("{ip}/{prefix}"));
                        }
                        IpAddr::V6(_) if found_v6.is_none() => {
                            let prefix = prefix_part
                                .and_then(|p| p.parse::<u8>().ok())
                                .filter(|&p| p <= 128)
                                .unwrap_or(128);
                            found_v6 = Some(format!("{ip}/{prefix}"));
                        }
                        _ => {}
                    }
                }
            }
        } else if key.eq_ignore_ascii_case("MTU") {
            if let Ok(mtu) = val.parse::<u32>()
                && (576..=1500).contains(&mtu)
            {
                shape.mtu = mtu;
            }
        }
    }
    if let Some(v4) = found_v4 {
        shape.v4_cidr = v4;
    }
    shape.v6_cidr = found_v6;
    shape
}

/// Resolves any named `Endpoint = host:port` in a WireGuard config into `Endpoint = host=ip:port`,
/// matching Android `WgQuickText.resolveEndpoints` so `lockin-netcore` can dial immediately.
#[must_use]
pub fn resolve_wg_endpoints(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    for (idx, line) in text.lines().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let trimmed = line.trim();
        if let Some((key_raw, val_raw)) = line.split_once('=')
            && key_raw.trim().eq_ignore_ascii_case("Endpoint")
        {
            let val = val_raw.trim();
            if !val.contains('=')
                && !val.starts_with('[')
                && let Some((host, port)) = val.rsplit_once(':')
                && host.parse::<IpAddr>().is_err()
                && let Ok(port_num) = port.parse::<u16>()
                && let Ok(addrs) = (host, port_num).to_socket_addrs()
            {
                let mut picked = None;
                for sa in addrs {
                    if sa.is_ipv4() {
                        picked = Some(sa.ip());
                        break;
                    }
                    if picked.is_none() {
                        picked = Some(sa.ip());
                    }
                }
                if let Some(ip) = picked {
                    let formatted = match ip {
                        IpAddr::V4(v4) => format!("{host}={v4}:{port}"),
                        IpAddr::V6(v6) => format!("{host}=[{v6}]:{port}"),
                    };
                    out.push_str(key_raw);
                    out.push_str("= ");
                    out.push_str(&formatted);
                    continue;
                }
            }
        }
        let _ = trimmed;
        out.push_str(line);
    }
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Extracts the displayable `Endpoint` host:port from a WireGuard or OpenVPN config.
#[must_use]
pub fn extract_endpoint(config: &str) -> String {
    for line in config.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("Endpoint")
        {
            let val = v.trim();
            return val
                .split_once('=')
                .map_or_else(|| val.to_owned(), |(_, after)| after.to_owned());
        }
        if let Some(rest) = trimmed.strip_prefix("remote ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() >= 2 {
                return format!("{}:{}", parts[0], parts[1]);
            }
            if let Some(host) = parts.first() {
                return (*host).to_owned();
            }
        }
    }
    String::new()
}

struct RunningCarrier {
    generation: u64,
    shutdown_tx: watch::Sender<bool>,
    handle: tokio::task::JoinHandle<()>,
    dns_guard_handle: Option<tokio::task::JoinHandle<()>>,
    host_applied: bool,
    dns_only: bool,
    nfqueue_direct: bool,
    coexist_mode: bool,
    coexist_dns_guard_fallback: bool,
    shape: TunShape,
}

/// Shared atomic generation state for kernel-native `NFQUEUE` + `ct mark` policy rotation.
struct NfqPolicyState {
    active: AtomicBool,
    generation: AtomicU16,
    allow_mark: AtomicU32,
    block_mark: AtomicU32,
    last_session_gen: AtomicU64,
    rotate_lock: Mutex<()>,
}

impl NfqPolicyState {
    fn new() -> Self {
        let (allow, block) = nfqueue_marks_for_gen(1);
        Self {
            active: AtomicBool::new(false),
            generation: AtomicU16::new(1),
            allow_mark: AtomicU32::new(allow),
            block_mark: AtomicU32::new(block),
            last_session_gen: AtomicU64::new(0),
            rotate_lock: Mutex::new(()),
        }
    }

    fn reset_for_start(&self, session_gen: u64) -> (u32, u32) {
        let _guard = self
            .rotate_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (allow, block) = nfqueue_marks_for_gen(1);
        self.generation.store(1, Ordering::Release);
        self.allow_mark.store(allow, Ordering::Release);
        self.block_mark.store(block, Ordering::Release);
        self.last_session_gen.store(session_gen, Ordering::Release);
        self.active.store(true, Ordering::Release);
        (allow, block)
    }

    fn deactivate(&self) {
        self.active.store(false, Ordering::Release);
    }

    fn current_marks(&self) -> (u32, u32) {
        (
            self.allow_mark.load(Ordering::Acquire),
            self.block_mark.load(Ordering::Acquire),
        )
    }

    fn last_session_gen(&self) -> u64 {
        self.last_session_gen.load(Ordering::Acquire)
    }

    fn rotate_if_needed(&self, force: bool, observed_session_gen: Option<u64>) {
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        let _guard = self
            .rotate_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        if let Some(obs) = observed_session_gen {
            let prev = self.last_session_gen.load(Ordering::Acquire);
            if !force && obs == prev {
                return;
            }
            self.last_session_gen.store(obs, Ordering::Release);
        }
        let cur = self.generation.load(Ordering::Acquire);
        let next = next_nfqueue_gen(cur);
        let (allow, block) = nfqueue_marks_for_gen(next);
        self.generation.store(next, Ordering::Release);
        self.allow_mark.store(allow, Ordering::Release);
        self.block_mark.store(block, Ordering::Release);
        let doc = nfqueue_rotate_document(allow, block);
        if let Err(err) = run_cmd_stdin("nft", &["-f", "-"], &doc) {
            tracing::warn!(%err, "failed to rotate NFQUEUE policy generation sets");
        }
    }
}

/// Thread-safe handle managing the live Linux TUN / NFQUEUE / DNS-only carrier and host routing.
#[derive(Clone)]
pub struct LinuxVpnController {
    state_dir: PathBuf,
    production: bool,
    running: Arc<Mutex<Option<RunningCarrier>>>,
    dns_table: Arc<RwLock<DnsBlockTable>>,
    owner_cache: Arc<Mutex<SocketOwnerCache>>,
    nfq_policy: Arc<NfqPolicyState>,
    start_instant: Instant,
}

impl LinuxVpnController {
    #[must_use]
    pub fn new(state_dir: PathBuf, production: bool) -> Self {
        // Ensure both Arti Tor and OpenVPN dial sockets with SO_MARK = 0x4c49.
        lockin_netlinux::install_linux_socket_protect();
        lockin_netcore::openvpn::set_socket_protect(Arc::new(|fd| set_fwmark(fd).is_ok()));
        Self {
            state_dir,
            production,
            running: Arc::new(Mutex::new(None)),
            dns_table: Arc::new(RwLock::new(DnsBlockTable::default())),
            owner_cache: Arc::new(Mutex::new(SocketOwnerCache::default())),
            nfq_policy: Arc::new(NfqPolicyState::new()),
            start_instant: Instant::now(),
        }
    }

    fn monotonic_ms(&self) -> u64 {
        u64::try_from(self.start_instant.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn report_capture(&self, kind: &str, generation: u64) {
        let _ = submit_fact(
            &NetFact {
                kind: kind.to_owned(),
                generation,
                hop_revision: 0,
                request_id: String::new(),
            },
            self.monotonic_ms(),
            now_unix_ms(),
        );
    }

    /// Loads persisted network state and replays tunnels into `lockin_ffi::net`.
    pub fn restore_persisted(&self, net_meta: &Arc<Mutex<LinuxNetMeta>>) -> PersistedNetState {
        if self.production {
            log_cleanup_error(restore_host_resolv_fallback());
        }
        let path = self.state_dir.join(NET_STATE_FILE);
        let saved: PersistedNetState = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        let now = now_unix_ms();
        let on_demand_bytes = if saved.on_demand_b64.is_empty() {
            Vec::new()
        } else {
            base64::engine::general_purpose::STANDARD
                .decode(&saved.on_demand_b64)
                .unwrap_or_default()
        };
        let migrated_hops: Vec<String> = saved
            .hops
            .iter()
            .map(|id| {
                if id == "tor-builtin" {
                    "tor".to_owned()
                } else {
                    id.clone()
                }
            })
            .collect();
        let migrated_active = if saved.active_id == "tor-builtin" {
            "tor".to_owned()
        } else {
            saved.active_id.clone()
        };

        let mut meta = net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        meta.running = false;
        meta.manual_disconnect = saved.manual_disconnect;
        meta.dns_only = saved.dns_only;
        meta.force_slot = saved.force_slot;
        meta.lan_bypass = saved.lan_bypass;
        meta.coexist_mode = saved.coexist_mode;
        meta.domain_allow_enabled = saved.domain_allow_enabled;
        meta.domain_allow_names = saved.domain_allow_names.clone();
        meta.on_demand_bytes = on_demand_bytes.clone();
        meta.hops = migrated_hops.clone();
        meta.included = saved.included.clone();
        meta.excluded = saved.excluded.clone();

        for t in &saved.tunnels {
            let tid = if t.id == "tor-builtin" {
                "tor".to_owned()
            } else {
                t.id.clone()
            };
            let loaded = match TunnelProtocol::try_from(t.protocol) {
                Ok(TunnelProtocol::Wireguard) => {
                    let sig = base64::engine::general_purpose::STANDARD
                        .decode(&t.signature_b64)
                        .unwrap_or_default();
                    lockin_ffi::net::net_reload_wg_quick(
                        tid.clone(),
                        t.name.clone(),
                        t.config.clone(),
                        sig,
                        if t.imported_at > 0 {
                            t.imported_at
                        } else {
                            now
                        },
                    )
                }
                Ok(TunnelProtocol::Openvpn) => lockin_ffi::net::net_import_openvpn(
                    tid.clone(),
                    t.name.clone(),
                    t.config.clone(),
                    now,
                ),
                Ok(TunnelProtocol::Tor) => {
                    let res = lockin_ffi::net::net_import_tor(tid.clone(), t.name.clone(), now);
                    if res.is_ok() {
                        let tor_dir = self.state_dir.join("tor");
                        let _ = fs::create_dir_all(&tor_dir);
                        let _ = lockin_ffi::net::net_tor_prepare(
                            tor_dir.to_string_lossy().into_owned(),
                        );
                    }
                    res
                }
                _ => continue,
            };
            if loaded.is_ok() {
                meta.tunnel_names.insert(tid.clone(), t.name.clone());
                meta.tunnel_configs.insert(tid.clone(), t.config.clone());
                meta.tunnel_protocols.insert(tid.clone(), t.protocol);
                if !t.signature_b64.is_empty() {
                    meta.tunnel_signatures
                        .insert(tid.clone(), t.signature_b64.clone());
                }
            }
        }

        if !migrated_active.is_empty()
            && lockin_ffi::net::net_reload_active(migrated_active.clone(), now).is_ok()
        {
            meta.active_id = migrated_active.clone();
            let _ = lockin_ffi::lifecycle::net_sync_selected_profile(
                migrated_active,
                self.monotonic_ms(),
                now,
            );
        }
        let mode = if saved.dns_only {
            lockin_proto::network::v1::NetworkMode::DnsOnly
        } else {
            lockin_proto::network::v1::NetworkMode::FullVpn
        };
        let _ = lockin_ffi::net::net_set_mode(i32::from(mode));
        let _ = lockin_ffi::net::net_set_lan_bypass(saved.lan_bypass);
        let inc_aliases = crate::window::desktop_apps::resolve_app_aliases(None, &saved.included);
        let exc_aliases = crate::window::desktop_apps::resolve_app_aliases(None, &saved.excluded);
        let _ = lockin_ffi::net::net_set_included_apps(inc_aliases);
        let _ = lockin_ffi::net::net_set_excluded_apps(exc_aliases);
        if saved.domain_allow_enabled || !saved.domain_allow_names.is_empty() {
            let allow = lockin_proto::network::v1::DomainAllow {
                enabled: saved.domain_allow_enabled,
                names: saved.domain_allow_names.clone(),
            };
            let _ = lockin_ffi::net::net_set_domain_allow(allow.encode_to_vec());
        }
        if !on_demand_bytes.is_empty() {
            let _ = lockin_ffi::net::net_set_on_demand(on_demand_bytes);
        }
        if !migrated_hops.is_empty() {
            let _ = lockin_ffi::net::net_set_hops(migrated_hops, now);
        }
        saved
    }

    /// Saves current `LinuxNetMeta` to `/var/lib/lockin/linux-net-state.json`.
    pub fn persist_meta(&self, net_meta: &Arc<Mutex<LinuxNetMeta>>) {
        let payload = {
            let meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut tunnels = Vec::new();
            for (id, config) in &meta.tunnel_configs {
                tunnels.push(PersistedTunnel {
                    id: id.clone(),
                    name: meta
                        .tunnel_names
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| id.clone()),
                    config: config.clone(),
                    protocol: meta
                        .tunnel_protocols
                        .get(id)
                        .copied()
                        .unwrap_or_else(|| i32::from(TunnelProtocol::Wireguard)),
                    signature_b64: meta.tunnel_signatures.get(id).cloned().unwrap_or_default(),
                    imported_at: now_unix_ms(),
                });
            }
            // Also include Tor tunnels which may not have raw text in tunnel_configs.
            for (id, &proto) in &meta.tunnel_protocols {
                if !meta.tunnel_configs.contains_key(id) {
                    tunnels.push(PersistedTunnel {
                        id: id.clone(),
                        name: meta
                            .tunnel_names
                            .get(id)
                            .cloned()
                            .unwrap_or_else(|| id.clone()),
                        config: String::new(),
                        protocol: proto,
                        signature_b64: String::new(),
                        imported_at: now_unix_ms(),
                    });
                }
            }
            PersistedNetState {
                running: meta.running,
                manual_disconnect: meta.manual_disconnect,
                dns_only: meta.dns_only,
                force_slot: meta.force_slot,
                lan_bypass: meta.lan_bypass,
                coexist_mode: meta.coexist_mode,
                domain_allow_enabled: meta.domain_allow_enabled,
                domain_allow_names: meta.domain_allow_names.clone(),
                on_demand_b64: if meta.on_demand_bytes.is_empty() {
                    String::new()
                } else {
                    base64::engine::general_purpose::STANDARD.encode(&meta.on_demand_bytes)
                },
                active_id: meta.active_id.clone(),
                hops: meta.hops.clone(),
                included: meta.included.clone(),
                excluded: meta.excluded.clone(),
                tunnels,
            }
        };
        if let Ok(text) = serde_json::to_string_pretty(&payload) {
            let _ = fs::create_dir_all(&self.state_dir);
            let dest = self.state_dir.join(NET_STATE_FILE);
            let tmp = self.state_dir.join("linux-net-state.json.tmp");
            let wrote = (|| -> io::Result<()> {
                use std::fs::OpenOptions;
                use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
                let mut file = OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&tmp)?;
                file.write_all(text.as_bytes())?;
                file.sync_all()?;
                fs::rename(&tmp, &dest)?;
                fs::set_permissions(&dest, fs::Permissions::from_mode(0o600))?;
                Ok(())
            })();
            if wrote.is_err() {
                let _ = fs::remove_file(&tmp);
            }
        }
    }

    /// Updates the DNS-only block table from the latest `PolicyBundle`.
    pub fn refresh_dns_block_table(&self, bundle_bytes: &[u8]) {
        let Ok(bundle) = PolicyBundle::decode(bundle_bytes) else {
            return;
        };
        let mut blocked = Vec::new();
        for flow in &bundle.flows {
            if !flow.enabled {
                continue;
            }
            for sel in &flow.selects {
                if matches!(sel.kind.as_str(), "host" | "domain") && !sel.key.trim().is_empty() {
                    blocked.push(sel.key.trim().to_ascii_lowercase());
                }
            }
        }
        let exceptions = bundle
            .network
            .as_ref()
            .map(|n| {
                n.exceptions
                    .iter()
                    .map(|e| e.key.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if let Ok(mut guard) = self.dns_table.write() {
            guard.blocked_suffixes = blocked;
            guard.exception_suffixes = exceptions;
        }
        self.rotate_nfqueue_policy_gen();
    }

    /// Rotates `inet lockin_net`'s `allow_gen` and `block_gen` conntrack mark sets when
    /// the kernel-native `NFQUEUE` Local-Direct carrier is active, forcing live flows to
    /// re-enter `NFQUEUE` on their next packet so newly added blocks take effect immediately.
    pub fn rotate_nfqueue_policy_gen(&self) {
        if !self.production {
            return;
        }
        let session_gen = net_policy_gen().ok();
        self.nfq_policy.rotate_if_needed(true, session_gen);
    }

    /// Starts (or restarts) the real Linux VPN carrier + host routing/nftables/DNS.
    ///
    /// # Errors
    /// Returns a human-readable reason if opening `/dev/net/tun` or applying host routes fails.
    pub fn start(
        &self,
        net_meta: &Arc<Mutex<LinuxNetMeta>>,
        events_tx: &broadcast::Sender<WatchEventsResponse>,
        snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    ) -> Result<(), String> {
        let mut carrier = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .manual_disconnect = false;
        self.start_locked(&mut carrier, net_meta, events_tx, snapshot_fn)
    }

    /// Starts on demand only if a manual Stop has not taken precedence.
    pub fn start_on_demand(
        &self,
        net_meta: &Arc<Mutex<LinuxNetMeta>>,
        events_tx: &broadcast::Sender<WatchEventsResponse>,
        snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
        require_vpn: bool,
    ) -> bool {
        let mut carrier = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let should_start = {
            let meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            !meta.running && (!meta.manual_disconnect || require_vpn)
        };
        should_start
            && self
                .start_locked(&mut carrier, net_meta, events_tx, snapshot_fn)
                .is_ok()
    }

    fn start_locked(
        &self,
        carrier: &mut Option<RunningCarrier>,
        net_meta: &Arc<Mutex<LinuxNetMeta>>,
        events_tx: &broadcast::Sender<WatchEventsResponse>,
        snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    ) -> Result<(), String> {
        let result = self.start_inner(carrier, net_meta, events_tx, snapshot_fn);
        if let Err(ref err) = result {
            self.record_stopped(net_meta, err.clone());
        }
        result
    }

    fn start_inner(
        &self,
        carrier: &mut Option<RunningCarrier>,
        net_meta: &Arc<Mutex<LinuxNetMeta>>,
        events_tx: &broadcast::Sender<WatchEventsResponse>,
        snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    ) -> Result<(), String> {
        let previous_cidr = carrier
            .as_ref()
            .map(|running| running.shape.v4_cidr.clone());
        self.stop_inner(carrier)
            .map_err(|err| format!("VPN cleanup failed: {err}"))?;

        let (dns_only, lan_bypass, coexist_mode, active_config, active_id) = {
            let meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let active = net_active_id()
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| meta.active_id.clone());
            let cfg = meta.tunnel_configs.get(&active).cloned();
            (
                meta.dns_only,
                meta.lan_bypass,
                meta.coexist_mode,
                cfg,
                active,
            )
        };
        let detected_vpns = detect_other_vpns();
        let other_iface = detected_vpns
            .first()
            .map_or_else(String::new, |v| v.iface.clone());
        let coexist_ifaces: Vec<String> = detected_vpns.iter().map(|v| v.iface.clone()).collect();
        let use_coexist = coexist_mode && !dns_only;

        let now = now_unix_ms();
        let mono = self.monotonic_ms();

        // Advance coordinator lifecycle state so UI reflects Starting -> Active cleanly.
        if !active_id.is_empty() {
            let _ = submit_command(
                NetCommand {
                    kind: "connect".to_owned(),
                    tunnel_id: active_id.clone(),
                    target_request_id: String::new(),
                    consent_granted: true,
                },
                mono,
                now,
            );
        }
        let step = submit_command(
            NetCommand {
                kind: "enable".to_owned(),
                tunnel_id: String::new(),
                target_request_id: String::new(),
                consent_granted: true,
            },
            mono,
            now,
        )
        .map_err(|e| format!("coordinator enable failed: {e}"))?;
        // No upstream is local-direct. Without this, a saved WireGuard profile
        // stays selected and every IPv4 packet captured by lockin0 is dropped.
        if active_id.is_empty() {
            submit_command(
                NetCommand {
                    kind: "disconnect".to_owned(),
                    tunnel_id: String::new(),
                    target_request_id: String::new(),
                    consent_granted: true,
                },
                mono,
                now,
            )
            .map_err(|e| format!("coordinator direct failed: {e}"))?;
        }
        let generation = step
            .establish_generation
            .max(step.resource_generation)
            .max(1);

        // Resolve named WireGuard endpoint right before bringing up the policy route so
        // system DNS can resolve the peer hostname cleanly before lockin0 captures traffic.
        if let Ok(host) = net_selected_endpoint_host()
            && !host.is_empty()
            && let Ok(addrs) = (host.as_str(), 51820u16).to_socket_addrs()
        {
            if let Some(ip) = addrs.map(|sa| sa.ip()).find(IpAddr::is_ipv4).or_else(|| {
                (host.as_str(), 51820u16)
                    .to_socket_addrs()
                    .ok()?
                    .next()
                    .map(|sa| sa.ip())
            }) {
                let _ = net_set_selected_endpoint(ip.to_string());
            }
        }

        // Prepare Tor / OpenVPN runtimes if active.
        if active_id == "tor"
            || active_id == "tor-builtin"
            || active_config.as_deref().is_some_and(|c| c.contains("tor:"))
        {
            let tor_dir = self.state_dir.join("tor");
            let _ = fs::create_dir_all(&tor_dir);
            let _ = lockin_ffi::net::net_tor_prepare(tor_dir.to_string_lossy().into_owned());
        }
        if active_config.as_deref().is_some_and(is_openvpn_config) {
            let ovpn_dir = self.state_dir.join("openvpn");
            let _ = fs::create_dir_all(&ovpn_dir);
            let _ = lockin_ffi::net::net_openvpn_prepare(ovpn_dir.to_string_lossy().into_owned());
        }

        let shape = parse_tun_shape(active_config.as_deref());
        let family_block = family_block(
            active_config.as_deref(),
            active_id.is_empty(),
            shape.v6_cidr.is_some(),
        );
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        if !self.production {
            // In sandbox/dev/test mode, never touch host /dev/net/tun, ip rules, or nftables.
            let _ = submit_fact(
                &NetFact {
                    kind: "capture_up".to_owned(),
                    generation,
                    hop_revision: 0,
                    request_id: String::new(),
                },
                self.monotonic_ms(),
                now_unix_ms(),
            );
            let _ = net_apply_observed();
            {
                let mut meta = net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.running = true;
                meta.coexist_fallback_dns_guard = false;
                meta.coexist_other_vpn_iface = other_iface;
                meta.note.clear();
            }
            self.persist_meta(net_meta);
            let handle = tokio::spawn(async move {
                let mut rx = shutdown_rx;
                let _ = rx.changed().await;
            });
            *carrier = Some(RunningCarrier {
                generation,
                shutdown_tx,
                handle,
                dns_guard_handle: None,
                host_applied: false,
                dns_only,
                nfqueue_direct: false,
                coexist_mode: use_coexist,
                coexist_dns_guard_fallback: false,
                shape,
            });
            return Ok(());
        }

        let eval_cb = netcore_dns_eval();
        let note_cb = dns_note_answer();
        let mut coexist_fallback = false;
        let mut nfqueue_direct = false;
        let mut dns_guard_handle: Option<tokio::task::JoinHandle<()>> = None;
        let mut note = String::new();

        let direct = active_id.is_empty();
        let tun_mtu = effective_tun_mtu(shape.mtu, direct);
        let _ = net_forward_set_mtu(usize::try_from(tun_mtu).unwrap_or(1280));
        let shared_owners = Arc::clone(&self.owner_cache);

        let force_direct_tun = std::env::var("LOCKIN_LINUX_DIRECT_TUN").as_deref() == Ok("1");
        let nfq_attempt = if direct && !dns_only && !force_direct_tun {
            match NfqSocket::open(DEFAULT_NFQUEUE_NUM) {
                Ok(sock) => {
                    // Inform Session that capture is up before recording initial policy_gen
                    // so the first packet does not trigger a redundant generation rotation.
                    self.report_capture("capture_up", generation);
                    let _ = net_apply_observed();
                    let (allow_mark, block_mark) = self
                        .nfq_policy
                        .reset_for_start(net_policy_gen().unwrap_or(0));
                    let tbl = Arc::clone(&self.dns_table);
                    let guard_rx = shutdown_rx.clone();
                    let guard_eval = Arc::clone(&eval_cb);
                    let guard_note = Arc::clone(&note_cb);
                    let guard_owners = Arc::clone(&shared_owners);
                    let dns_task = tokio::spawn(async move {
                        if let Err(err) = run_dns_sink_with_owners(
                            DEFAULT_DNS_SINK_PORT,
                            tbl,
                            Some(guard_eval),
                            Some(guard_note),
                            guard_owners,
                            guard_rx,
                        )
                        .await
                        {
                            tracing::warn!(%err, "Linux NFQUEUE DNS sink exited");
                        }
                    });
                    let tx = events_tx.clone();
                    let snap = Arc::clone(&snapshot_fn);
                    let start_inst = self.start_instant;
                    let owners = Arc::clone(&shared_owners);
                    let nfq_pol = Arc::clone(&self.nfq_policy);
                    let nfq_rx = shutdown_rx.clone();
                    let nfq_task = tokio::spawn(async move {
                        if let Err(err) = run_nfqueue_carrier(
                            sock, generation, start_inst, owners, nfq_pol, tx, snap, nfq_rx,
                        )
                        .await
                        {
                            tracing::warn!(%err, "Lock-In Linux NFQUEUE carrier exited");
                        }
                    });
                    if let Err(err) =
                        apply_host_nfqueue_direct(lan_bypass, use_coexist, allow_mark, block_mark)
                    {
                        tracing::warn!(
                            %err,
                            "NFQUEUE nftables setup failed; falling back to TUN carrier"
                        );
                        self.nfq_policy.deactivate();
                        nfq_task.abort();
                        dns_task.abort();
                        let _ = run_cmd("nft", &["destroy", "table", "inet", NFT_TABLE]);
                        None
                    } else {
                        nfqueue_direct = true;
                        dns_guard_handle = Some(dns_task);
                        tracing::info!(
                            queue = DEFAULT_NFQUEUE_NUM,
                            coexist = use_coexist,
                            lan_bypass,
                            other_iface = %other_iface,
                            "Lock-In Linux kernel-native NFQUEUE + ct mark Direct data plane active"
                        );
                        Some(nfq_task)
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        %err,
                        "NFQUEUE unavailable on this kernel; falling back to TUN carrier"
                    );
                    None
                }
            }
        } else {
            None
        };

        let handle = if let Some(nfq_task) = nfq_attempt {
            nfq_task
        } else if dns_only {
            if let Err(err) = apply_host_dns_only(&coexist_ifaces, coexist_mode) {
                log_cleanup_error(teardown_host_routes(&shape, true, coexist_mode));
                let _ = submit_fact(
                    &NetFact {
                        kind: "capture_gone".to_owned(),
                        generation,
                        hop_revision: 0,
                        request_id: String::new(),
                    },
                    self.monotonic_ms(),
                    now_unix_ms(),
                );
                return Err(report_nft_setup("DNS-only nftables", &err));
            }
            let tbl = Arc::clone(&self.dns_table);
            let owners = Arc::clone(&shared_owners);
            tokio::spawn(async move {
                if let Err(err) = run_dns_sink_with_owners(
                    DEFAULT_DNS_SINK_PORT,
                    tbl,
                    Some(eval_cb),
                    Some(note_cb),
                    owners,
                    shutdown_rx,
                )
                .await
                {
                    tracing::warn!(%err, "Linux DNS sink exited");
                }
            })
        } else if use_coexist {
            // Try Layer-1 Full TUN Coexist first; if another VPN's kill-switch blocks lockin0
            // or a higher-priority rule clashes, automatically fall back to Protected DNS Guard.
            release_tun_device();
            let tun_result = Tun::open(TUN_NAME)
                .map_err(|e| io::Error::other(e.to_string()))
                .and_then(|tun| {
                    apply_host_coexist_tunnel(
                        &shape,
                        lan_bypass,
                        &coexist_ifaces,
                        direct,
                        family_block,
                    )?;
                    Ok(tun)
                });
            let killswitch_conflict = !other_iface.is_empty() && !probe_coexist_egress_ok();
            match tun_result {
                Err(err) => {
                    tracing::warn!(
                        %err,
                        other_iface = %other_iface,
                        "Coexist full tunnel did not come up"
                    );
                    teardown_host_routes(&shape, false, true)
                        .map_err(|clean| format!("failed to clean up Coexist tunnel: {clean}"))?;
                    if let Err(dns_err) = apply_host_dns_only(&coexist_ifaces, true) {
                        return Err(report_nft_setup("Coexist DNS Guard fallback", &dns_err));
                    }
                    coexist_fallback = true;
                    note = if other_iface.is_empty() {
                        format!(
                            "Coexist fell back to DNS Guard. The full tunnel did not come up: {err}"
                        )
                    } else {
                        format!(
                            "Coexist DNS Guard active ({other_iface}'s kill-switch blocked lockin0). DNS & DoH filtering stay enforced."
                        )
                    };
                    tracing::warn!(
                        other_iface = %other_iface,
                        "Lock-In Coexist fell back to Protected DNS Guard"
                    );
                    let tbl = Arc::clone(&self.dns_table);
                    let owners = Arc::clone(&shared_owners);
                    tokio::spawn(async move {
                        if let Err(err) = run_dns_sink_with_owners(
                            DEFAULT_DNS_SINK_PORT,
                            tbl,
                            Some(eval_cb),
                            Some(note_cb),
                            owners,
                            shutdown_rx,
                        )
                        .await
                        {
                            tracing::warn!(%err, "Linux Coexist DNS Guard exited");
                        }
                    })
                }
                Ok(tun) if !killswitch_conflict => {
                    // Run local DNS Guard alongside lockin0 so even if the other VPN clobbers
                    // /etc/resolv.conf, nftables port-53 NAT redirect still filters via netcore.
                    let tbl = Arc::clone(&self.dns_table);
                    let guard_rx = shutdown_rx.clone();
                    let guard_eval = Arc::clone(&eval_cb);
                    let guard_note = Arc::clone(&note_cb);
                    let guard_owners = Arc::clone(&shared_owners);
                    dns_guard_handle = Some(tokio::spawn(async move {
                        if let Err(err) = run_dns_sink_with_owners(
                            DEFAULT_DNS_SINK_PORT,
                            tbl,
                            Some(guard_eval),
                            Some(guard_note),
                            guard_owners,
                            guard_rx,
                        )
                        .await
                        {
                            tracing::warn!(%err, "Linux Coexist DNS Guard sidecar exited");
                        }
                    }));
                    tracing::info!(
                        tun = TUN_NAME,
                        mtu = tun_mtu,
                        other_iface = %other_iface,
                        "Lock-In Linux Layer-1 Coexist TUN active"
                    );
                    let tx = events_tx.clone();
                    let snap = snapshot_fn;
                    let start_inst = self.start_instant;
                    let owners = Arc::clone(&shared_owners);
                    tokio::spawn(async move {
                        if let Err(err) = run_ffi_tun_carrier(
                            tun,
                            generation,
                            direct,
                            start_inst,
                            owners,
                            tx,
                            snap,
                            shutdown_rx,
                        )
                        .await
                        {
                            tracing::warn!(%err, "Lock-In Linux Coexist TUN carrier exited");
                        }
                        let _ = net_forward_close(generation);
                    })
                }
                _ => {
                    // The tunnel opened, but the other VPN's kill-switch rejected
                    // Lock-In's marked packets. Drop it and keep DNS filtering.
                    teardown_host_routes(&shape, false, true)
                        .map_err(|err| format!("failed to clean up Coexist tunnel: {err}"))?;
                    if let Err(err) = apply_host_dns_only(&coexist_ifaces, true) {
                        return Err(report_nft_setup("Coexist DNS Guard fallback", &err));
                    }
                    coexist_fallback = true;
                    note = format!(
                        "Coexist DNS Guard active ({other_iface}'s kill-switch blocked lockin0). DNS & DoH filtering stay enforced."
                    );
                    tracing::warn!(
                        other_iface = %other_iface,
                        "Lock-In Coexist fell back to Protected DNS Guard"
                    );
                    let tbl = Arc::clone(&self.dns_table);
                    let owners = Arc::clone(&shared_owners);
                    tokio::spawn(async move {
                        if let Err(err) = run_dns_sink_with_owners(
                            DEFAULT_DNS_SINK_PORT,
                            tbl,
                            Some(eval_cb),
                            Some(note_cb),
                            owners,
                            shutdown_rx,
                        )
                        .await
                        {
                            tracing::warn!(%err, "Linux Coexist DNS Guard exited");
                        }
                    })
                }
            }
        } else {
            release_tun_device();
            let tun =
                Tun::open(TUN_NAME).map_err(|e| format!("failed to open /dev/net/tun: {e}"))?;
            if let Err(err) = apply_host_full_tunnel(&shape, lan_bypass, direct, family_block) {
                log_cleanup_error(teardown_host_routes(&shape, false, false));
                let _ = submit_fact(
                    &NetFact {
                        kind: "capture_gone".to_owned(),
                        generation,
                        hop_revision: 0,
                        request_id: String::new(),
                    },
                    self.monotonic_ms(),
                    now_unix_ms(),
                );
                return Err(format!("failed to apply full-tunnel Linux routing: {err}"));
            }
            tracing::info!(
                tun = TUN_NAME,
                v4 = %shape.v4_cidr,
                v6 = ?shape.v6_cidr,
                mtu = tun_mtu,
                lan_bypass,
                active_id = %active_id,
                "Lock-In Linux full-tunnel VPN active — all host traffic routed through lockin0"
            );
            let tx = events_tx.clone();
            let snap = snapshot_fn;
            let start_inst = self.start_instant;
            let owners = Arc::clone(&shared_owners);
            tokio::spawn(async move {
                if let Err(err) = run_ffi_tun_carrier(
                    tun,
                    generation,
                    direct,
                    start_inst,
                    owners,
                    tx,
                    snap,
                    shutdown_rx,
                )
                .await
                {
                    tracing::warn!(%err, "Lock-In Linux TUN carrier exited");
                }
                let _ = net_forward_close(generation);
            })
        };

        if !nfqueue_direct {
            let _ = submit_fact(
                &NetFact {
                    kind: "capture_up".to_owned(),
                    generation,
                    hop_revision: 0,
                    request_id: String::new(),
                },
                self.monotonic_ms(),
                now_unix_ms(),
            );
            let _ = net_apply_observed();
        }

        {
            let mut meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            meta.running = true;
            meta.coexist_fallback_dns_guard = coexist_fallback;
            meta.coexist_other_vpn_iface = other_iface;
            meta.note = note;
        }
        self.persist_meta(net_meta);
        if !dns_only && !coexist_fallback && !nfqueue_direct {
            allow_tun_through_host_firewall();
        }
        if !dns_only && !coexist_fallback {
            let configs = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .tunnel_configs
                .values()
                .cloned()
                .collect::<Vec<_>>();
            if nfqueue_direct {
                drop_all_tun_sockets(previous_cidr.as_deref(), configs.iter().map(String::as_str));
            } else {
                drop_stale_tun_sockets(
                    &shape.v4_cidr,
                    previous_cidr.as_deref(),
                    configs.iter().map(String::as_str),
                );
            }
        }

        *carrier = Some(RunningCarrier {
            generation,
            shutdown_tx,
            handle,
            dns_guard_handle,
            host_applied: true,
            dns_only,
            nfqueue_direct,
            coexist_mode: use_coexist,
            coexist_dns_guard_fallback: coexist_fallback,
            shape,
        });
        Ok(())
    }

    /// Stops the live carrier and cleanly tears down host routes, `nftables`, and `/etc/resolv.conf`.
    ///
    /// # Errors
    /// Returns an error when Lock-In's firewall table or resolver backup cannot be restored.
    pub fn stop(&self, net_meta: &Arc<Mutex<LinuxNetMeta>>, manual: bool) -> io::Result<()> {
        let mut carrier = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // These observations represent Android OS VPN controls. Linux's own
        // Device Protection is checked by IPC and the On-Demand watcher.
        // Leaving either observation unknown makes the coordinator refuse Stop.
        self.report_capture("always_on", AlwaysOnObservation::Off as u64);
        self.report_capture("lockdown", LockdownObservation::Off as u64);
        let step = submit_command(
            NetCommand {
                kind: "disable".to_owned(),
                tunnel_id: String::new(),
                target_request_id: String::new(),
                consent_granted: true,
            },
            self.monotonic_ms(),
            now_unix_ms(),
        )
        .map_err(io::Error::other)?;
        if !matches!(step.status.as_str(), "applied" | "pending" | "accepted") {
            return Err(io::Error::other(format!(
                "VPN stop was declined: {}",
                step.status
            )));
        }
        if manual {
            net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .manual_disconnect = true;
        }
        let coordinator_teardown = step.teardown_generation;
        let carrier_generation = carrier.as_ref().map(|live| live.generation);
        let result = self.stop_inner(&mut carrier);
        if coordinator_teardown != 0 && Some(coordinator_teardown) != carrier_generation {
            // Setup may have failed before installing a carrier.
            self.report_capture("teardown_finished", coordinator_teardown);
            let _ = net_apply_observed();
        }
        let note = result
            .as_ref()
            .err()
            .map_or_else(String::new, |err| format!("VPN cleanup failed: {err}"));
        self.record_stopped(net_meta, note);
        result
    }

    fn record_stopped(&self, net_meta: &Arc<Mutex<LinuxNetMeta>>, note: String) {
        {
            let mut meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            meta.running = false;
            meta.coexist_fallback_dns_guard = false;
            meta.note = note;
        }
        self.persist_meta(net_meta);
    }

    /// Reconfigures the carrier if it is currently running (e.g., after switching tunnel/mode/LAN bypass).
    pub fn reconfigure_if_running(
        &self,
        net_meta: &Arc<Mutex<LinuxNetMeta>>,
        events_tx: &broadcast::Sender<WatchEventsResponse>,
        snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    ) {
        let mut carrier = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_running = net_meta
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .running;
        if is_running {
            if let Err(err) = self.start_locked(&mut carrier, net_meta, events_tx, snapshot_fn) {
                tracing::warn!(%err, "failed to reconfigure running Linux VPN");
            }
        } else {
            self.persist_meta(net_meta);
        }
    }

    /// Periodic anti-clobber & Coexist reconciler called from `lockind`'s 2-second loop.
    ///
    /// Detects competing third-party VPN interfaces coming up or going down, re-applies
    /// `inet lockin_net` if another VPN flushed `nftables`, re-asserts Lock-In's Layer-1
    /// `ip rule` priority, and triggers automatic DNS Guard fallback or recovery.
    pub fn reconcile_coexist(
        &self,
        net_meta: &Arc<Mutex<LinuxNetMeta>>,
        events_tx: &broadcast::Sender<WatchEventsResponse>,
        snapshot_fn: &Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    ) {
        if !self.production {
            return;
        }
        // Hold the same lock as Stop from checking liveness through applying host changes.
        let mut carrier = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (running, dns_only, coexist_mode, prev_iface, prev_fallback) = {
            let meta = net_meta
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                meta.running,
                meta.dns_only,
                meta.coexist_mode,
                meta.coexist_other_vpn_iface.clone(),
                meta.coexist_fallback_dns_guard,
            )
        };
        let live_iface = primary_other_vpn_iface();
        if live_iface != prev_iface {
            {
                let mut meta = net_meta
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                meta.coexist_other_vpn_iface = live_iface.clone();
            }
            if running && coexist_mode {
                let _ =
                    self.start_locked(&mut carrier, net_meta, events_tx, Arc::clone(snapshot_fn));
            }
            let _ = events_tx.send(WatchEventsResponse {
                event: Some(watch_events_response::Event::NetState(snapshot_fn())),
            });
            return;
        }
        if !running {
            return;
        }
        // Tailscale rebuilds INPUT and would again drop redirected replies whose
        // source is a Tailscale address on loopback. Put the narrow accept back.
        let nfqueue_direct = carrier.as_ref().is_some_and(|live| live.nfqueue_direct);
        if dns_only || coexist_mode || nfqueue_direct {
            reassert_redirected_tailscale_dns_replies();
        }
        // Anti-clobber check: if another VPN app flushed nftables, restore `inet lockin_net`.
        let nft_missing = Command::new("nft")
            .args(["list", "table", "inet", NFT_TABLE])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| !s.success());
        if nft_missing {
            tracing::warn!(
                "inet lockin_net missing (clobbered externally) — re-applying VPN rules"
            );
            let _ = self.start_locked(&mut carrier, net_meta, events_tx, Arc::clone(snapshot_fn));
            let _ = events_tx.send(WatchEventsResponse {
                event: Some(watch_events_response::Event::NetState(snapshot_fn())),
            });
            return;
        }
        if !coexist_mode || nfqueue_direct {
            return;
        }
        // Check if another VPN inserted a higher-precedence ip rule ahead of Layer-1 Coexist,
        // or if a kill-switch conflict appeared/cleared.
        if !prev_fallback {
            let rule_clobbered = Command::new("ip")
                .args(["rule", "show"])
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .is_some_and(|o| {
                    competing_rule_ahead_of(
                        &String::from_utf8_lossy(&o.stdout),
                        COEXIST_RULE_PRIORITY_TUNNEL,
                    )
                });
            let egress_blocked = !live_iface.is_empty() && !probe_coexist_egress_ok();
            if rule_clobbered || egress_blocked {
                tracing::warn!(
                    rule_clobbered,
                    egress_blocked,
                    other_iface = %live_iface,
                    "Coexist conflict detected — re-evaluating / falling back to DNS Guard"
                );
                let _ =
                    self.start_locked(&mut carrier, net_meta, events_tx, Arc::clone(snapshot_fn));
                let _ = events_tx.send(WatchEventsResponse {
                    event: Some(watch_events_response::Event::NetState(snapshot_fn())),
                });
            }
        } else if other_vpn_left(&prev_iface, &live_iface) {
            // A named other VPN left. Both names empty means the tunnel itself
            // failed; retrying that every few seconds keeps lockin0 busy.
            tracing::info!(
                "Competing VPN disconnected — recovering Coexist back to full Layer-1 TUN"
            );
            let _ = self.start_locked(&mut carrier, net_meta, events_tx, Arc::clone(snapshot_fn));
            let _ = events_tx.send(WatchEventsResponse {
                event: Some(watch_events_response::Event::NetState(snapshot_fn())),
            });
        }
    }

    /// Guaranteed teardown invoked on `lockind` shutdown (`SIGTERM`/`SIGINT`).
    pub fn shutdown_teardown(&self) {
        let mut carrier = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        log_cleanup_error(self.stop_inner(&mut carrier));
    }

    fn stop_inner(&self, carrier: &mut Option<RunningCarrier>) -> io::Result<()> {
        self.nfq_policy.deactivate();
        let Some(carrier) = carrier.take() else {
            return if self.production {
                // Retry a failed teardown, or recover the resolver after an unclean daemon exit.
                cleanup_host_dns_and_firewall()
            } else {
                Ok(())
            };
        };
        let _ = carrier.shutdown_tx.send(true);
        carrier.handle.abort();
        if let Some(guard_handle) = carrier.dns_guard_handle {
            guard_handle.abort();
        }
        let _ = net_forward_close(carrier.generation);
        let result = if carrier.host_applied {
            let result = teardown_host_routes(
                &carrier.shape,
                carrier.dns_only || carrier.coexist_dns_guard_fallback || carrier.nfqueue_direct,
                carrier.coexist_mode,
            );
            if result.is_ok() {
                tracing::info!("Lock-In Linux VPN stopped and host routing restored");
            }
            result
        } else {
            Ok(())
        };
        self.report_capture("teardown_finished", carrier.generation);
        let _ = net_apply_observed();
        result
    }
}

fn is_openvpn_config(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("dev tun")
        || lower.contains("remote ")
        || lower.contains("<tls-crypt")
        || lower.contains("<tls-auth")
}

fn effective_tun_mtu(shape_mtu: u32, direct: bool) -> u32 {
    if direct { DIRECT_TUN_MTU } else { shape_mtu }
}

fn apply_host_full_tunnel(
    shape: &TunShape,
    lan_bypass: bool,
    direct: bool,
    block: FamilyBlock,
) -> io::Result<()> {
    let mtu = effective_tun_mtu(shape.mtu, direct);
    run_cmd(
        "ip",
        &[
            "link",
            "set",
            "dev",
            TUN_NAME,
            "mtu",
            &mtu.to_string(),
            "up",
        ],
    )?;
    let _ = run_cmd("ip", &["addr", "flush", "dev", TUN_NAME, "scope", "global"]);
    run_cmd("ip", &["addr", "replace", &shape.v4_cidr, "dev", TUN_NAME])?;
    if let Some(ref v6) = shape.v6_cidr {
        run_cmd("ip", &["-6", "addr", "replace", v6, "dev", TUN_NAME])?;
    }
    // Allow asymmetric/marked return paths on lockin0 without rp_filter drops.
    let _ = fs::write(
        format!("/proc/sys/net/ipv4/conf/{TUN_NAME}/rp_filter"),
        "2\n",
    );
    let _ = fs::write("/proc/sys/net/ipv4/conf/all/src_valid_mark", "1\n");

    let table = ROUTE_TABLE.to_string();
    let mark = format!("{FWMARK:#x}");
    run_cmd(
        "ip",
        &[
            "route", "replace", "default", "dev", TUN_NAME, "table", &table,
        ],
    )?;
    // Clean any stale rules first so repeated starts stay idempotent.
    let _ = run_cmd(
        "ip",
        &[
            "rule",
            "del",
            "lookup",
            "main",
            "suppress_prefixlength",
            "0",
            "priority",
            &RULE_PRIORITY_LAN_BYPASS.to_string(),
        ],
    );
    let _ = run_cmd(
        "ip",
        &[
            "rule",
            "del",
            "not",
            "fwmark",
            &mark,
            "lookup",
            &table,
            "priority",
            &RULE_PRIORITY_TUNNEL.to_string(),
        ],
    );
    if lan_bypass {
        run_cmd(
            "ip",
            &[
                "rule",
                "add",
                "lookup",
                "main",
                "suppress_prefixlength",
                "0",
                "priority",
                &RULE_PRIORITY_LAN_BYPASS.to_string(),
            ],
        )?;
    }
    // Tailscale's own rule is 5270, which is before this capture. Installing
    // the same bypass here keeps tailnet routes on table 52 if that rule is
    // missing. An exit node's default stays out of this set.
    install_tailscale_bypass(RULE_PRIORITY_LAN_BYPASS + 1)?;
    // After bare `lookup 52` (base + 1) and before capture at 6000.
    install_lan_lookup_main(RULE_PRIORITY_LAN_BYPASS + 1)?;
    if block != FamilyBlock::V4 {
        install_capture(false, RULE_PRIORITY_TUNNEL, &mark, &table, direct)?;
    }

    if shape.v6_cidr.is_some() && block != FamilyBlock::V6 {
        run_cmd(
            "ip",
            &[
                "-6", "route", "replace", "default", "dev", TUN_NAME, "table", &table,
            ],
        )?;
        install_capture(true, RULE_PRIORITY_TUNNEL, &mark, &table, direct)?;
    }
    apply_family_block(block, &mark)?;

    let nft_spec = HardenedNetSpec {
        base: NetSpec {
            tun_name: TUN_NAME.to_owned(),
            require_vpn: true,
        },
        block_doh_dot: true,
        block_ipv6_leak: block == FamilyBlock::V6,
        dns_sink_port: None,
        unmanaged_browser_cgroups: Vec::new(),
        ..Default::default()
    };
    let doc = hardened_document(&nft_spec).map_err(|e| io::Error::other(e.to_string()))?;
    // Delete existing table first so nft atomic load always replaces cleanly.
    let _ = run_cmd("nft", &["delete", "table", "inet", NFT_TABLE]);
    run_cmd_stdin("nft", &["-f", "-"], &doc)?;

    // Configure DNS: prefer resolvectl when systemd-resolved is active; otherwise manage /etc/resolv.conf.
    let resolved_ok = run_cmd("resolvectl", &["dns", TUN_NAME, &shape.dns_addr]).is_ok()
        && run_cmd("resolvectl", &["domain", TUN_NAME, "~."]).is_ok();
    if !resolved_ok {
        install_host_resolv_fallback(&shape.dns_addr)?;
    }
    Ok(())
}

/// Applies Layer-1 Coexist TUN routing (`lockin0` at priority 4000, skipping external VPN marks
/// so third-party VPN encrypted outer packets never loop, while Lock-In's `0x4c49`-marked forwarder
/// sockets pass allowed traffic straight into the other VPN's routing table).
fn apply_host_coexist_tunnel(
    shape: &TunShape,
    lan_bypass: bool,
    coexist_ifaces: &[String],
    direct: bool,
    block: FamilyBlock,
) -> io::Result<()> {
    let mtu = effective_tun_mtu(shape.mtu, direct);
    run_cmd(
        "ip",
        &[
            "link",
            "set",
            "dev",
            TUN_NAME,
            "mtu",
            &mtu.to_string(),
            "up",
        ],
    )?;
    let _ = run_cmd("ip", &["addr", "flush", "dev", TUN_NAME, "scope", "global"]);
    run_cmd("ip", &["addr", "replace", &shape.v4_cidr, "dev", TUN_NAME])?;
    let _ = fs::write(
        format!("/proc/sys/net/ipv4/conf/{TUN_NAME}/rp_filter"),
        "2\n",
    );
    let _ = fs::write("/proc/sys/net/ipv4/conf/all/src_valid_mark", "1\n");

    let table = ROUTE_TABLE.to_string();
    let mark = format!("{FWMARK:#x}");
    run_cmd(
        "ip",
        &[
            "route", "replace", "default", "dev", TUN_NAME, "table", &table,
        ],
    )?;
    cleanup_coexist_rules(&table, &mark);

    // 1. LAN & Tailscale overlay bypass ahead of Layer-1 Coexist capture.
    if lan_bypass {
        run_cmd(
            "ip",
            &[
                "rule",
                "add",
                "lookup",
                "main",
                "suppress_prefixlength",
                "0",
                "priority",
                &COEXIST_RULE_PRIORITY_BYPASS.to_string(),
            ],
        )?;
    }
    // Peer addresses live in table 52. `lookup main` sends them to the wifi
    // router, which cannot reach the tailnet, so media servers never answer.
    install_tailscale_bypass(COEXIST_RULE_PRIORITY_BYPASS + 1)?;
    // After bare `lookup 52` (base + 1) and before capture at 4000.
    install_lan_lookup_main(COEXIST_RULE_PRIORITY_BYPASS + 1)?;

    // 2. Skip third-party VPN daemons' own encrypted transport sockets (by fwmark) so they never loop.
    for (idx, &(val, mask)) in EXTERNAL_VPN_MARKS.iter().enumerate() {
        let prio = COEXIST_RULE_PRIORITY_VPN_MARKS + u32::try_from(idx).unwrap_or(0);
        let mark_arg = if mask == u32::MAX {
            format!("{val:#x}")
        } else {
            format!("{val:#x}/{mask:#x}")
        };
        let _ = run_cmd(
            "ip",
            &[
                "rule",
                "add",
                "fwmark",
                &mark_arg,
                "lookup",
                "main",
                "priority",
                &prio.to_string(),
            ],
        );
    }

    // 3. Layer-1 Coexist capture rule ahead of default/wg-quick rules.
    // An IPv6-only upstream does not capture IPv4; that family is turned off below.
    if block != FamilyBlock::V4 {
        install_capture(false, COEXIST_RULE_PRIORITY_TUNNEL, &mark, &table, direct)?;
    }
    if block != FamilyBlock::V6
        && let Some(ref v6) = shape.v6_cidr
    {
        run_cmd("ip", &["-6", "addr", "replace", v6, "dev", TUN_NAME])?;
        run_cmd(
            "ip",
            &[
                "-6", "route", "replace", "default", "dev", TUN_NAME, "table", &table,
            ],
        )?;
        install_capture(true, COEXIST_RULE_PRIORITY_TUNNEL, &mark, &table, direct)?;
    }
    apply_family_block(block, &mark)?;

    let nft_spec = HardenedNetSpec {
        base: NetSpec {
            tun_name: TUN_NAME.to_owned(),
            require_vpn: false,
        },
        block_doh_dot: true,
        block_ipv6_leak: block == FamilyBlock::V6,
        dns_sink_port: Some(DEFAULT_DNS_SINK_PORT),
        unmanaged_browser_cgroups: Vec::new(),
        coexist_mode: true,
        coexist_vpn_ifaces: coexist_ifaces.to_vec(),
        coexist_vpn_marks: EXTERNAL_VPN_MARKS.to_vec(),
        ..Default::default()
    };
    let doc = hardened_document(&nft_spec).map_err(|e| io::Error::other(e.to_string()))?;
    let _ = run_cmd("nft", &["delete", "table", "inet", NFT_TABLE]);
    run_cmd_stdin("nft", &["-f", "-"], &doc)?;
    allow_redirected_tailscale_dns_replies();
    Ok(())
}

/// Applies kernel-native `NFQUEUE` + `ct mark` nftables filtering for Local-Direct / Coexist.
///
/// No `lockin0` TUN device or `ip rule` table is created: DNS is redirected via `output_nat`
/// into `dns_sink`, DoH/DoT are dropped in `output`, and TCP/UDP flows enter `NFQUEUE` until
/// judged, after which `ct mark @allow_gen` / `@block_gen` handles every remaining packet in-kernel.
fn apply_host_nfqueue_direct(
    lan_bypass: bool,
    coexist_mode: bool,
    allow_mark: u32,
    block_mark: u32,
) -> io::Result<()> {
    let nft_spec = HardenedNetSpec {
        base: NetSpec {
            tun_name: TUN_NAME.to_owned(),
            require_vpn: false,
        },
        block_doh_dot: true,
        block_ipv6_leak: true,
        dns_sink_port: Some(DEFAULT_DNS_SINK_PORT),
        unmanaged_browser_cgroups: Vec::new(),
        coexist_mode,
        coexist_vpn_ifaces: Vec::new(),
        coexist_vpn_marks: if coexist_mode {
            EXTERNAL_VPN_MARKS.to_vec()
        } else {
            Vec::new()
        },
        nfqueue: Some(NfqueueSpec {
            queue_num: DEFAULT_NFQUEUE_NUM,
            allow_mark,
            block_mark,
            lan_bypass,
        }),
    };
    let doc = hardened_document(&nft_spec).map_err(|e| io::Error::other(e.to_string()))?;
    let _ = run_cmd("nft", &["delete", "table", "inet", NFT_TABLE]);
    run_cmd_stdin("nft", &["-f", "-"], &doc)?;
    allow_redirected_tailscale_dns_replies();
    Ok(())
}

fn apply_host_dns_only(coexist_ifaces: &[String], coexist_mode: bool) -> io::Result<()> {
    let nft_spec = HardenedNetSpec {
        base: NetSpec {
            tun_name: TUN_NAME.to_owned(),
            require_vpn: false,
        },
        block_doh_dot: true,
        block_ipv6_leak: false,
        dns_sink_port: Some(DEFAULT_DNS_SINK_PORT),
        unmanaged_browser_cgroups: Vec::new(),
        coexist_mode,
        coexist_vpn_ifaces: coexist_ifaces.to_vec(),
        coexist_vpn_marks: if coexist_mode {
            EXTERNAL_VPN_MARKS.to_vec()
        } else {
            Vec::new()
        },
        ..Default::default()
    };
    let doc = hardened_document(&nft_spec).map_err(|e| io::Error::other(e.to_string()))?;
    let _ = run_cmd("nft", &["delete", "table", "inet", NFT_TABLE]);
    run_cmd_stdin("nft", &["-f", "-"], &doc)?;
    allow_redirected_tailscale_dns_replies();
    Ok(())
}

/// Families a WireGuard upstream will carry. AllowedIPs decides. An address is
/// the fallback only when the config has no AllowedIPs line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RoutedFamilies {
    v4: bool,
    v6: bool,
}

/// Which family to turn off. `None` leaves both up: no upstream, both families,
/// or a config that does not say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FamilyBlock {
    None,
    /// IPv4-only upstream. Internet IPv6 is unreachable.
    V6,
    /// IPv6-only upstream, and the tun has an IPv6 address. Internet IPv4 is unreachable.
    V4,
}

fn wg_routed_families(text: &str) -> Option<RoutedFamilies> {
    if !text.contains("[Interface]") {
        return None;
    }
    let mut addr_v4 = false;
    let mut addr_v6 = false;
    let mut allow_v4 = false;
    let mut allow_v6 = false;
    let mut saw_allowed = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        if key.eq_ignore_ascii_case("Address") {
            for entry in val.split(',') {
                note_family(entry, &mut addr_v4, &mut addr_v6);
            }
        } else if key.eq_ignore_ascii_case("AllowedIPs") {
            saw_allowed = true;
            for entry in val.split(',') {
                note_family(entry, &mut allow_v4, &mut allow_v6);
            }
        }
    }
    if !addr_v4 && !addr_v6 && !saw_allowed {
        return None;
    }
    let (v4, v6) = if saw_allowed {
        (allow_v4, allow_v6)
    } else {
        (addr_v4, addr_v6)
    };
    Some(RoutedFamilies { v4, v6 })
}

fn note_family(entry: &str, v4: &mut bool, v6: &mut bool) {
    let token = entry.trim().split('/').next().unwrap_or("").trim();
    let token = token.trim_matches(['[', ']']);
    match token.parse::<IpAddr>() {
        Ok(IpAddr::V4(_)) => *v4 = true,
        Ok(IpAddr::V6(_)) => *v6 = true,
        Err(_) => {}
    }
}

/// `direct` (no upstream) and any TUN without an IPv6 address turn internet
/// IPv6 off so it cannot bypass `lockin0`. Dual-stack WireGuard keeps both
/// families up; IPv6-only WireGuard with a v6 TUN address turns IPv4 off.
fn family_block(config: Option<&str>, direct: bool, has_v6_addr: bool) -> FamilyBlock {
    if direct || !has_v6_addr {
        return FamilyBlock::V6;
    }
    match config.and_then(wg_routed_families) {
        Some(RoutedFamilies {
            v4: true,
            v6: false,
        }) => FamilyBlock::V6,
        Some(RoutedFamilies {
            v4: false,
            v6: true,
        }) => FamilyBlock::V4,
        _ => FamilyBlock::None,
    }
}

fn apply_family_block(block: FamilyBlock, mark: &str) -> io::Result<()> {
    clear_family_block();
    let v6 = match block {
        FamilyBlock::None => return Ok(()),
        FamilyBlock::V6 => true,
        FamilyBlock::V4 => false,
    };
    let mark_prio = FAMILY_OFF_MARK.to_string();
    let local_prio = FAMILY_OFF_LOCAL.to_string();
    let dead_prio = FAMILY_OFF_DEAD.to_string();
    ip_rule(
        v6,
        "add",
        &["fwmark", mark, "lookup", "main", "priority", &mark_prio],
    )?;
    ip_rule(
        v6,
        "add",
        &[
            "lookup",
            "main",
            "suppress_prefixlength",
            "0",
            "priority",
            &local_prio,
        ],
    )?;
    ip_rule(v6, "add", &["unreachable", "priority", &dead_prio])
}

fn clear_family_block() {
    for v6 in [false, true] {
        let mark = format!("{FWMARK:#x}");
        let mark_prio = FAMILY_OFF_MARK.to_string();
        let local_prio = FAMILY_OFF_LOCAL.to_string();
        let dead_prio = FAMILY_OFF_DEAD.to_string();
        let _ = ip_rule(
            v6,
            "del",
            &["fwmark", &mark, "lookup", "main", "priority", &mark_prio],
        );
        let _ = ip_rule(
            v6,
            "del",
            &[
                "lookup",
                "main",
                "suppress_prefixlength",
                "0",
                "priority",
                &local_prio,
            ],
        );
        let _ = ip_rule(v6, "del", &["unreachable", "priority", &dead_prio]);
    }
}

/// With an upstream, every protocol enters the tun and is sealed.
/// With no upstream, only TCP and UDP enter it. Ping and everything else
/// keep the normal route, because the local relay only carries TCP and UDP.
///
/// `ip rule` `not` inverts the whole selector. `ipproto udp not fwmark`
/// matches every packet that is not marked UDP, so the TCP rule captures
/// marked DNS and the UDP rule captures marked TCP. Marked sockets take
/// the main table on their own rules, ahead of the capture.
fn install_capture(
    v6: bool,
    priority: u32,
    mark: &str,
    table: &str,
    direct: bool,
) -> io::Result<()> {
    delete_capture(v6, priority, mark, table);
    if direct {
        for (offset, proto) in [(0_u32, "6"), (1, "17")] {
            let bypass = (priority.saturating_sub(2) + offset).to_string();
            ip_rule(
                v6,
                "add",
                &[
                    "ipproto", proto, "fwmark", mark, "lookup", "main", "priority", &bypass,
                ],
            )?;
            let capture = (priority + offset).to_string();
            ip_rule(
                v6,
                "add",
                &["ipproto", proto, "lookup", table, "priority", &capture],
            )?;
        }
        Ok(())
    } else {
        let priority = priority.to_string();
        ip_rule(
            v6,
            "add",
            &[
                "not", "fwmark", mark, "lookup", table, "priority", &priority,
            ],
        )
    }
}

fn delete_capture(v6: bool, priority: u32, mark: &str, table: &str) {
    let catch_all = priority.to_string();
    let _ = ip_rule(
        v6,
        "del",
        &[
            "not", "fwmark", mark, "lookup", table, "priority", &catch_all,
        ],
    );
    for (offset, proto) in [(0_u32, "6"), (1, "17")] {
        let bypass = (priority.saturating_sub(2) + offset).to_string();
        let capture = (priority + offset).to_string();
        let _ = ip_rule(
            v6,
            "del",
            &[
                "ipproto", proto, "fwmark", mark, "lookup", "main", "priority", &bypass,
            ],
        );
        let _ = ip_rule(
            v6,
            "del",
            &[
                "ipproto", proto, "not", "fwmark", mark, "lookup", table, "priority", &capture,
            ],
        );
        let _ = ip_rule(
            v6,
            "del",
            &["ipproto", proto, "lookup", table, "priority", &capture],
        );
    }
}

fn ip_rule(v6: bool, action: &str, extra: &[&str]) -> io::Result<()> {
    let mut args = Vec::with_capacity(extra.len() + 2);
    if v6 {
        args.push("-6");
    }
    args.push("rule");
    args.push(action);
    args.extend_from_slice(extra);
    run_cmd("ip", &args)
}

/// Sends tailnet destinations to Tailscale's table before tunnel capture.
///
/// # Errors
///
/// Returns the `ip rule` error when a rule cannot be added. Missing rules
/// during the delete that runs first are ignored.
fn install_tailscale_bypass(base: u32) -> io::Result<()> {
    delete_tailscale_bypass(base);
    let exit_node = tailscale_exit_node_active();
    for rule in lockin_netlinux::coexist::tailscale_bypass_rules(base, exit_node) {
        run_tailscale_rule("add", rule)?;
    }
    Ok(())
}

fn delete_tailscale_bypass(base: u32) {
    let _ = run_tailscale_rule(
        "del",
        lockin_netlinux::coexist::legacy_cgnat_main_rule(base),
    );
    for rule in lockin_netlinux::coexist::tailscale_bypass_rules(base, false) {
        let _ = run_tailscale_rule("del", rule);
    }
}

fn run_tailscale_rule(
    action: &str,
    rule: lockin_netlinux::coexist::TailscaleRule,
) -> io::Result<()> {
    let priority = rule.priority.to_string();
    let mut args = Vec::with_capacity(8);
    if let Some(prefix) = rule.to_prefix {
        args.push("to");
        args.push(prefix);
    }
    args.push("lookup");
    args.push(rule.table);
    args.push("priority");
    args.push(&priority);
    ip_rule(rule.v6, action, &args)
}

/// RFC1918 and link-local go to `main` after Tailscale's bare `lookup 52`.
///
/// A destination that exists in table 52, including an advertised remote LAN,
/// is taken there. The same prefix with no table-52 route falls through to
/// `main` and never enters `lockin0`. `100.64.0.0/10` and `fd7a:115c:a1e0::/48`
/// are not in this set.
///
/// # Errors
///
/// Returns the `ip rule` error when a rule cannot be added. Deletes of rules
/// that are already gone are ignored.
fn install_lan_lookup_main(tailscale_base: u32) -> io::Result<()> {
    delete_installed_lan_rules();
    let priority = lockin_netlinux::coexist::lan_lookup_main_priority(tailscale_base);
    for rule in lockin_netlinux::coexist::lan_lookup_main_rules(priority) {
        run_lan_rule("add", rule)?;
    }
    Ok(())
}

fn delete_installed_lan_rules() {
    delete_lan_lookup_main(COEXIST_RULE_PRIORITY_BYPASS + 1);
    delete_lan_lookup_main(RULE_PRIORITY_LAN_BYPASS + 1);
}

fn delete_lan_lookup_main(tailscale_base: u32) {
    let priority = lockin_netlinux::coexist::lan_lookup_main_priority(tailscale_base);
    for rule in lockin_netlinux::coexist::lan_lookup_main_rules(priority) {
        let _ = run_lan_rule("del", rule);
    }
}

fn run_lan_rule(action: &str, rule: lockin_netlinux::coexist::LanLookupRule) -> io::Result<()> {
    let priority = rule.priority.to_string();
    ip_rule(
        rule.v6,
        action,
        &[
            "to",
            rule.to_prefix,
            "lookup",
            "main",
            "priority",
            &priority,
        ],
    )
}

fn cleanup_coexist_rules(table: &str, mark: &str) {
    delete_capture(false, COEXIST_RULE_PRIORITY_TUNNEL, mark, table);
    delete_capture(true, COEXIST_RULE_PRIORITY_TUNNEL, mark, table);
    let _ = run_cmd(
        "ip",
        &[
            "-6", "route", "del", "default", "dev", TUN_NAME, "table", table,
        ],
    );
    let _ = run_cmd(
        "ip",
        &[
            "rule",
            "del",
            "lookup",
            "main",
            "suppress_prefixlength",
            "0",
            "priority",
            &COEXIST_RULE_PRIORITY_BYPASS.to_string(),
        ],
    );
    delete_tailscale_bypass(COEXIST_RULE_PRIORITY_BYPASS + 1);
    delete_installed_lan_rules();
    for (idx, &(val, mask)) in EXTERNAL_VPN_MARKS.iter().enumerate() {
        let prio = COEXIST_RULE_PRIORITY_VPN_MARKS + u32::try_from(idx).unwrap_or(0);
        let mark_arg = if mask == u32::MAX {
            format!("{val:#x}")
        } else {
            format!("{val:#x}/{mask:#x}")
        };
        let _ = run_cmd(
            "ip",
            &[
                "rule",
                "del",
                "fwmark",
                &mark_arg,
                "lookup",
                "main",
                "priority",
                &prio.to_string(),
            ],
        );
    }
}

/// Non-blocking probe checking whether a `SO_MARK = 0x4c49` socket can send UDP egress
/// (not rejected with `EPERM` by a competing third-party VPN's nftables kill-switch).
fn probe_coexist_egress_ok() -> bool {
    let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") else {
        return false;
    };
    if set_fwmark(sock.as_raw_fd()).is_err() {
        return false;
    }
    // Attempting a zero-byte send to a documentation IPv4 address tests local netfilter/routing
    // policy immediately without relying on remote reachability: an nftables kill-switch drop/reject
    // surfaces as `PermissionDenied` (`EPERM`).
    match sock.send_to(&[], "1.1.1.1:53") {
        Ok(_) => true,
        Err(err) => err.kind() != io::ErrorKind::PermissionDenied,
    }
}

fn netcore_dns_eval() -> DnsEvalCallback {
    Arc::new(|uid, app_id, query| {
        let reply = lockin_ffi::net::net_eval_dns_query(
            uid,
            app_id.to_owned(),
            query.to_vec(),
            now_unix_ms(),
        )
        .ok()?;
        (!reply.is_empty()).then_some(reply)
    })
}

/// Feeds an allowed sink answer into the session before the app connects to it.
fn dns_note_answer() -> DnsNoteCallback {
    Arc::new(|answer| {
        lockin_ffi::net::net_note_dns_answer(answer.to_vec(), now_unix_ms())
            .unwrap_or_else(|_| answer.to_vec())
    })
}

fn log_cleanup_error(result: io::Result<()>) {
    if let Err(err) = result {
        tracing::warn!(%err, "Lock-In VPN cleanup failed");
    }
}

fn cleanup_host_dns_and_firewall() -> io::Result<()> {
    clear_family_block();
    revoke_redirected_tailscale_dns_replies();
    let firewall = run_cmd("nft", &["destroy", "table", "inet", NFT_TABLE]);
    let resolver = restore_host_resolv_fallback();
    firewall.and(resolver)
}

fn teardown_host_routes(shape: &TunShape, dns_only: bool, coexist_mode: bool) -> io::Result<()> {
    delete_tailscale_bypass(COEXIST_RULE_PRIORITY_BYPASS + 1);
    delete_tailscale_bypass(RULE_PRIORITY_LAN_BYPASS + 1);
    delete_installed_lan_rules();
    let table = ROUTE_TABLE.to_string();
    let mark = format!("{FWMARK:#x}");
    revoke_tun_host_firewall();
    let result = cleanup_host_dns_and_firewall();
    delete_capture(false, COEXIST_RULE_PRIORITY_TUNNEL, &mark, &table);
    delete_capture(true, COEXIST_RULE_PRIORITY_TUNNEL, &mark, &table);
    delete_capture(false, RULE_PRIORITY_TUNNEL, &mark, &table);
    delete_capture(true, RULE_PRIORITY_TUNNEL, &mark, &table);
    if coexist_mode {
        cleanup_coexist_rules(&table, &mark);
    }
    if !dns_only {
        let _ = run_cmd("resolvectl", &["revert", TUN_NAME]);
        let _ = run_cmd(
            "ip",
            &[
                "rule",
                "del",
                "not",
                "fwmark",
                &mark,
                "lookup",
                &table,
                "priority",
                &RULE_PRIORITY_TUNNEL.to_string(),
            ],
        );
        let _ = run_cmd(
            "ip",
            &[
                "rule",
                "del",
                "lookup",
                "main",
                "suppress_prefixlength",
                "0",
                "priority",
                &RULE_PRIORITY_LAN_BYPASS.to_string(),
            ],
        );
        let _ = run_cmd(
            "ip",
            &["route", "del", "default", "dev", TUN_NAME, "table", &table],
        );
        if shape.v6_cidr.is_some() {
            let _ = run_cmd(
                "ip",
                &[
                    "-6",
                    "rule",
                    "del",
                    "not",
                    "fwmark",
                    &mark,
                    "lookup",
                    &table,
                    "priority",
                    &RULE_PRIORITY_TUNNEL.to_string(),
                ],
            );
            let _ = run_cmd(
                "ip",
                &[
                    "-6", "route", "del", "default", "dev", TUN_NAME, "table", &table,
                ],
            );
        }
        let _ = run_cmd("ip", &["link", "set", "dev", TUN_NAME, "down"]);
    }
    // A previous carrier can still hold the tun fd after its task is cancelled.
    // Deleting the name lets the next open succeed instead of failing with "busy".
    release_tun_device();
    result
}

/// True when a named other VPN was present and is now gone.
fn other_vpn_left(prev_iface: &str, live_iface: &str) -> bool {
    !prev_iface.is_empty() && live_iface.is_empty()
}

fn release_tun_device() {
    let _ = run_cmd("ip", &["link", "del", "dev", TUN_NAME]);
}

/// Host part of a TUN CIDR, when it is an IPv4 address.
fn tun_ipv4_host(cidr: &str) -> Option<String> {
    let host = cidr.split('/').next()?.trim();
    host.parse::<std::net::Ipv4Addr>().ok()?;
    Some(host.to_owned())
}

/// Addresses that can still own sockets after the TUN moves to `current_cidr`.
fn stale_tun_hosts<'a>(
    current_cidr: &str,
    previous_cidr: Option<&str>,
    configs: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let Some(current) = tun_ipv4_host(current_cidr) else {
        return Vec::new();
    };
    let mut hosts = Vec::new();
    let mut push = |cidr: &str| {
        if let Some(host) = tun_ipv4_host(cidr)
            && host != current
            && !hosts.iter().any(|seen| seen == &host)
        {
            hosts.push(host);
        }
    };
    push(TUN_ADDR);
    if let Some(previous) = previous_cidr {
        push(previous);
    }
    for config in configs {
        push(&parse_tun_shape(Some(config)).v4_cidr);
    }
    hosts
}

/// Close sockets still sourced from a tunnel address that is no longer on `lockin0`.
/// Those connections stay established and stop moving after Direct and Surfshark swap addresses.
fn drop_stale_tun_sockets<'a>(
    current_cidr: &str,
    previous_cidr: Option<&str>,
    configs: impl IntoIterator<Item = &'a str>,
) {
    for host in stale_tun_hosts(current_cidr, previous_cidr, configs) {
        let _ = run_cmd("ss", &["-K", "src", &host]);
        let _ = run_cmd("ss", &["-K", "-u", "src", &host]);
    }
}

/// Closes sockets bound to any previous TUN address when transitioning to `NFQUEUE` Direct mode
/// (where `lockin0` is no longer present).
fn drop_all_tun_sockets<'a>(
    previous_cidr: Option<&str>,
    configs: impl IntoIterator<Item = &'a str>,
) {
    let mut hosts = Vec::new();
    let mut push = |cidr: &str| {
        if let Some(host) = tun_ipv4_host(cidr)
            && !hosts.iter().any(|seen| seen == &host)
        {
            hosts.push(host);
        }
    };
    push(TUN_ADDR);
    if let Some(prev) = previous_cidr {
        push(prev);
    }
    for cfg in configs {
        push(&parse_tun_shape(Some(cfg)).v4_cidr);
    }
    for host in hosts {
        let _ = run_cmd("ss", &["-K", "src", &host]);
        let _ = run_cmd("ss", &["-K", "-u", "src", &host]);
    }
}

/// DNS queries sent to a Tailscale address are redirected to the local sink.
/// The reply is rewritten to that Tailscale source and arrives on loopback.
/// Tailscale drops Tailscale sources that did not come in on `tailscale0`, so
/// the client never sees the answer. Accept only established DNS replies on
/// loopback. New queries still go through the sink.
fn allow_redirected_tailscale_dns_replies() {
    revoke_redirected_tailscale_dns_replies();
    for proto in ["udp", "tcp"] {
        let args = tailscale_dns_reply_rule_args("-I", proto);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        if let Err(err) = run_cmd("iptables", &refs) {
            tracing::warn!(%err, proto, "could not allow redirected Tailscale DNS replies");
        }
    }
}

fn revoke_redirected_tailscale_dns_replies() {
    for proto in ["udp", "tcp"] {
        let args = tailscale_dns_reply_rule_args("-D", proto);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        for _ in 0..8 {
            if run_cmd("iptables", &refs).is_err() {
                break;
            }
        }
    }
}

fn reassert_redirected_tailscale_dns_replies() {
    let listed = Command::new("iptables")
        .args(["-S", "INPUT"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    if listed
        .as_deref()
        .is_some_and(tailscale_dns_reply_rules_are_ahead)
    {
        return;
    }
    allow_redirected_tailscale_dns_replies();
}

/// `-I INPUT 1` keeps the accept ahead of Tailscale's `ts-input` jump.
/// Delete uses the same match and does not take a position.
fn tailscale_dns_reply_rule_args(action: &str, proto: &str) -> Vec<String> {
    let mut args = vec![action.to_owned(), "INPUT".to_owned()];
    if action == "-I" {
        args.push("1".to_owned());
    }
    args.extend([
        "-i".to_owned(),
        "lo".to_owned(),
        "-s".to_owned(),
        "100.64.0.0/10".to_owned(),
        "-p".to_owned(),
        proto.to_owned(),
        "--sport".to_owned(),
        "53".to_owned(),
        "-m".to_owned(),
        "conntrack".to_owned(),
        "--ctstate".to_owned(),
        "ESTABLISHED,RELATED".to_owned(),
        "-m".to_owned(),
        "comment".to_owned(),
        "--comment".to_owned(),
        TAILSCALE_DNS_REPLY_COMMENT.to_owned(),
        "-j".to_owned(),
        "ACCEPT".to_owned(),
    ]);
    args
}

/// True when both reply accepts are present and, if Tailscale has jumped INPUT
/// to `ts-input`, those accepts sit ahead of that jump.
fn tailscale_dns_reply_rules_are_ahead(spec: &str) -> bool {
    let mut saw_udp = false;
    let mut saw_tcp = false;
    for line in spec.lines() {
        let line = line.trim();
        if line.contains("-j ts-input") || line.contains("-j TS-INPUT") {
            return saw_udp && saw_tcp;
        }
        if !line.contains(TAILSCALE_DNS_REPLY_COMMENT) {
            continue;
        }
        if line.contains("-p udp") {
            saw_udp = true;
        }
        if line.contains("-p tcp") {
            saw_tcp = true;
        }
    }
    saw_udp && saw_tcp
}

/// Let replies written back to `lockin0` reach local sockets. The host firewall
/// drops those packets as INVALID once the tunnel address changes, and a close
/// can stall even while the address is current.
fn allow_tun_through_host_firewall() {
    for prog in ["iptables", "ip6tables"] {
        let _ = run_cmd(
            prog,
            &["-D", "ufw-before-input", "-i", TUN_NAME, "-j", "ACCEPT"],
        );
        if run_cmd(
            prog,
            &[
                "-I",
                "ufw-before-input",
                "1",
                "-i",
                TUN_NAME,
                "-j",
                "ACCEPT",
            ],
        )
        .is_err()
        {
            let _ = run_cmd(prog, &["-D", "INPUT", "-i", TUN_NAME, "-j", "ACCEPT"]);
            let _ = run_cmd(prog, &["-I", "INPUT", "1", "-i", TUN_NAME, "-j", "ACCEPT"]);
        }
    }
}

fn revoke_tun_host_firewall() {
    for prog in ["iptables", "ip6tables"] {
        let _ = run_cmd(
            prog,
            &["-D", "ufw-before-input", "-i", TUN_NAME, "-j", "ACCEPT"],
        );
        let _ = run_cmd(prog, &["-D", "INPUT", "-i", TUN_NAME, "-j", "ACCEPT"]);
    }
}

/// User-facing setup failure. A missing DNS redirect module is a reboot or a
/// kernel that was built without it, so the raw `nft` dump stays off the screen.
fn report_nft_setup(what: &str, err: &io::Error) -> String {
    let detail = err.to_string();
    plain_dns_redirect_error(&detail).unwrap_or_else(|| format!("failed to apply {what}: {detail}"))
}

fn plain_dns_redirect_error(nft_error: &str) -> Option<String> {
    if !nft_error.contains("Could not process rule: No such file or directory")
        || !nft_error.contains("redirect")
    {
        return None;
    }
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let tree = PathBuf::from("/lib/modules").join(release.trim());
    Some(dns_redirect_message(tree.is_dir(), nft_redir_shipped(&tree)).to_owned())
}

fn dns_redirect_message(modules_present: bool, redir_shipped: bool) -> &'static str {
    if !modules_present {
        "Reboot to finish the kernel update. DNS redirect cannot load until then."
    } else if !redir_shipped {
        "This kernel does not include DNS redirect."
    } else {
        "DNS redirect is installed for this kernel but did not load. Reboot and try again."
    }
}

fn nft_redir_shipped(tree: &std::path::Path) -> bool {
    let Ok(entries) = fs::read_dir(tree.join("kernel/net/netfilter")) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .starts_with("nft_redir.ko")
    })
}

fn run_cmd(prog: &str, args: &[&str]) -> io::Result<()> {
    let out = Command::new(prog).args(args).output()?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(io::Error::other(format!(
            "{prog} {} failed ({}): {stderr}",
            args.join(" "),
            out.status
        )))
    }
}

fn run_cmd_stdin(prog: &str, args: &[&str], stdin_text: &str) -> io::Result<()> {
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(stdin_text.as_bytes())?;
    }
    let out = child.wait_with_output()?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(io::Error::other(format!(
            "{prog} {} failed ({}): {stderr}",
            args.join(" "),
            out.status
        )))
    }
}

enum FlowHandle {
    Tcp {
        tx: mpsc::UnboundedSender<Vec<u8>>,
        /// Dropping this sender ends the task and closes its socket.
        _cancel: tokio::sync::oneshot::Sender<()>,
    },
    Udp(Arc<UdpSocket>),
}

fn build_packet_attr(
    index: &crate::window::desktop_apps::DisplayIndex,
    owner: &PacketOwner,
) -> PacketAttr {
    let mut desktop_id = owner.desktop_id.clone();
    let mut attribution_kind = owner.attribution_kind;
    let mut display_name = owner.display_name.clone();
    let mut safe_target = owner.safe_target.clone();
    let mut icon_key = owner.icon_key.clone();
    if let Some(hit) = index.resolve(owner.cgroup.as_deref(), &owner.binary_name) {
        desktop_id = hit.desktop_id;
        display_name = hit.display_name;
        icon_key = hit.icon_key;
        attribution_kind = i32::from(AttributionKind::DesktopApp);
        safe_target.clear();
    }
    PacketAttr {
        binary_name: owner.binary_name.clone(),
        desktop_id,
        attribution_kind,
        display_name,
        safe_target,
        icon_key,
    }
}

/// Policy key stays the executable basename. Desktop id and display name do not replace it.
fn policy_app_id(owner: &PacketOwner) -> &str {
    if owner.binary_name.is_empty() {
        &owner.app_id
    } else {
        &owner.binary_name
    }
}

type NfqHelloKey = (u32, IpAddr, u16, u16);

struct HeldNfqHello {
    started: Instant,
    packet_ids: Vec<u32>,
}

const NFQ_HELLO_HOLD_CAP: usize = 64;
const NFQ_HELLO_HOLD_SEGMENTS: usize = 8;
const NFQ_HELLO_HOLD_TIMEOUT: Duration = Duration::from_millis(2_000);
const NFQ_RX_BUF: usize = 131_072;

fn tcp_flow_key(uid: u32, packet: &[u8]) -> Option<NfqHelloKey> {
    let first = *packet.first()?;
    match first >> 4 {
        4 => {
            if packet.len() < 20 || packet[9] != 6 {
                return None;
            }
            let ihl = usize::from(first & 0x0f) * 4;
            if ihl < 20 || packet.len() < ihl + 20 {
                return None;
            }
            let dest = IpAddr::V4(std::net::Ipv4Addr::new(
                packet[16], packet[17], packet[18], packet[19],
            ));
            let sport = u16::from_be_bytes([packet[ihl], packet[ihl + 1]]);
            let dport = u16::from_be_bytes([packet[ihl + 2], packet[ihl + 3]]);
            Some((uid, dest, sport, dport))
        }
        6 => {
            if packet.len() < 60 || packet[6] != 6 {
                return None;
            }
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&packet[24..40]);
            let dest = IpAddr::V6(std::net::Ipv6Addr::from(octets));
            let sport = u16::from_be_bytes([packet[40], packet[41]]);
            let dport = u16::from_be_bytes([packet[42], packet[43]]);
            Some((uid, dest, sport, dport))
        }
        _ => None,
    }
}

fn reject_held_hello(nfq: &NfqSocket, held: &HeldNfqHello, block_mark: u32) {
    if let Some((last, earlier)) = held.packet_ids.split_last() {
        for &id in earlier {
            let _ = nfq.send_verdict(id, false, None);
        }
        let _ = nfq.send_verdict(*last, true, Some(block_mark));
    }
}

/// Kernel-native `NFQUEUE` + `ct mark` carrier for Local-Direct / Coexist mode.
///
/// Only the initial handshake packets of each flow enter userspace; once `lockin-netcore`
/// judges the flow, `ct mark @allow_gen` / `@block_gen` handles all remaining packets in-kernel
/// with zero `smoltcp` copying and full NIC GSO/TSO offload.
#[allow(clippy::too_many_arguments)]
async fn run_nfqueue_carrier(
    nfq: NfqSocket,
    generation: u64,
    start_instant: Instant,
    owner_cache: Arc<Mutex<SocketOwnerCache>>,
    nfq_policy: Arc<NfqPolicyState>,
    events_tx: broadcast::Sender<WatchEventsResponse>,
    snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    let _ = net_set_own_uid(current_uid());
    #[allow(deprecated)]
    let async_nfq = AsyncFd::new(nfq)?;
    let display_index = crate::window::desktop_apps::DisplayIndex::load(
        std::env::var_os("HOME").map(PathBuf::from).as_deref(),
    );
    let mut attr_cache: HashMap<(Option<u32>, String), PacketAttr> = HashMap::new();
    let mut last_owner_ptr: Option<usize> = None;
    let mut rx_buf = vec![0u8; NFQ_RX_BUF];
    let mut batch: Vec<NfqPacket> = Vec::with_capacity(TUN_DRAIN_BATCH);
    let mut held_hellos: HashMap<NfqHelloKey, HeldNfqHello> = HashMap::new();

    let mono_now = || u64::try_from(start_instant.elapsed().as_millis()).unwrap_or(u64::MAX);

    loop {
        let tick_delay = if held_hellos.is_empty() {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(250)
        };
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            ready = async_nfq.readable() => {
                batch.clear();
                {
                    let mut guard = ready?;
                    loop {
                        if batch.len() >= TUN_DRAIN_BATCH {
                            break;
                        }
                        match guard.try_io(|inner| inner.get_ref().recv_packets(&mut rx_buf, &mut batch)) {
                            Ok(Ok(0)) => break,
                            Ok(Ok(_)) => {}
                            Ok(Err(err)) if err.kind() == io::ErrorKind::WouldBlock => break,
                            Ok(Err(err)) if err.kind() == io::ErrorKind::Interrupted => {}
                            Ok(Err(err)) => return Err(err),
                            Err(_would_block) => break,
                        }
                    }
                }
                if batch.is_empty() {
                    continue;
                }
                let owners: Vec<Arc<PacketOwner>> = {
                    let mut cache = owner_cache
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    batch
                        .iter()
                        .map(|pkt| cache.resolve_packet_shared(&pkt.payload))
                        .collect()
                };
                if attr_cache.len() > 512 {
                    attr_cache.clear();
                }
                let mut attrs: Vec<Option<PacketAttr>> = Vec::with_capacity(owners.len());
                for owner in &owners {
                    let ptr = Arc::as_ptr(owner) as usize;
                    if last_owner_ptr == Some(ptr) {
                        attrs.push(None);
                    } else {
                        last_owner_ptr = Some(ptr);
                        let key = (owner.pid, owner.binary_name.clone());
                        let attr = attr_cache
                            .entry(key)
                            .or_insert_with(|| build_packet_attr(&display_index, owner))
                            .clone();
                        attrs.push(Some(attr));
                    }
                }
                let eff_uids: Vec<u32> = batch
                    .iter()
                    .zip(owners.iter())
                    .map(|(pkt, owner)| {
                        if owner.uid != 0 {
                            owner.uid
                        } else {
                            pkt.uid.unwrap_or(0)
                        }
                    })
                    .collect();
                let inputs: Vec<TunPacketIn<'_>> = batch
                    .iter()
                    .zip(owners.iter())
                    .zip(attrs.iter())
                    .zip(eff_uids.iter())
                    .map(|(((pkt, owner), attr), &uid)| TunPacketIn {
                        uid,
                        app_id: policy_app_id(owner),
                        attr: attr.as_ref(),
                        packet: &pkt.payload,
                    })
                    .collect();
                let now = now_unix_ms();
                if let Ok((actions, session_gen)) = net_eval_nfqueue_batch(&inputs, now) {
                    if session_gen != nfq_policy.last_session_gen() {
                        nfq_policy.rotate_if_needed(false, Some(session_gen));
                    }
                    let (allow_mark, block_mark) = nfq_policy.current_marks();
                    let nfq_ref = async_nfq.get_ref();
                    for ((pkt, &uid), action) in batch.iter().zip(eff_uids.iter()).zip(actions) {
                        let flow_key = tcp_flow_key(uid, &pkt.payload);
                        match action {
                            NfqAction::HoldSplitHello => {
                                if let Some(key) = flow_key {
                                    if !held_hellos.contains_key(&key)
                                        && held_hellos.len() >= NFQ_HELLO_HOLD_CAP
                                        && let Some(oldest_key) = held_hellos
                                            .iter()
                                            .min_by_key(|(_, h)| h.started)
                                            .map(|(k, _)| *k)
                                        && let Some(evicted) = held_hellos.remove(&oldest_key)
                                    {
                                        reject_held_hello(nfq_ref, &evicted, block_mark);
                                    }
                                    let entry = held_hellos.entry(key).or_insert_with(|| {
                                        HeldNfqHello {
                                            started: Instant::now(),
                                            packet_ids: Vec::with_capacity(4),
                                        }
                                    });
                                    if entry.packet_ids.len() >= NFQ_HELLO_HOLD_SEGMENTS {
                                        if let Some(overflow) = held_hellos.remove(&key) {
                                            reject_held_hello(nfq_ref, &overflow, block_mark);
                                        }
                                        let _ = nfq_ref.send_verdict(pkt.id, true, Some(block_mark));
                                    } else {
                                        entry.packet_ids.push(pkt.id);
                                    }
                                } else {
                                    let _ = nfq_ref.send_verdict(pkt.id, true, Some(block_mark));
                                }
                            }
                            NfqAction::AllowFlow => {
                                if let Some(key) = flow_key
                                    && let Some(held) = held_hellos.remove(&key)
                                {
                                    for id in held.packet_ids {
                                        let _ = nfq_ref.send_verdict(id, true, Some(allow_mark));
                                    }
                                }
                                let _ = nfq_ref.send_verdict(pkt.id, true, Some(allow_mark));
                            }
                            NfqAction::InspectNext => {
                                if let Some(key) = flow_key
                                    && let Some(held) = held_hellos.remove(&key)
                                {
                                    for id in held.packet_ids {
                                        let _ = nfq_ref.send_verdict(id, true, None);
                                    }
                                }
                                let _ = nfq_ref.send_verdict(pkt.id, true, None);
                            }
                            NfqAction::BlockFlow => {
                                if let Some(key) = flow_key
                                    && let Some(held) = held_hellos.remove(&key)
                                {
                                    for id in held.packet_ids {
                                        let _ = nfq_ref.send_verdict(id, false, None);
                                    }
                                }
                                let _ = nfq_ref.send_verdict(pkt.id, true, Some(block_mark));
                            }
                        }
                    }
                } else {
                    let (_, block_mark) = nfq_policy.current_marks();
                    let nfq_ref = async_nfq.get_ref();
                    for pkt in &batch {
                        let _ = nfq_ref.send_verdict(pkt.id, true, Some(block_mark));
                    }
                }
            }
            () = tokio::time::sleep(tick_delay) => {
                // 1. Evict expired split-ClientHello holds fail-closed.
                if !held_hellos.is_empty() {
                    let (_, block_mark) = nfq_policy.current_marks();
                    let nfq_ref = async_nfq.get_ref();
                    let expired_keys: Vec<NfqHelloKey> = held_hellos
                        .iter()
                        .filter(|(_, h)| h.started.elapsed() >= NFQ_HELLO_HOLD_TIMEOUT)
                        .map(|(k, _)| *k)
                        .collect();
                    for key in expired_keys {
                        if let Some(held) = held_hellos.remove(&key) {
                            reject_held_hello(nfq_ref, &held, block_mark);
                        }
                    }
                }
                // 2. Auto-rotate ct mark sets if Session policy_gen changed via any FFI path.
                if let Ok(session_gen) = net_policy_gen()
                    && session_gen != nfq_policy.last_session_gen()
                {
                    nfq_policy.rotate_if_needed(false, Some(session_gen));
                }
                // 3. Advance lifecycle coordinator & forward any facts to UI.
                let now = now_unix_ms();
                let mono = mono_now();
                let mut changed = net_advance_coordinator(mono, now).unwrap_or(false);
                if let Ok(facts) = net_take_facts(now) {
                    let hop_rev = lockin_ffi::net::stamped_hop().unwrap_or(0);
                    for kind in facts {
                        let _ = submit_fact(
                            &NetFact {
                                kind,
                                generation,
                                hop_revision: hop_rev,
                                request_id: String::new(),
                            },
                            mono,
                            now,
                        );
                        changed = true;
                    }
                }
                if changed {
                    let _ = net_apply_observed();
                    let _ = events_tx.send(WatchEventsResponse {
                        event: Some(watch_events_response::Event::NetState(snapshot_fn())),
                    });
                }
            }
        }
    }
    Ok(())
}

/// Full async TUN carrier pumping `lockin_ffi::net` for WireGuard, OpenVPN, Tor,
/// Local-Direct (`smoltcp` forwarder), and DoH/DoT DNS.
#[allow(clippy::too_many_arguments)]
async fn run_ffi_tun_carrier(
    tun: Tun,
    generation: u64,
    direct: bool,
    start_instant: Instant,
    owner_cache: Arc<Mutex<SocketOwnerCache>>,
    events_tx: broadcast::Sender<WatchEventsResponse>,
    snapshot_fn: Arc<dyn Fn() -> Vec<u8> + Send + Sync>,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    // The reachability probe's socket is this process. Name it so that query
    // is carried inside the tunnel instead of being treated as someone else's DNS.
    let _ = net_set_own_uid(current_uid());
    tun.set_nonblocking(true)?;
    #[allow(deprecated)]
    let async_tun = Arc::new(AsyncFd::new(tun)?);
    let (tun_tx, mut tun_rx) = mpsc::channel::<Vec<u8>>(TUN_WRITE_QUEUE);
    let writer_tun = Arc::clone(&async_tun);
    tokio::spawn(async move {
        while let Some(packet) = tun_rx.recv().await {
            let _ = write_tun(&writer_tun, &packet).await;
        }
    });

    let upstream_v4 = Arc::new(UdpSocket::bind("0.0.0.0:0").await?);
    set_fwmark(upstream_v4.as_raw_fd())?;
    let upstream_v6 = UdpSocket::bind("[::]:0").await.ok().and_then(|s| {
        set_fwmark(s.as_raw_fd()).ok()?;
        Some(Arc::new(s))
    });

    let flows: Arc<Mutex<HashMap<u64, FlowHandle>>> = Arc::new(Mutex::new(HashMap::new()));
    let reply_wake = Arc::new(Notify::new());
    let display_index = crate::window::desktop_apps::DisplayIndex::load(
        std::env::var_os("HOME").map(PathBuf::from).as_deref(),
    );
    let mut attr_cache: HashMap<(Option<u32>, String), PacketAttr> = HashMap::new();
    let mut last_owner_ptr: Option<usize> = None;
    let mut pkt_buf = vec![0u8; PACKET_BUF];
    let mut udp_buf = vec![0u8; PACKET_BUF];
    let mut reachability_armed = false;
    let mut last_probe: Option<Instant> = None;
    let probe_flight = Arc::new(AtomicBool::new(false));
    let probe_misses = Arc::new(AtomicU8::new(0));

    let mono_now = || u64::try_from(start_instant.elapsed().as_millis()).unwrap_or(u64::MAX);

    loop {
        let idle_direct = direct
            && flows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty();
        let tick_delay = if idle_direct {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(50)
        };
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            ready = async_tun.readable() => {
                let batch = {
                    let mut guard = ready?;
                    let mut batch = Vec::with_capacity(TUN_DRAIN_BATCH);
                    loop {
                        if batch.len() >= TUN_DRAIN_BATCH {
                            break;
                        }
                        match guard.try_io(|inner| inner.get_ref().read_packet_ref(&mut pkt_buf)) {
                            Ok(Ok(n)) if n > 0 => batch.push(pkt_buf[..n].to_vec()),
                            Ok(Ok(_)) => break,
                            Ok(Err(err)) if err.kind() == io::ErrorKind::WouldBlock => break,
                            Ok(Err(err)) => return Err(err),
                            Err(_would_block) => break,
                        }
                    }
                    batch
                };
                if batch.is_empty() {
                    continue;
                }
                let owners: Vec<Arc<PacketOwner>> = {
                    let mut cache = owner_cache
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    batch
                        .iter()
                        .map(|packet| cache.resolve_packet_shared(packet))
                        .collect()
                };
                if attr_cache.len() > 512 {
                    attr_cache.clear();
                }
                let mut attrs: Vec<Option<PacketAttr>> = Vec::with_capacity(owners.len());
                for owner in &owners {
                    let ptr = Arc::as_ptr(owner) as usize;
                    if last_owner_ptr == Some(ptr) {
                        attrs.push(None);
                    } else {
                        last_owner_ptr = Some(ptr);
                        let key = (owner.pid, owner.binary_name.clone());
                        let attr = attr_cache
                            .entry(key)
                            .or_insert_with(|| build_packet_attr(&display_index, owner))
                            .clone();
                        attrs.push(Some(attr));
                    }
                }
                let inputs: Vec<TunPacketIn<'_>> = batch
                    .iter()
                    .zip(owners.iter())
                    .zip(attrs.iter())
                    .map(|((packet, owner), attr)| TunPacketIn {
                        uid: owner.uid,
                        app_id: policy_app_id(owner),
                        attr: attr.as_ref(),
                        packet,
                    })
                    .collect();
                let now = now_unix_ms();
                let now_mono = i64::try_from(mono_now()).unwrap_or(i64::MAX);
                if let Ok(out) = net_on_tun_batch(generation, &inputs, now, now_mono) {
                    offer_tun(&tun_tx, out.tun);
                    for (addr, bytes) in out.upstream {
                        send_upstream_datagram(addr, bytes, &upstream_v4, upstream_v6.as_ref());
                    }
                    for send in out.sends {
                        dispatch_forward_send(
                            send,
                            generation,
                            start_instant,
                            &tun_tx,
                            &flows,
                            &reply_wake,
                        );
                    }
                    for (protected, token, spec, query) in out.dns {
                        spawn_dns_forward(protected, token, spec, query, tun_tx.clone());
                    }
                    // App ACKs in this TUN batch may have freed smoltcp send-window space.
                    reply_wake.notify_waiters();
                }
            }
            res = upstream_v4.recv_from(&mut udp_buf) => {
                if let Ok((len, from)) = res {
                    let now = now_unix_ms();
                    if let Ok(net_io) = net_receive_upstream(udp_buf[..len].to_vec(), from.to_string(), now) {
                        route_net_io(
                            net_io,
                            generation,
                            start_instant,
                            &tun_tx,
                            &upstream_v4,
                            upstream_v6.as_ref(),
                            &flows,
                            &reply_wake,
                        );
                    }
                    // Drain any additional queued upstream datagrams without returning to epoll.
                    for _ in 1..TUN_DRAIN_BATCH {
                        let Ok((more_len, more_from)) = upstream_v4.try_recv_from(&mut udp_buf) else {
                            break;
                        };
                        if let Ok(net_io) =
                            net_receive_upstream(udp_buf[..more_len].to_vec(), more_from.to_string(), now)
                        {
                            route_net_io(
                                net_io,
                                generation,
                                start_instant,
                                &tun_tx,
                                &upstream_v4,
                                upstream_v6.as_ref(),
                                &flows,
                                &reply_wake,
                            );
                        }
                    }
                }
            }
            () = tokio::time::sleep(tick_delay) => {
                let now = now_unix_ms();
                let mono = mono_now();
                // 1. Poll WireGuard/OpenVPN handshakes & keepalives.
                if let Ok(polled) = net_poll(now)
                    && polled.tag != "idle"
                    && polled.tag != "none"
                {
                    route_net_io(
                        polled,
                        generation,
                        start_instant,
                        &tun_tx,
                        &upstream_v4,
                        upstream_v6.as_ref(),
                        &flows,
                        &reply_wake,
                    );
                }
                // 2. Advance smoltcp forwarder + Arti Tor replies + reap released flows.
                if let Ok(advanced) = net_forward_advance(generation, i64::try_from(mono).unwrap_or(i64::MAX)) {
                    let had_tun = !advanced.tun.is_empty();
                    offer_tun(&tun_tx, advanced.tun);
                    if had_tun {
                        reply_wake.notify_waiters();
                    }
                }
                if let Ok(released) = net_forward_take_released(generation)
                    && !released.is_empty()
                {
                    let mut map = flows.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    for id in released {
                        map.remove(&id);
                    }
                }
                // 3. Forward netcore protocol facts into lifecycle coordinator & notify UI.
                let mut changed = net_advance_coordinator(mono, now).unwrap_or(false);
                let mut saw_handshake = false;
                if let Ok(facts) = net_take_facts(now) {
                    let hop_rev = lockin_ffi::net::stamped_hop().unwrap_or(0);
                    for kind in facts {
                        if kind == "handshake" {
                            saw_handshake = true;
                        }
                        let _ = submit_fact(
                            &NetFact {
                                kind,
                                generation,
                                hop_revision: hop_rev,
                                request_id: String::new(),
                            },
                            mono,
                            now,
                        );
                        changed = true;
                    }
                }
                if saw_handshake {
                    reachability_armed = true;
                }
                let probe_due = reachability_armed
                    && (saw_handshake
                        || last_probe.is_none_or(|at| at.elapsed() >= REACHABILITY_PROBE));
                if probe_due
                    && probe_flight
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                {
                    last_probe = Some(Instant::now());
                    let flight = Arc::clone(&probe_flight);
                    let misses = Arc::clone(&probe_misses);
                    let tx = events_tx.clone();
                    let snap = Arc::clone(&snapshot_fn);
                    let started = start_instant;
                    tokio::spawn(async move {
                        let ok = probe_tunnel_dns().await;
                        flight.store(false, Ordering::Release);
                        let kind = if ok {
                            misses.store(0, Ordering::Relaxed);
                            "dns_ready"
                        } else if misses.fetch_add(1, Ordering::Relaxed) >= 1 {
                            "dns_failing"
                        } else {
                            return;
                        };
                        let mono =
                            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                        let now = now_unix_ms();
                        let hop_rev = lockin_ffi::net::stamped_hop().unwrap_or(0);
                        let _ = submit_fact(
                            &NetFact {
                                kind: kind.to_owned(),
                                generation,
                                hop_revision: hop_rev,
                                request_id: String::new(),
                            },
                            mono,
                            now,
                        );
                        let _ = net_apply_observed();
                        let _ = tx.send(WatchEventsResponse {
                            event: Some(watch_events_response::Event::NetState(snap())),
                        });
                    });
                }
                if changed {
                    let _ = net_apply_observed();
                    let _ = events_tx.send(WatchEventsResponse {
                        event: Some(watch_events_response::Event::NetState(snapshot_fn())),
                    });
                }
            }
        }
    }
    Ok(())
}

fn current_uid() -> u32 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let rest = line.strip_prefix("Uid:")?;
                rest.split_whitespace().next()?.parse().ok()
            })
        })
        .unwrap_or(0)
}

/// One DNS query through the tunnel. The socket is unmarked, so the packet
/// re-enters lockin0 and has to come back before the route counts as usable.
async fn probe_tunnel_dns() -> bool {
    let spec = net_dns_probe_spec(now_unix_ms()).unwrap_or_default();
    if spec.is_empty() {
        return false;
    }
    match resolve_dns_spec(&spec, REACHABILITY_QUERY, false).await {
        Ok(answer) => dns_answer_ok(&answer),
        Err(err) => {
            tracing::info!(%err, "tunnel reachability probe failed");
            false
        }
    }
}

/// A DNS response with the response bit set and no server failure.
fn dns_answer_ok(answer: &[u8]) -> bool {
    if answer.len() < 12 {
        return false;
    }
    let flags = u16::from_be_bytes([answer[2], answer[3]]);
    if flags & 0x8000 == 0 {
        return false;
    }
    let rcode = flags & 0x000f;
    rcode == 0 || rcode == 3
}

fn send_upstream_datagram(
    addr: SocketAddr,
    bytes: Vec<u8>,
    upstream_v4: &Arc<UdpSocket>,
    upstream_v6: Option<&Arc<UdpSocket>>,
) {
    let sock = match addr {
        SocketAddr::V4(_) => Arc::clone(upstream_v4),
        SocketAddr::V6(_) => match upstream_v6 {
            Some(v6) => Arc::clone(v6),
            None => return,
        },
    };
    if let Err(err) = sock.try_send_to(&bytes, addr)
        && err.kind() == io::ErrorKind::WouldBlock
    {
        tokio::spawn(async move {
            let _ = sock.send_to(&bytes, addr).await;
        });
    }
}

fn spawn_dns_forward(
    protected: bool,
    token: u64,
    spec: String,
    query: Vec<u8>,
    tun_tx: mpsc::Sender<Vec<u8>>,
) {
    tokio::spawn(async move {
        if let Ok(answer) = resolve_dns_spec(&spec, &query, protected).await
            && let Ok(reply) = net_receive_dns(answer, now_unix_ms(), token)
            && reply.tag == "inject"
            && !reply.bytes.is_empty()
        {
            deliver_tun(&tun_tx, vec![reply.bytes]).await;
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn route_net_io(
    io_step: NetIo,
    generation: u64,
    start_instant: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
    upstream_v4: &Arc<UdpSocket>,
    upstream_v6: Option<&Arc<UdpSocket>>,
    flows: &Arc<Mutex<HashMap<u64, FlowHandle>>>,
    reply_wake: &Arc<Notify>,
) {
    match io_step.tag.as_str() {
        "inject" | "tun" => {
            if !io_step.bytes.is_empty() {
                offer_tun(tun_tx, vec![io_step.bytes]);
            }
        }
        "upstream" | "datagram" | "peer" => {
            if let Ok(addr) = io_step.endpoint.parse::<SocketAddr>() {
                send_upstream_datagram(addr, io_step.bytes, upstream_v4, upstream_v6);
            }
        }
        "forward" | "straight" => {
            let now_mono = i64::try_from(start_instant.elapsed().as_millis()).unwrap_or(i64::MAX);
            if let Ok(fwd) = net_forward_offer(generation, io_step.bytes, now_mono) {
                offer_tun(tun_tx, fwd.tun);
                for send in fwd.sends {
                    if let Ok(dest) = send.dest.parse::<SocketAddr>() {
                        dispatch_forward_send(
                            Outbound {
                                flow: send.flow,
                                tcp: send.tcp,
                                dest,
                                bytes: send.bytes,
                                pin_gen: generation,
                            },
                            generation,
                            start_instant,
                            tun_tx,
                            flows,
                            reply_wake,
                        );
                    }
                }
            }
        }
        "forward_dns" | "forward_dns_direct" => {
            spawn_dns_forward(
                io_step.tag == "forward_dns_direct",
                io_step.dns_token,
                io_step.endpoint,
                io_step.bytes,
                tun_tx.clone(),
            );
        }
        _ => {}
    }
}

/// Hands packets to the tun writer without waiting. A full queue drops the rest
/// of this batch so the reader can keep pulling the next connection.
fn offer_tun(tun_tx: &mpsc::Sender<Vec<u8>>, packets: Vec<Vec<u8>>) {
    for packet in packets {
        if packet.is_empty() {
            continue;
        }
        if tun_tx.try_send(packet).is_err() {
            break;
        }
    }
}

/// Waits for room in the writer queue. Used by one flow, never by the reader.
async fn deliver_tun(tun_tx: &mpsc::Sender<Vec<u8>>, packets: Vec<Vec<u8>>) {
    for packet in packets {
        if packet.is_empty() {
            continue;
        }
        if tun_tx.send(packet).await.is_err() {
            break;
        }
    }
}

/// Bytes the real socket has already acknowledged that the forwarder has not
/// taken yet. The socket stays unread until this is empty. Reading further
/// and dropping the tail leaves a hole, and the download closes mid-body.
struct TcpReplyHold {
    pending: Vec<u8>,
}

impl TcpReplyHold {
    fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    fn is_holding(&self) -> bool {
        !self.pending.is_empty()
    }

    fn push_read(&mut self, bytes: &[u8]) {
        self.pending.extend_from_slice(bytes);
    }

    fn take_offer(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }

    /// Puts back the suffix past `accepted`. False means the socket must wait.
    fn apply_accepted(&mut self, offered: &[u8], accepted: u64) -> bool {
        let taken = usize::try_from(accepted).unwrap_or(0).min(offered.len());
        if taken < offered.len() {
            self.pending = offered[taken..].to_vec();
            false
        } else {
            true
        }
    }
}

async fn signal_tcp_eof(
    tun_tx: &mpsc::Sender<Vec<u8>>,
    generation: u64,
    flow_id: u64,
    start_instant: Instant,
) {
    let mono = i64::try_from(start_instant.elapsed().as_millis()).unwrap_or(i64::MAX);
    if let Ok(rep) = net_forward_reply(generation, flow_id, Vec::new(), mono) {
        deliver_tun(tun_tx, rep.tun).await;
    }
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn reset_app_socket(
    generation: u64,
    flow_id: u64,
    start_instant: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
    flows: &Mutex<HashMap<u64, FlowHandle>>,
) {
    flows
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&flow_id);
    let mono = i64::try_from(start_instant.elapsed().as_millis()).unwrap_or(i64::MAX);
    if let Ok(rep) = net_forward_reset(generation, flow_id, mono) {
        deliver_tun(tun_tx, rep.tun).await;
    }
}

fn dispatch_forward_send(
    send: Outbound,
    generation: u64,
    start_instant: Instant,
    tun_tx: &mpsc::Sender<Vec<u8>>,
    flows: &Arc<Mutex<HashMap<u64, FlowHandle>>>,
    reply_wake: &Arc<Notify>,
) {
    let dest = send.dest;
    let flow_id = send.flow;
    if send.tcp {
        let existing = {
            let guard = flows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.get(&flow_id) {
                Some(FlowHandle::Tcp { tx, .. }) => Some(tx.clone()),
                _ => None,
            }
        };
        if let Some(tx) = existing {
            if send.bytes.is_empty() {
                flows
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&flow_id);
            } else {
                let _ = tx.send(send.bytes);
            }
            return;
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        if !send.bytes.is_empty() {
            let _ = tx.send(send.bytes);
        }
        let (cancel, cancel_rx) = tokio::sync::oneshot::channel::<()>();
        flows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                flow_id,
                FlowHandle::Tcp {
                    tx,
                    _cancel: cancel,
                },
            );

        let tun_tx = tun_tx.clone();
        let flows_clone = Arc::clone(flows);
        let wake = Arc::clone(reply_wake);
        tokio::spawn(async move {
            // The seat reaper drops `cancel`. Dropping this future closes the socket.
            let session = async move {
                let sock = match dest {
                    SocketAddr::V4(_) => TcpSocket::new_v4(),
                    SocketAddr::V6(_) => TcpSocket::new_v6(),
                };
                let sock = match sock {
                    Ok(s) => s,
                    Err(err) => {
                        tracing::warn!(%dest, error = %err, "direct forward socket create failed");
                        reset_app_socket(generation, flow_id, start_instant, &tun_tx, &flows_clone)
                            .await;
                        return;
                    }
                };
                if set_fwmark(sock.as_raw_fd()).is_err() {
                    reset_app_socket(generation, flow_id, start_instant, &tun_tx, &flows_clone)
                        .await;
                    return;
                }
                let stream = match tokio::time::timeout(Duration::from_secs(8), sock.connect(dest))
                    .await
                {
                    Ok(Ok(stream)) => stream,
                    Ok(Err(err)) => {
                        tracing::warn!(%dest, error = %err, "direct forward connect failed");
                        reset_app_socket(generation, flow_id, start_instant, &tun_tx, &flows_clone)
                            .await;
                        return;
                    }
                    Err(_) => {
                        reset_app_socket(generation, flow_id, start_instant, &tun_tx, &flows_clone)
                            .await;
                        return;
                    }
                };
                let (mut reader, mut writer) = stream.into_split();
                let write_task = tokio::spawn(async move {
                    while let Some(chunk) = rx.recv().await {
                        if writer.write_all(&chunk).await.is_err() {
                            break;
                        }
                    }
                });
                let _write_abort = AbortOnDrop(write_task.abort_handle());
                let mut buf = vec![0u8; 65_536];
                let mut hold = TcpReplyHold::new();
                loop {
                    if hold.is_holding() {
                        let notified = wake.notified();
                        let offered = hold.take_offer();
                        let mono =
                            i64::try_from(start_instant.elapsed().as_millis()).unwrap_or(i64::MAX);
                        let Ok(rep) = net_forward_reply_slice(generation, flow_id, &offered, mono)
                        else {
                            break;
                        };
                        deliver_tun(&tun_tx, rep.tun).await;
                        if !hold.apply_accepted(&offered, rep.accepted) {
                            let _ = tokio::time::timeout(TCP_REPLY_PACE, notified).await;
                        }
                        continue;
                    }
                    match reader.read(&mut buf).await {
                        Ok(0) => {
                            signal_tcp_eof(&tun_tx, generation, flow_id, start_instant).await;
                            break;
                        }
                        Ok(n) => hold.push_read(&buf[..n]),
                        Err(_) => {
                            reset_app_socket(
                                generation,
                                flow_id,
                                start_instant,
                                &tun_tx,
                                &flows_clone,
                            )
                            .await;
                            break;
                        }
                    }
                }
                write_task.abort();
                flows_clone
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&flow_id);
            };
            tokio::pin!(session);
            tokio::select! {
                biased;
                _ = cancel_rx => {}
                () = &mut session => {}
            }
        });
    } else {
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
            if let Err(err) = sock.try_send_to(&data, dest)
                && err.kind() == io::ErrorKind::WouldBlock
            {
                tokio::spawn(async move {
                    let _ = sock.send_to(&data, dest).await;
                });
            }
            return;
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
            if set_fwmark(sock.as_raw_fd()).is_err() {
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
                match tokio::time::timeout(Duration::from_secs(60), sock.recv_from(&mut buf)).await
                {
                    Ok(Ok((n, _))) if n > 0 => {
                        let mono =
                            i64::try_from(start_instant.elapsed().as_millis()).unwrap_or(i64::MAX);
                        if let Ok(rep) =
                            net_forward_reply_slice(generation, flow_id, &buf[..n], mono)
                        {
                            deliver_tun(&tun_tx, rep.tun).await;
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
}

async fn write_tun(tun: &AsyncFd<Tun>, bytes: &[u8]) -> io::Result<()> {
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

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::network::v1::{CaptureState, NetworkRuntimeState, OperationPhase};

    fn assert_network_disabled() {
        let runtime =
            NetworkRuntimeState::decode(lockin_ffi::lifecycle::network_runtime().as_slice())
                .unwrap();
        assert_eq!(runtime.operation_phase, i32::from(OperationPhase::Disabled));
        assert_eq!(runtime.android_capture, i32::from(CaptureState::Absent));
    }

    #[test]
    fn a_dns_response_counts_and_a_query_does_not() {
        assert!(dns_answer_ok(&[
            0x4c, 0x49, 0x81, 0x80, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
        ]));
        assert!(dns_answer_ok(&[
            0x4c, 0x49, 0x81, 0x83, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]));
        assert!(!dns_answer_ok(&[
            0x4c, 0x49, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]));
        assert!(!dns_answer_ok(&[
            0x4c, 0x49, 0x81, 0x82, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ]));
        assert!(!dns_answer_ok(&[0x4c, 0x49]));
    }

    #[test]
    fn redirected_tailscale_dns_replies_must_sit_ahead_of_ts_input() {
        let ready = "\
-P INPUT DROP
-A INPUT -i lo -s 100.64.0.0/10 -p udp -m udp --sport 53 -m conntrack --ctstate RELATED,ESTABLISHED -m comment --comment lockin-ts-dns -j ACCEPT
-A INPUT -i lo -s 100.64.0.0/10 -p tcp -m tcp --sport 53 -m conntrack --ctstate RELATED,ESTABLISHED -m comment --comment lockin-ts-dns -j ACCEPT
-A INPUT -j ts-input
";
        assert!(tailscale_dns_reply_rules_are_ahead(ready));
        let behind = "\
-P INPUT DROP
-A INPUT -j ts-input
-A INPUT -i lo -s 100.64.0.0/10 -p udp -m comment --comment lockin-ts-dns -j ACCEPT
-A INPUT -i lo -s 100.64.0.0/10 -p tcp -m comment --comment lockin-ts-dns -j ACCEPT
";
        assert!(!tailscale_dns_reply_rules_are_ahead(behind));
        assert!(!tailscale_dns_reply_rules_are_ahead(
            "-P INPUT DROP\n-A INPUT -j ts-input\n"
        ));
        let insert = tailscale_dns_reply_rule_args("-I", "udp");
        assert_eq!(insert.first().map(String::as_str), Some("-I"));
        assert!(insert.windows(2).any(|pair| pair == ["INPUT", "1"]));
        assert!(insert.iter().any(|arg| arg == TAILSCALE_DNS_REPLY_COMMENT));
        let delete = tailscale_dns_reply_rule_args("-D", "tcp");
        assert_eq!(delete.first().map(String::as_str), Some("-D"));
        assert!(!delete.iter().any(|arg| arg == "1"));
    }

    #[test]
    fn an_empty_iface_is_not_another_vpn_leaving() {
        assert!(!other_vpn_left("", ""));
        assert!(other_vpn_left("wg0", ""));
        assert!(!other_vpn_left("wg0", "wg0"));
        assert!(!other_vpn_left("", "wg0"));
    }

    #[test]
    fn a_missing_kernel_tree_says_to_reboot() {
        let nft = "nft -f - failed (exit status: 1): /dev/stdin:35:41-48: Error: Could not process rule: No such file or directory\nmeta l4proto { udp, tcp } th dport 53 redirect to :48753";
        assert_eq!(
            dns_redirect_message(false, false),
            "Reboot to finish the kernel update. DNS redirect cannot load until then."
        );
        assert!(plain_dns_redirect_error(nft).is_some());
        assert!(plain_dns_redirect_error("nft -f - failed: syntax error").is_none());
    }

    #[test]
    fn a_short_accept_keeps_the_download_tail() {
        let mut hold = TcpReplyHold::new();
        hold.push_read(&[1, 2, 3, 4, 5]);
        let offered = hold.take_offer();
        assert!(!hold.apply_accepted(&offered, 2));
        let again = hold.take_offer();
        assert_eq!(again, vec![3, 4, 5]);
        assert!(hold.apply_accepted(&again, 3));
        assert!(!hold.is_holding());
    }

    #[test]
    fn a_slow_download_keeps_every_acked_byte() {
        const CAP: usize = 262_144;
        const CHUNK: usize = 8_192;
        let body: Vec<u8> = (0..400_000)
            .map(|i| u8::try_from(i % 251).unwrap())
            .collect();
        let mut hold = TcpReplyHold::new();
        let mut queued = 0usize;
        let mut delivered = Vec::new();
        let mut read_at = 0usize;
        let mut short = false;
        let mut steps = 0usize;
        while delivered.len() < body.len() {
            steps += 1;
            assert!(steps < 20_000, "pace did not finish");
            if hold.is_holding() {
                let offered = hold.take_offer();
                let accepted = CAP.saturating_sub(queued).min(offered.len());
                if accepted < offered.len() {
                    short = true;
                }
                delivered.extend_from_slice(&offered[..accepted]);
                queued += accepted;
                hold.apply_accepted(&offered, u64::try_from(accepted).unwrap());
                // The app reads slower than the socket. A full window frees a
                // little, so the next chunk cannot be taken whole.
                if queued >= CAP {
                    queued -= 1_000;
                }
                continue;
            }
            assert!(
                read_at < body.len(),
                "read past the body with bytes missing"
            );
            let end = (read_at + CHUNK).min(body.len());
            hold.push_read(&body[read_at..end]);
            read_at = end;
        }
        assert!(short, "a 400 KiB body must exceed the pending cap");
        assert_eq!(read_at, body.len());
        assert!(!hold.is_holding());
        assert_eq!(delivered, body);
    }

    #[test]
    fn a_kernel_without_the_module_says_so() {
        assert_eq!(
            dns_redirect_message(true, false),
            "This kernel does not include DNS redirect."
        );
    }

    #[test]
    fn an_ipv4_only_upstream_turns_ipv6_off_and_both_families_stay() {
        let surfshark = "\
[Interface]
Address = 10.14.0.2/16
[Peer]
AllowedIPs = 0.0.0.0/0
";
        assert_eq!(family_block(Some(surfshark), false, false), FamilyBlock::V6);
        let dual = "\
[Interface]
Address = 10.66.4.2/32, fc00:bbbb:bbbb:bb01::4:2/128
[Peer]
AllowedIPs = 0.0.0.0/0, ::/0
";
        assert_eq!(family_block(Some(dual), false, true), FamilyBlock::None);
        let v6_only = "\
[Interface]
Address = fc00:bbbb:bbbb:bb01::4:2/128
[Peer]
AllowedIPs = ::/0
";
        assert_eq!(family_block(Some(v6_only), false, true), FamilyBlock::V4);
        // AllowedIPs claims IPv6, but the tun has no IPv6 address, so block IPv6 to prevent bypass.
        let claimed = "\
[Interface]
Address = 10.0.0.2/32
[Peer]
AllowedIPs = ::/0
";
        assert_eq!(family_block(Some(claimed), false, false), FamilyBlock::V6);
        assert_eq!(family_block(Some(surfshark), true, false), FamilyBlock::V6);
        assert_eq!(family_block(None, true, false), FamilyBlock::V6);
        assert_eq!(family_block(None, false, false), FamilyBlock::V6);
        assert_eq!(
            family_block(Some("dev tun\nremote 203.0.113.5\n"), false, false),
            FamilyBlock::V6
        );
    }

    #[test]
    fn parses_wireguard_tun_shape_with_v4_v6_and_mtu() {
        let wg = "\
[Interface]
PrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
Address = 10.66.4.2/32, fc00:bbbb:bbbb:bb01::4:2/128
MTU = 1380
DNS = 10.64.0.1

[Peer]
PublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
Endpoint = 198.51.100.10:51820
AllowedIPs = 0.0.0.0/0, ::/0
";
        let shape = parse_tun_shape(Some(wg));
        assert_eq!(shape.v4_cidr, "10.66.4.2/32");
        assert_eq!(
            shape.v6_cidr.as_deref(),
            Some("fc00:bbbb:bbbb:bb01::4:2/128")
        );
        assert_eq!(shape.mtu, 1380);
        assert_eq!(extract_endpoint(wg), "198.51.100.10:51820");
    }

    #[test]
    fn stale_tun_hosts_are_the_addresses_the_new_tunnel_no_longer_owns() {
        let surfshark = "\
[Interface]
Address = 10.14.0.2/16
[Peer]
AllowedIPs = 0.0.0.0/0
";
        let stale = stale_tun_hosts("10.7.0.2/24", Some("10.14.0.2/16"), [surfshark]);
        assert_eq!(stale, vec!["10.14.0.2".to_owned()]);
        let back = stale_tun_hosts("10.14.0.2/16", Some("10.7.0.2/24"), [surfshark]);
        assert_eq!(back, vec!["10.7.0.2".to_owned()]);
        assert_eq!(
            stale_tun_hosts("10.7.0.2/24", None, std::iter::empty()),
            Vec::<String>::new()
        );
    }

    #[test]
    fn local_capture_defaults_when_no_tunnel_config() {
        let shape = parse_tun_shape(None);
        assert_eq!(shape.v4_cidr, TUN_ADDR);
        assert_eq!(shape.v6_cidr, None);
        assert_eq!(shape.mtu, 1280);
        assert_eq!(shape.dns_addr, DNS_ADDR);
    }

    #[tokio::test]
    async fn manual_stop_survives_reconfigure_and_on_demand_until_connect() {
        let dir = tempfile::tempdir().unwrap();
        let vpn = LinuxVpnController::new(dir.path().to_owned(), false);
        let meta = Arc::new(Mutex::new(LinuxNetMeta::default()));
        let (events, _) = broadcast::channel(1);
        let snapshot: Arc<dyn Fn() -> Vec<u8> + Send + Sync> = Arc::new(Vec::new);

        vpn.start(&meta, &events, Arc::clone(&snapshot)).unwrap();
        assert!(meta.lock().unwrap().running);
        vpn.stop(&meta, true).unwrap();
        assert_network_disabled();
        vpn.reconfigure_if_running(&meta, &events, Arc::clone(&snapshot));
        assert!(!vpn.start_on_demand(&meta, &events, Arc::clone(&snapshot), false));
        assert!(vpn.running.lock().unwrap().is_none());
        assert!(!meta.lock().unwrap().running);

        let restored = Arc::new(Mutex::new(LinuxNetMeta::default()));
        let saved = vpn.restore_persisted(&restored);
        assert!(!saved.running);
        assert!(restored.lock().unwrap().manual_disconnect);
        assert!(!vpn.start_on_demand(&restored, &events, Arc::clone(&snapshot), false));

        vpn.start(&restored, &events, snapshot).unwrap();
        assert!(restored.lock().unwrap().running);
        assert!(!restored.lock().unwrap().manual_disconnect);
        vpn.stop(&restored, false).unwrap();

        // A start can fail after the coordinator issues a generation but
        // before Linux installs a carrier. Stop still has to acknowledge it.
        let starting = submit_command(
            NetCommand {
                kind: "enable".to_owned(),
                tunnel_id: String::new(),
                target_request_id: String::new(),
                consent_granted: true,
            },
            vpn.monotonic_ms(),
            now_unix_ms(),
        )
        .unwrap();
        assert_ne!(starting.establish_generation, 0);
        vpn.stop(&restored, true).unwrap();
        assert_network_disabled();
    }
}
