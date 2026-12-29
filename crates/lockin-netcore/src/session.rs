use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};

use lockin_proto::commitment::v1::NetworkProtections;
use lockin_proto::network::v1::{
    BlockedRequests, BypassAttempt, BypassKind, FlowOutcome, NetworkHealth, NetworkMode,
    NetworkPolicy, QuicHandling, ResolverPolicy, Transport, UidByteCount, UidByteCounts,
    UnresolvedAction,
};

use crate::blocked_log::{BlockedDiag, BlockedLog, bypass_reason};
use crate::error::{Error, Result};
use crate::live::{LiveTunnel, PeerStats, PollSend, UpstreamRead};
use crate::names::{BlockReason, NameSet};
use crate::openvpn::{DecapsulatedPacket, OpenVpnStatus};
use crate::packet::ip_bytes;

/// One filtered packet. `Copy`, so the decision itself is not a heap buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketDecision {
    pub uid: u32,
    pub transport: Transport,
    pub destination_port: u32,
    pub outcome: FlowOutcome,
    pub bypass: BypassKind,
    pub egress: Egress,
}

/// Where an allowed or locally answered packet goes. Bytes live in the caller scratch buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Egress {
    Drop,
    Straight {
        len: usize,
    },
    Upstream {
        len: usize,
        endpoint: std::net::SocketAddr,
    },
    Inject {
        len: usize,
    },
    /// The UDP/53 query was consumed. [`Session::take_dns_forward`] has the
    /// question and the upstream the phone opens inside the tunnel.
    ForwardDns,
    /// IPv4 TCP or UDP the filter already allowed, for the physical forwarder.
    Relay {
        len: usize,
    },
    /// Permitted DNS for the configured resolver on the physical forwarder.
    /// Not the in-tunnel [`Egress::ForwardDns`] path.
    DirectDns,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DnsVerdict {
    Sink { len: usize },
    NxDomain { len: usize },
    Forward,
    ServFail { len: usize },
}

/// Manual blocks, rule blocks, and unsupported-browser blocks.
///
/// Manual blocks stay while accountability is paused. Rule blocks are cleared
/// by the level-off apply. Browser blocks stay stored and do not drop until
/// the level is above off.
#[derive(Default)]
pub(crate) struct UidBlocks {
    pub(crate) manual: HashSet<u32>,
    rules: HashSet<u32>,
    browsers: HashSet<u32>,
    paused: bool,
}

impl UidBlocks {
    pub(crate) fn contains(&self, uid: u32) -> bool {
        self.manual.contains(&uid)
            || self.rules.contains(&uid)
            || (!self.paused && self.browsers.contains(&uid))
    }

    pub(crate) fn rule_hit(&self, uid: u32) -> bool {
        self.rules.contains(&uid)
    }

    pub(crate) fn browser_hit(&self, uid: u32) -> bool {
        !self.paused && self.browsers.contains(&uid)
    }

    pub(crate) fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub(crate) fn set_browsers(&mut self, uids: &[u32]) {
        self.browsers.clear();
        self.browsers.extend(uids.iter().copied());
    }
}

pub struct SessionConfig {
    pub device_public_key: [u8; 32],
    pub protections: NetworkProtections,
    pub policy: NetworkPolicy,
}

pub struct Session {
    pub(crate) device_key: [u8; 32],
    pub(crate) protections: NetworkProtections,
    pub(crate) policy: NetworkPolicy,
    pub(crate) private_dns: crate::privacy::PrivateDns,
    pub(crate) names: NameSet,
    pub(crate) blocked_uids: UidBlocks,
    pub(crate) tunnels: BTreeMap<String, lockin_proto::network::v1::UpstreamTunnel>,
    pub(crate) live: Option<LiveTunnel>,
    /// Active Tor upstream id when Tor (not `WireGuard`) owns egress.
    pub(crate) tor_active_id: Option<String>,
    /// Active `OpenVPN` upstream id when `OpenVPN` (not WireGuard/Tor) owns egress.
    pub(crate) openvpn_active_id: Option<String>,
    /// Process Tor/Arti runtime. Shared across activate cycles.
    pub(crate) tor: Option<crate::tor::TorRuntime>,
    /// Process `OpenVPN` runtime. Shared across activate cycles.
    pub(crate) openvpn: Option<crate::openvpn::OpenVpnRuntime>,
    pub(crate) resolved: HashMap<IpAddr, Vec<Remembered>>,
    pub(crate) next_index: u32,
    pub(crate) last: Option<PacketDecision>,
    pub(crate) last_at: i64,
    pub(crate) sni: TextBuf,
    pub(crate) resolved_label: TextBuf,
    pub(crate) app_id: TextBuf,
    /// Linux display and desktop id for the packet currently being filtered.
    /// `app_id` stays the executable basename. Empty desktop id means none.
    pub(crate) attr: PacketAttr,
    pub(crate) dest_ip: [u8; 16],
    pub(crate) dest_ip_len: usize,
    pub(crate) last_bypass: Option<PlainBypass>,
    pub(crate) excluded_uids: HashSet<u32>,
    pub(crate) included_uids: HashSet<u32>,
    pub(crate) excluded_apps: HashSet<String>,
    pub(crate) included_apps: HashSet<String>,
    pub(crate) split_policy: Option<crate::split::SplitPolicy>,
    allow_names: NameSet,
    pub(crate) domain_allow: bool,
    pub(crate) lan_bypass: bool,
    pub(crate) hop_ids: Vec<String>,
    pub(crate) hop_live: Vec<LiveTunnel>,
    pub(crate) hop_side: Vec<u8>,
    pub(crate) active_chain: Option<crate::hop::HopChain>,
    pub(crate) staged_chain: Option<crate::hop::HopChain>,
    pub(crate) demand: crate::demand::Rules,
    uid_bytes: BTreeMap<u32, UidBytes>,
    pub(crate) route_cache: crate::route::RouteCache,
    pub(crate) policy_gen: u64,
    pub(crate) flow_uid: u32,
    pub(crate) flow_dest: Option<IpAddr>,
    pub(crate) flow_src_port: u16,
    pub(crate) flow_port: u16,
    pub(crate) flow_transport: Transport,
    pub(crate) flow_gen: u64,
    /// Uids whose DNS questions are sinkholed no matter the name.
    /// Unsupported-browser accountability. Paused with the browser uid blocks.
    dns_sink_uids: HashSet<u32>,
    /// Off while a commitment level above off is applied. Manual blocks ignore it.
    accountability_paused: bool,
    last_dns_uid: u32,
    last_dns_name: TextBuf,
    dns_wait: Vec<PendingDns>,
    next_dns_token: u64,
    dns_forward: Option<crate::dnsfwd::ForwardJob>,
    /// `None` leaves the historical straight-out path. `Some(false)` drops it.
    physical: Option<bool>,
    route_generation: (u64, u64),
    /// Handshake timestamp already reported. Not a route or DNS result.
    reported_handshake: Option<i64>,
    contact: ContactWatch,
    pending: Vec<SessionFact>,
    /// Revision `begin_hop` assigned when this session was activated. Zero is none.
    hop_revision: u64,
    /// Host VPN process UID (Android `Process.myUid()`), used to exempt Lock-In's
    /// own in-tunnel DoH/DoT sockets from third-party resolver leak blocking.
    pub(crate) own_uid: Option<u32>,
    /// Active pinned DoH/DoT `(ip, port)` endpoints opened by Lock-In's DNS forwarder.
    pub(crate) pinned_dns_targets: HashSet<(IpAddr, u16)>,
    /// Active TCP and QUIC (UDP/443) 5-tuples already permitted under
    /// `allowed_flows_gen` so live HTTPS/QUIC streams (e.g. `YouTube`) are not
    /// dropped mid-flight when a DNS TTL expires.
    pub(crate) allowed_flows: HashMap<AllowedFlowKey, AllowedFlow>,
    pub(crate) allowed_flows_gen: u64,
    pub(crate) blocked_log: BlockedLog,
    /// Split `ClientHello`s held until the name is known. Nothing here has been sealed.
    pub(crate) hello_holds: HashMap<HelloKey, HelloHold>,
    pub(crate) hello_order: VecDeque<HelloKey>,
    pub(crate) hello_gen: u64,
    /// Raw IP packets waiting to be sealed, in arrival order, after a hello is allowed.
    pub(crate) pending_seal: VecDeque<Vec<u8>>,
    /// TLS parser result for the packet being filtered. Unspecified means not set.
    pub(crate) parse_outcome: i32,
}

pub(crate) type AllowedFlowKey = (u32, u8, IpAddr, u16, u16);
#[derive(Default)]
pub(crate) struct AllowedFlow {
    pub expires_at: i64,
    /// Only a name read from this flow, never an IP-to-name guess.
    pub host: String,
    /// Process and desktop identity that earned this flow allowance.
    pub app_id: String,
    pub desktop_id: String,
}
pub(crate) type HelloKey = (u32, IpAddr, u16, u16);
pub(crate) const ALLOWED_FLOW_CAP: usize = 512;
pub(crate) const ALLOWED_FLOW_TTL_MS: i64 = 180_000;
pub(crate) const HELLO_HOLD_CAP: usize = 32;
pub(crate) const HELLO_HOLD_SEGMENTS: usize = 8;
pub(crate) const HELLO_HOLD_BYTES: usize = 16 * 1024;
pub(crate) const HELLO_HOLD_TIMEOUT_MS: i64 = 2_000;

/// One TCP flow waiting for the rest of a `ClientHello`. Packets are still the host's.
pub(crate) struct HelloHold {
    pub packets: Vec<Vec<u8>>,
    pub tls: Vec<u8>,
    pub next_seq: u32,
    pub started_ms: i64,
    pub app_id: String,
    pub attr: PacketAttr,
}
const MIN_TUNNEL_DNS_REMEMBER_SECS: u32 = 300;

/// Why the selected peer's endpoint host is looked up again. One attempt each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointTrigger {
    NetworkChange,
    PeerLost,
}

/// Whether a completed handshake is still the live contact fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ContactWatch {
    #[default]
    Quiet,
    Live,
}

/// One observation for the coordinator. Not a second status boolean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionFact {
    Handshake,
    PeerLost,
    PeerHistorical,
    ResolverReady,
    ResolverFailing,
}

impl SessionFact {
    fn kind(self) -> &'static str {
        match self {
            Self::Handshake => "handshake",
            Self::PeerLost => "peer_lost",
            Self::PeerHistorical => "peer_historical",
            Self::ResolverReady => "dns_ready",
            Self::ResolverFailing => "dns_failing",
        }
    }
}

pub(crate) struct Remembered {
    pub name: String,
    pub expires_at_unix_ms: i64,
}

struct PendingDns {
    token: u64,
    id: u16,
    packet: Vec<u8>,
    at_unix_ms: i64,
}

const DNS_WAIT_CAP: usize = 256;
const DNS_WAIT_TTL_MS: i64 = 15_000;

pub(crate) struct TextBuf {
    buf: [u8; 256],
    len: usize,
}

pub(crate) struct PlainBypass {
    at: i64,
    app: TextBuf,
    kind: BypassKind,
    ip: [u8; 16],
    ip_len: usize,
    port: u32,
}

/// `DoH` name already pinned in `dnsfwd` to `94.140.14.14`. Not plaintext and not an ISP resolver.
pub const LOCAL_DIRECT_DOH: &str = "https://dns.adguard-dns.com/dns-query";

/// The one forwarder a fresh local session ships with.
#[must_use]
pub fn local_direct_forwarders() -> Vec<String> {
    vec![LOCAL_DIRECT_DOH.to_owned()]
}

/// Full-VPN policy opened for the local session. The resolver list is [`LOCAL_DIRECT_DOH`].
#[must_use]
pub fn full_vpn_policy() -> NetworkPolicy {
    NetworkPolicy {
        mode: i32::from(NetworkMode::FullVpn),
        unresolved: i32::from(UnresolvedAction::Inspect),
        quic: i32::from(QuicHandling::ParseInitial),
        resolver: Some(ResolverPolicy {
            forwarders: local_direct_forwarders(),
            sinkhole_address: "203.0.113.10".to_owned(),
            max_ttl_seconds: 30,
        }),
        ..NetworkPolicy::default()
    }
}

/// Display facts for one Linux packet. Policy still matches `binary_name` and `desktop_id`.
#[derive(Debug, Clone, Default)]
pub struct PacketAttr {
    pub binary_name: String,
    pub desktop_id: String,
    pub attribution_kind: i32,
    pub display_name: String,
    pub safe_target: String,
    pub icon_key: String,
}

const DNS_ONLY_REASON: &str = "SNI and per-app blocking are not available";
const HANDSHAKE_REASON: &str = "upstream has no completed handshake";

impl Session {
    /// Stores Linux attribution for the next packets until replaced.
    ///
    /// `binary_name` is the executable name. `desktop_id` is a second policy key
    /// and is not a replacement. Display strings are labels only.
    pub fn note_packet_attribution(&mut self, attr: PacketAttr) {
        if self.attr.binary_name != attr.binary_name || self.attr.desktop_id != attr.desktop_id {
            self.flow_dest = None;
        }
        self.attr = attr;
    }

    pub(crate) fn set_packet_app(&mut self, app_id: &str) {
        if self.app_id.as_str() != app_id {
            // One UID may have different app rules. Recheck the flow's name.
            self.flow_dest = None;
            self.app_id.set(app_id);
        }
    }

    /// `device_public_key` is the caller's device key. This crate never holds the private half.
    #[must_use]
    pub fn open(config: SessionConfig) -> Self {
        let mut session = Self {
            device_key: config.device_public_key,
            protections: config.protections,
            policy: config.policy,
            private_dns: crate::privacy::PrivateDns::default(),
            names: NameSet::default(),
            blocked_uids: UidBlocks::default(),
            tunnels: BTreeMap::new(),
            live: None,
            tor_active_id: None,
            openvpn_active_id: None,
            tor: None,
            openvpn: None,
            resolved: HashMap::new(),
            next_index: 1,
            last: None,
            last_at: 0,
            sni: TextBuf::new(),
            resolved_label: TextBuf::new(),
            app_id: TextBuf::new(),
            attr: PacketAttr::default(),
            dest_ip: [0; 16],
            dest_ip_len: 0,
            last_bypass: None,
            excluded_uids: HashSet::new(),
            included_uids: HashSet::new(),
            excluded_apps: HashSet::new(),
            included_apps: HashSet::new(),
            split_policy: None,
            allow_names: NameSet::default(),
            domain_allow: false,
            lan_bypass: false,
            hop_ids: Vec::new(),
            hop_live: Vec::new(),
            hop_side: Vec::new(),
            active_chain: None,
            staged_chain: None,
            demand: crate::demand::Rules::default(),
            uid_bytes: BTreeMap::new(),
            route_cache: crate::route::RouteCache::default(),
            policy_gen: 0,
            flow_uid: 0,
            flow_dest: None,
            flow_src_port: 0,
            flow_port: 0,
            flow_transport: Transport::Unspecified,
            flow_gen: 0,
            dns_sink_uids: HashSet::new(),
            accountability_paused: false,
            last_dns_uid: 0,
            last_dns_name: TextBuf::new(),
            dns_wait: Vec::new(),
            next_dns_token: 1,
            dns_forward: None,
            physical: None,
            route_generation: (0, 0),
            reported_handshake: None,
            contact: ContactWatch::Quiet,
            pending: Vec::new(),
            hop_revision: 0,
            own_uid: None,
            pinned_dns_targets: HashSet::new(),
            allowed_flows: HashMap::new(),
            allowed_flows_gen: 0,
            blocked_log: BlockedLog::default(),
            hello_holds: HashMap::new(),
            hello_order: VecDeque::new(),
            hello_gen: 0,
            pending_seal: VecDeque::new(),
            parse_outcome: 0,
        };
        session.sync_pinned_dns_targets();
        session
    }

    /// Registers the VPN host process UID so Lock-In's own in-tunnel DNS
    /// forwarder sockets are never dropped as third-party DoH/DoT leaks.
    pub fn set_own_uid(&mut self, uid: u32) {
        self.own_uid = Some(uid);
    }

    /// Forces an immediate `WireGuard` handshake initiation on the next `poll()`,
    /// used after underlay network switches or UDP socket rebinds.
    pub fn force_handshake(&mut self) {
        if let Some(live) = self.live.as_mut() {
            live.force_handshake();
        }
    }

    /// Records the revision `begin_hop` assigned to the profile just activated.
    pub fn note_hop(&mut self, revision: u64) {
        self.hop_revision = revision;
    }

    /// Revision stored for the activated profile. Zero means none was stamped.
    #[must_use]
    pub fn hop_revision(&self) -> u64 {
        self.hop_revision
    }

    /// Copies observed egress and route usability from a coordinator snapshot.
    /// Does not change the coordinator.
    pub fn note_runtime(&mut self, state: &lockin_proto::network::v1::NetworkRuntimeState) {
        let physical = Some(crate::forward::admit(state));
        let generation = (state.session_epoch, state.resource_generation);
        if self.physical != physical || self.route_generation != generation {
            self.physical = physical;
            self.route_generation = generation;
            // Do not splice packets from the old carrier into a replacement flow.
            self.policy_changed();
            self.sync_hello_gen();
        }
    }

    pub(crate) fn physical_forward(&self) -> Option<bool> {
        self.physical
    }

    pub(crate) fn policy_changed(&mut self) {
        self.policy_gen = self.policy_gen.wrapping_add(1);
    }

    pub fn set_policy(&mut self, mut policy: NetworkPolicy) {
        if let Some(id) = self.tor_active_id.as_ref() {
            policy.active_upstream_id.clone_from(id);
        } else if let Some(live) = &self.live {
            policy.active_upstream_id.clone_from(&live.id);
        }
        self.policy = policy;
        self.sync_pinned_dns_targets();
        self.policy_changed();
    }

    fn sync_pinned_dns_targets(&mut self) {
        self.pinned_dns_targets.clear();
        for &(octets, _) in &[
            ([94, 140, 14, 14], "dns.adguard-dns.com"),
            ([94, 140, 15, 15], "dns.adguard-dns.com"),
            ([1, 1, 1, 1], "cloudflare-dns.com"),
            ([1, 0, 0, 1], "cloudflare-dns.com"),
            ([9, 9, 9, 9], "dns.quad9.net"),
            ([149, 112, 112, 112], "dns.quad9.net"),
        ] {
            self.pinned_dns_targets.insert((IpAddr::from(octets), 443));
        }
        let pins: Vec<crate::dnsfwd::Pin> = self
            .forwarders()
            .iter()
            .filter_map(|item| crate::dnsfwd::pin(item))
            .collect();
        for pin in pins {
            let port = pin.port();
            self.pinned_dns_targets.insert((pin.ip(), port));
            if let Some(alt) = pin.fallback_ip() {
                self.pinned_dns_targets.insert((alt, port));
            }
        }
    }

    /// Tor/Arti runtime, creating a stopped default if needed.
    pub fn tor_runtime_mut(&mut self) -> &mut crate::tor::TorRuntime {
        let hop_revision = self.hop_revision;
        self.tor.get_or_insert_with(|| {
            crate::tor::TorRuntime::new(crate::tor::TorConfig::default(), 1, hop_revision)
        })
    }

    #[must_use]
    pub fn tor_runtime(&self) -> Option<&crate::tor::TorRuntime> {
        self.tor.as_ref()
    }

    #[must_use]
    pub fn tor_active(&self) -> bool {
        self.tor_active_id.is_some()
    }

    /// `OpenVPN` runtime, creating a stopped default if needed.
    ///
    /// # Panics
    ///
    /// This cannot panic after the default runtime has been inserted below.
    pub fn openvpn_runtime_mut(&mut self) -> &mut crate::openvpn::OpenVpnRuntime {
        if self.openvpn.is_none() {
            self.openvpn = Some(crate::openvpn::OpenVpnRuntime::new(1, self.hop_revision));
        }
        self.openvpn.as_mut().expect("just inserted")
    }

    #[must_use]
    pub fn openvpn_runtime(&self) -> Option<&crate::openvpn::OpenVpnRuntime> {
        self.openvpn.as_ref()
    }

    #[must_use]
    pub fn openvpn_active(&self) -> bool {
        self.openvpn_active_id.is_some()
    }

    pub fn set_protections(&mut self, protections: NetworkProtections) {
        self.protections = protections;
        self.policy_changed();
    }

    #[must_use]
    pub fn policy(&self) -> &NetworkPolicy {
        &self.policy
    }

    /// Monotonic policy generation counter; increments whenever blocklists, app rules,
    /// domain allowlist, or mode change.
    #[must_use]
    pub fn policy_gen(&self) -> u64 {
        self.policy_gen
    }

    /// True when a split TCP `ClientHello` for `uid` and `packet`'s 4-tuple is currently
    /// held waiting for remaining handshake bytes.
    #[must_use]
    pub fn has_hello_hold(&self, uid: u32, packet: &[u8]) -> bool {
        let Some(view) = crate::packet::parse(packet) else {
            return false;
        };
        if view.transport != lockin_proto::network::v1::Transport::Tcp {
            return false;
        }
        self.hello_holds
            .contains_key(&(uid, view.dest, view.src_port, view.dst_port))
    }

    #[must_use]
    pub fn protections(&self) -> &NetworkProtections {
        &self.protections
    }

    pub fn block_name(&mut self, name: &str) {
        self.names.block(name);
        self.policy_changed();
    }

    pub fn unblock_name(&mut self, name: &str) {
        self.names.unblock(name);
        self.policy_changed();
    }

    /// Replaces host-rule names. Tunnels, counters, and manual blocks stay.
    pub fn replace_rule_names(&mut self, blocks: &[String], exceptions: &[String]) {
        self.names.replace_rules(blocks, exceptions);
        self.policy_changed();
    }

    /// Per-app host allow suffixes (e.g. Namida + `YouTube`). Empty hosts clears the app.
    pub fn set_app_host_allow(&mut self, app_id: &str, hosts: &[String]) {
        self.names.set_app_allow(app_id, hosts);
        self.policy_changed();
    }

    /// Replaces mapped site-list indexes. Rule names stay the explicit host keys.
    pub fn install_lists(&mut self, lists: Vec<(crate::names::HostIndex, Vec<String>)>) {
        self.names.install_lists(lists);
        self.policy_changed();
    }

    /// Replaces mapped site-list indexes along with their slugs for block attribution.
    pub fn install_named_lists(
        &mut self,
        lists: Vec<(String, crate::names::HostIndex, Vec<String>)>,
    ) {
        self.names.install_named_lists(lists);
        self.policy_changed();
    }

    /// Replaces user-approved domain allow overrides (`(host, app_id)` pairs).
    /// Empty `app_id` allows the domain from any app; non-empty restricts it to that app.
    pub fn set_allowed_hosts(&mut self, entries: &[(String, String)]) {
        self.names.set_allowed_hosts(entries);
        self.policy_changed();
    }

    /// Snapshot of grouped blocked network requests recorded in this session, newest first.
    #[must_use]
    pub fn blocked_requests(&self) -> BlockedRequests {
        self.blocked_log.snapshot()
    }

    /// Distinct blocked request entries recorded in this session.
    #[must_use]
    pub fn blocked_request_count(&self) -> u32 {
        self.blocked_log.len()
    }

    /// Clears recorded blocked requests.
    pub fn clear_blocked_requests(&mut self) {
        self.blocked_log.clear();
    }

    /// Replaces the in-memory blocked log with a saved snapshot.
    pub fn restore_blocked_requests(&mut self, snapshot: BlockedRequests) {
        self.blocked_log.restore(snapshot);
    }

    /// Sets the resolver sink address. An empty address leaves the current one.
    pub fn set_sinkhole(&mut self, address: &str) {
        if address.is_empty() {
            return;
        }
        let resolver = self.policy.resolver.get_or_insert_with(Default::default);
        address.clone_into(&mut resolver.sinkhole_address);
        self.policy_changed();
    }

    #[must_use]
    pub fn last_decision(&self) -> Option<PacketDecision> {
        self.last
    }

    #[must_use]
    pub fn name_blocked(&self, name: &str) -> bool {
        self.names.blocked(name)
    }

    #[must_use]
    pub fn name_blocked_for(&self, app_id: &str, name: &str) -> bool {
        self.names.blocked_for(app_id, name)
    }

    /// Replaces unsupported-browser DNS sinks and their packet blocks.
    ///
    /// The same uids are the browser provenance. A manual `block_uid` stays.
    /// While accountability is paused the stored set does not sink or drop.
    pub fn set_dns_sink_uids(&mut self, uids: &[u32]) {
        self.dns_sink_uids.clear();
        self.dns_sink_uids.extend(uids.iter().copied());
        self.blocked_uids.set_browsers(uids);
        self.policy_changed();
    }

    /// Pauses rule-derived and unsupported-browser enforcement.
    ///
    /// Manual blocks stay. The stored browser set and DNS sink stay, so a
    /// later level above off enforces them again without a rescan.
    pub fn set_accountability_paused(&mut self, paused: bool) {
        if self.accountability_paused == paused {
            return;
        }
        self.accountability_paused = paused;
        self.blocked_uids.set_paused(paused);
        self.policy_changed();
    }

    /// The question name from the last DNS packet, if that packet had one.
    #[must_use]
    pub fn last_dns(&self) -> Option<(u32, &str)> {
        let name = self.last_dns_name.as_str();
        if name.is_empty() {
            None
        } else {
            Some((self.last_dns_uid, name))
        }
    }

    pub(crate) fn note_dns_question(&mut self, uid: u32, name: &str) {
        self.last_dns_uid = uid;
        self.last_dns_name.set(name);
    }

    pub(crate) fn clear_dns_question(&mut self) {
        self.last_dns_uid = 0;
        self.last_dns_name.clear();
    }

    pub(crate) fn dns_sunk(&self, uid: u32) -> bool {
        !self.accountability_paused && self.dns_sink_uids.contains(&uid)
    }

    /// A companion or per-app allow covers this lookup, so DNS must be forwarded.
    ///
    /// Manual blocks never open. An empty app id (system resolver) opens when any
    /// companion allow covers the name; the later connection still requires that app.
    pub(crate) fn dns_allow_open(&self, name: &str) -> bool {
        let app = self.app_id.as_str();
        if self.names.block_reason_for(app, name) == Some(BlockReason::Manual) {
            return false;
        }
        if app.is_empty() {
            self.names.app_allow_covers(name)
        } else {
            self.names.allow_hit(app, name)
        }
    }

    /// Sink this DNS name. A matching companion allow beats an unknown-browser uid sink.
    pub(crate) fn dns_name_blocked(&self, uid: u32, name: &str) -> bool {
        if self.dns_allow_open(name) {
            return false;
        }
        if self.dns_sunk(uid) {
            return true;
        }
        self.names.blocked_for(self.app_id.as_str(), name)
    }

    /// Sink a TUN DNS packet.
    ///
    /// In Full VPN mode (when `filter_full` enforces per-app on every TCP/UDP/QUIC
    /// connection via `resolved` and SNI), forward DNS for any host covered by a
    /// companion or per-app allow regardless of the querying app so shared OS DNS
    /// caches (Android `netd`) are never poisoned with the sinkhole IP for the
    /// allowed app. Manual blocks still sinkhole. In DNS-only or Tor modes, keep
    /// per-app DNS blocking.
    pub(crate) fn dns_packet_blocked(&self, uid: u32, name: &str) -> bool {
        if self.running_mode() == NetworkMode::FullVpn
            && !self.tor_active()
            && !self.tor_hop_outer()
        {
            if self.names.block_reason_for(self.app_id.as_str(), name) == Some(BlockReason::Manual)
            {
                return true;
            }
            if self.names.app_allow_covers(name) {
                return false;
            }
        }
        self.dns_name_blocked(uid, name)
    }

    /// TTL for a local sinkhole reply. Zero when a companion or per-app allow covers
    /// the host so shared OS DNS caches do not serve the sinkhole to the allowed app.
    pub(crate) fn local_dns_ttl(&self, name: Option<&str>) -> u32 {
        if name.is_some_and(|n| self.names.app_allow_covers(n)) {
            0
        } else {
            crate::dnsmsg::ttl_seconds(self.max_ttl())
        }
    }

    pub fn block_uid(&mut self, uid: u32) {
        self.blocked_uids.manual.insert(uid);
        self.policy_changed();
    }

    pub fn unblock_uid(&mut self, uid: u32) {
        self.blocked_uids.manual.remove(&uid);
        self.policy_changed();
    }

    /// Replaces uids that come from app block rules. Manual blocks stay.
    pub fn set_rule_uids(&mut self, uids: &[u32]) {
        self.blocked_uids.rules.clear();
        self.blocked_uids.rules.extend(uids.iter().copied());
        self.policy_changed();
    }

    /// Sends this uid straight out. Lockdown drops it instead.
    pub fn exclude_uid(&mut self, uid: u32) {
        self.excluded_uids.insert(uid);
        self.policy_changed();
    }

    pub fn unexclude_uid(&mut self, uid: u32) {
        self.excluded_uids.remove(&uid);
        self.policy_changed();
    }

    /// Replaces the exclude set. Does not change the block list.
    pub fn set_excluded_uids(&mut self, uids: &[u32]) {
        self.excluded_uids.clear();
        self.excluded_uids.extend(uids.iter().copied());
        self.policy_changed();
    }

    /// A non-empty set is include-only: every other uid is excluded.
    /// A uid in both sets stays excluded.
    pub fn set_included_uids(&mut self, uids: &[u32]) {
        self.included_uids.clear();
        self.included_uids.extend(uids.iter().copied());
        self.policy_changed();
    }

    /// Replaces the excluded app-ID set (lowercased binary/package names for Linux desktop split).
    pub fn set_excluded_apps(&mut self, apps: &[String]) {
        self.excluded_apps.clear();
        self.excluded_apps.extend(
            apps.iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty()),
        );
        self.policy_changed();
    }

    /// Replaces the included app-ID set (include-only mode for Linux desktop split).
    /// An app in both sets stays excluded.
    pub fn set_included_apps(&mut self, apps: &[String]) {
        self.included_apps.clear();
        self.included_apps.extend(
            apps.iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty()),
        );
        self.policy_changed();
    }

    /// Sets split tunneling policy.
    pub fn set_split_policy(&mut self, policy: crate::split::SplitPolicy) {
        self.split_policy = Some(policy);
        self.policy_changed();
    }

    /// Returns active split tunneling policy if configured.
    #[must_use]
    pub fn split_policy(&self) -> Option<&crate::split::SplitPolicy> {
        self.split_policy.as_ref()
    }

    /// Clears active split tunneling policy.
    pub fn clear_split_policy(&mut self) {
        self.split_policy = None;
        self.policy_changed();
    }

    pub(crate) fn uid_excluded(&self, uid: u32) -> bool {
        if self.excluded_uids.contains(&uid) {
            return true;
        }
        let app = self.app_id.as_str().trim().to_ascii_lowercase();
        if !app.is_empty() && self.excluded_apps.contains(&app) {
            return true;
        }
        if !self.included_uids.is_empty() && !self.included_uids.contains(&uid) {
            return true;
        }
        if !self.included_apps.is_empty() && (app.is_empty() || !self.included_apps.contains(&app))
        {
            return true;
        }
        false
    }

    /// Evaluates a raw DNS wire query (UDP/TCP payload without IP/UDP headers) against
    /// Lock-In's active DNS/site-list/host-rule/per-app allowlist policy and logs blocked
    /// hits into [`BlockedLog`].
    ///
    /// Returns `Some(reply_bytes)` when blocked (local sinkhole / NXDOMAIN reply), or
    /// `None` when allowed (caller should forward upstream).
    pub fn evaluate_dns_wire(
        &mut self,
        uid: u32,
        app_id: &str,
        query: &[u8],
        now_unix_ms: i64,
    ) -> Option<Vec<u8>> {
        self.set_packet_app(app_id);
        let parsed = crate::dnsmsg::question(query)?;
        let name = parsed.name()?;
        let blocked = self.dns_name_blocked(uid, name)
            || (self.domain_allow && !self.allow_names.blocked(name));
        if !blocked {
            return None;
        }
        let reason =
            self.describe_block_reason(uid, name, true, Transport::Udp, BypassKind::Unspecified);
        self.blocked_log.record(
            name,
            &[],
            53,
            uid,
            app_id,
            Transport::Udp,
            FlowOutcome::Blocked,
            BypassKind::Unspecified,
            reason,
            now_unix_ms,
            true,
            self.blocked_diag(None, now_unix_ms),
        );
        let mut out = [0_u8; 512];
        let written = crate::dnsmsg::write_local(
            query,
            &parsed,
            self.sink_ip(),
            self.local_dns_ttl(Some(name)),
            &mut out,
        )
        .ok()?;
        Some(out[..written.len].to_vec())
    }

    /// Does not clear the block list or the allow list.
    pub fn set_domain_allow_mode(&mut self, enabled: bool) {
        self.domain_allow = enabled;
        self.policy_changed();
    }

    pub fn allow_name(&mut self, name: &str) {
        self.allow_names.block(name);
        self.policy_changed();
    }

    pub fn unallow_name(&mut self, name: &str) {
        self.allow_names.unblock(name);
        self.policy_changed();
    }

    /// Replaces the allow list. Does not clear the block list.
    pub fn set_allow_names(&mut self, names: &[String]) {
        self.allow_names = NameSet::default();
        for name in names {
            self.allow_names.block(name);
        }
        self.policy_changed();
    }

    pub fn set_lan_bypass(&mut self, enabled: bool) {
        self.lan_bypass = enabled;
        self.policy_changed();
    }

    #[must_use]
    pub fn uid_byte_counts(&self) -> UidByteCounts {
        UidByteCounts {
            counts: self
                .uid_bytes
                .iter()
                .map(|(&uid, row)| UidByteCount {
                    uid,
                    allowed_bytes: row.allowed,
                    dropped_bytes: row.dropped,
                })
                .collect(),
        }
    }

    pub(crate) fn domain_denied(&self) -> bool {
        self.domain_name_denied(self.sni.as_str())
            || self.domain_name_denied(self.resolved_label.as_str())
    }

    pub(crate) fn domain_name_denied(&self, name: &str) -> bool {
        self.domain_allow && !label_allowed(&self.allow_names, name)
    }

    pub(crate) fn counted(&mut self, decision: PacketDecision, bytes: usize) -> PacketDecision {
        let row = self.uid_bytes.entry(decision.uid).or_default();
        let count = u64::try_from(bytes).unwrap_or(u64::MAX);
        if matches!(decision.egress, Egress::Drop) {
            row.dropped = row.dropped.saturating_add(count);
        } else {
            row.allowed = row.allowed.saturating_add(count);
        }
        decision
    }

    #[must_use]
    pub fn active_id(&self) -> Option<&str> {
        self.tor_active_id
            .as_deref()
            .or(self.openvpn_active_id.as_deref())
            .or_else(|| self.live.as_ref().map(|live| live.id.as_str()))
    }

    #[must_use]
    pub fn active_peer_index(&self) -> Option<usize> {
        self.live.as_ref().map(LiveTunnel::active_index)
    }

    /// The effective MTU for the virtual TUN interface.
    #[must_use]
    pub fn effective_mtu(&self) -> u16 {
        self.live.as_ref().map_or(1420, |l| l.mtu)
    }

    /// The selected peer's endpoint host, when that endpoint was a name.
    #[must_use]
    pub fn selected_endpoint_host(&self) -> Option<String> {
        self.live.as_ref().and_then(LiveTunnel::selected_host)
    }

    /// The selected peer's endpoint port, if configured.
    #[must_use]
    pub fn selected_endpoint_port(&self) -> Option<u16> {
        self.live.as_ref().and_then(LiveTunnel::selected_port)
    }

    /// Stages a resolved endpoint address for handshake verification.
    pub fn stage_endpoint(&mut self, addr: SocketAddr) -> bool {
        let Some(live) = self.live.as_mut() else {
            return false;
        };
        live.stage_endpoint(addr)
    }

    /// Asynchronously resolves an endpoint `host:port`.
    /// Returns `Some(SocketAddr)` if resolution succeeds, or `None` if resolution fails.
    pub async fn resolve_endpoint_async(host: &str, port: u16) -> Option<SocketAddr> {
        let addr_str = format!("{host}:{port}");
        if let Ok(addrs) = tokio::net::lookup_host(&addr_str).await {
            let mut chosen = None;
            for addr in addrs {
                if addr.is_ipv4() {
                    chosen = Some(addr);
                    break;
                }
                if chosen.is_none() {
                    chosen = Some(addr);
                }
            }
            chosen
        } else {
            tracing::warn!(
                event = "LOCKIN_ENDPOINT_RESOLVE",
                outcome = "error",
                reason = "lookup_failed",
                "selected upstream endpoint lookup failed"
            );
            None
        }
    }

    /// Spawns an asynchronous background re-resolution task for the selected peer.
    /// Does not block the TUN pump thread.
    #[must_use]
    pub fn spawn_resolve_endpoint(&self) -> Option<tokio::task::JoinHandle<Option<SocketAddr>>> {
        let host = self.selected_endpoint_host()?;
        let port = self.selected_endpoint_port().unwrap_or(51820);
        Some(tokio::spawn(async move {
            Self::resolve_endpoint_async(&host, port).await
        }))
    }

    /// One lookup after a network change or a lost handshake.
    ///
    /// A numeric endpoint is not looked up. Failure leaves the socket address,
    /// the selected peer, and any coordinator route or egress untouched.
    pub fn refresh_endpoint(
        &mut self,
        trigger: EndpointTrigger,
        lookup: impl FnOnce(&str) -> Option<IpAddr>,
    ) -> bool {
        match trigger {
            EndpointTrigger::NetworkChange | EndpointTrigger::PeerLost => {}
        }
        let Some(live) = self.live.as_mut() else {
            return false;
        };
        live.refresh_selected(lookup)
    }

    /// Stores a resolved address on the selected peer. A numeric endpoint is unchanged.
    ///
    /// # Errors
    ///
    /// [`Error::NoEndpoint`] when no peer is live or the selected endpoint is numeric.
    pub fn set_selected_address(&mut self, ip: IpAddr) -> Result<()> {
        let live = self.live.as_mut().ok_or(Error::NoEndpoint)?;
        if live.set_selected_address(ip) {
            Ok(())
        } else {
            Err(Error::NoEndpoint)
        }
    }

    #[must_use]
    pub fn peer_stats(&self) -> Vec<PeerStats> {
        self.live.as_ref().map_or_default(LiveTunnel::stats)
    }

    #[must_use]
    pub(crate) fn running_mode(&self) -> NetworkMode {
        self.private_dns.running(self.policy.mode())
    }

    /// `upstream_connected` is a completed boringtun handshake inside 180 seconds.
    /// It is not resolver health and it is not a usable route.
    #[must_use]
    pub fn health(&self, now_unix_ms: i64) -> NetworkHealth {
        let mode = self.running_mode();
        let tor_up = self.tor_active_id.is_some()
            && self
                .tor
                .as_ref()
                .is_some_and(crate::tor::TorRuntime::is_ready);
        let openvpn_up = self.openvpn_active_id.is_some()
            && self
                .openvpn
                .as_ref()
                .is_some_and(crate::openvpn::OpenVpnRuntime::is_ready);
        let live = tor_up
            || openvpn_up
            || self
                .live
                .as_ref()
                .is_some_and(|tunnel| tunnel.handshake_live(now_unix_ms));
        let degraded_reason = match mode {
            NetworkMode::DnsOnly => DNS_ONLY_REASON.to_owned(),
            NetworkMode::FullVpn if self.tor_active_id.is_some() && !tor_up => {
                "tor upstream is not ready".to_owned()
            }
            NetworkMode::FullVpn if self.openvpn_active_id.is_some() && !openvpn_up => {
                "openvpn upstream is not ready".to_owned()
            }
            NetworkMode::FullVpn if self.live.is_some() && !live => HANDSHAKE_REASON.to_owned(),
            _ => String::new(),
        };
        NetworkHealth {
            running_mode: i32::from(mode),
            upstream_connected: live,
            last_handshake_unix_ms: self.live.as_ref().map_or(0, LiveTunnel::last_handshake),
            degraded_reason,
        }
    }

    /// Handshake, DNS, and encapsulate facts queued since the last take.
    /// A handshake does not enqueue resolver health or a verified route.
    #[must_use]
    pub fn take_facts(&mut self, now_unix_ms: i64) -> Vec<String> {
        self.observe_contact(now_unix_ms);
        self.pending
            .drain(..)
            .map(SessionFact::kind)
            .map(str::to_owned)
            .collect()
    }

    pub(crate) fn push_fact(&mut self, fact: SessionFact) {
        if self.pending.last() == Some(&fact) {
            return;
        }
        if self.pending.len() == 8 {
            self.pending.remove(0);
        }
        self.pending.push(fact);
    }

    /// Fresh handshake, expiry, or a dropped tunnel. Does not read DNS or a route probe.
    fn observe_contact(&mut self, now_unix_ms: i64) {
        let tor_up = self.tor_active_id.is_some()
            && self
                .tor
                .as_ref()
                .is_some_and(crate::tor::TorRuntime::is_ready);
        let openvpn_up = self.openvpn_active_id.is_some()
            && self
                .openvpn
                .as_ref()
                .is_some_and(crate::openvpn::OpenVpnRuntime::is_ready);
        let tunnel_up =
            self.live.is_some() || self.tor_active_id.is_some() || self.openvpn_active_id.is_some();
        if self.tor_active_id.is_some() || self.openvpn_active_id.is_some() {
            let ready = tor_up || openvpn_up;
            if ready && self.contact != ContactWatch::Live {
                self.contact = ContactWatch::Live;
                self.push_fact(SessionFact::Handshake);
                if tor_up {
                    self.push_fact(SessionFact::ResolverReady);
                }
                return;
            }
            if self.contact == ContactWatch::Live && !ready {
                self.contact = ContactWatch::Quiet;
                self.push_fact(if tunnel_up {
                    SessionFact::PeerLost
                } else {
                    SessionFact::PeerHistorical
                });
            }
            return;
        }
        let handshake = self
            .live
            .as_ref()
            .is_some_and(|tunnel| tunnel.handshake_live(now_unix_ms));
        let at = self.live.as_ref().map_or(0, LiveTunnel::last_handshake);
        if handshake && at != 0 && self.reported_handshake != Some(at) {
            self.reported_handshake = Some(at);
            self.contact = ContactWatch::Live;
            self.push_fact(SessionFact::Handshake);
            return;
        }
        if self.contact != ContactWatch::Live {
            return;
        }
        if !tunnel_up {
            self.contact = ContactWatch::Quiet;
            self.reported_handshake = None;
            self.push_fact(SessionFact::PeerHistorical);
            return;
        }
        if !handshake {
            self.contact = ContactWatch::Quiet;
            self.reported_handshake = None;
            self.push_fact(SessionFact::PeerLost);
        }
    }

    #[must_use]
    pub fn next_wakeup_unix_ms(&self, now_unix_ms: i64) -> Option<i64> {
        self.live
            .as_ref()
            .and_then(|tunnel| tunnel.next_wakeup(now_unix_ms))
    }

    /// Writes the next handshake or keepalive the caller should transmit.
    ///
    /// # Errors
    ///
    /// [`Error::ShortBuffer`] when `scratch` is smaller than a handshake.
    /// [`Error::NoEndpoint`] when the active peer has no address yet.
    pub fn poll(&mut self, now_unix_ms: i64, scratch: &mut [u8]) -> Result<PollSend> {
        self.sync_hello_gen();
        let now = std::time::Instant::now();

        let vpn_over_tor = self
            .active_chain
            .as_ref()
            .is_some_and(crate::hop::HopChain::vpn_over_tor);
        if vpn_over_tor {
            let chain = self.active_chain.as_mut().ok_or(Error::NoEndpoint)?;
            return chain.poll_openvpn_through_tor();
        }

        // Tor as the outer hop: guard TCP rides the inner tunnel. Do not fall
        // through to the active clearnet tunnel when that chain is installed.
        let tor_chain = self
            .active_chain
            .as_ref()
            .is_some_and(crate::hop::HopChain::tor_outer);
        if tor_chain {
            let chain = self.active_chain.as_mut().ok_or(Error::NoEndpoint)?;
            let sent = chain.poll_guard(now_unix_ms, scratch)?;
            self.observe_contact(now_unix_ms);
            return Ok(sent);
        }

        // Handle OpenVPN active upstream: drive handshake and emit handshake packets
        if let Some(openvpn) = self.openvpn.as_mut()
            && openvpn.session_mut().is_some()
        {
            // Drive handshake if not yet ready
            if !openvpn.is_ready() {
                openvpn.poll_handshake(now)?;

                // Emit any pending handshake packets
                if let Some(pkt) = openvpn.take_outbound_handshake() {
                    if scratch.len() < pkt.bytes.len() {
                        return Err(Error::ShortBuffer);
                    }
                    scratch[..pkt.bytes.len()].copy_from_slice(&pkt.bytes);
                    return Ok(PollSend::Datagram {
                        len: pkt.bytes.len(),
                        endpoint: pkt.endpoint,
                    });
                }

                // If handshake not ready yet, return Idle to be polled again
                if !openvpn.is_ready() {
                    return Ok(PollSend::Idle);
                }
            }

            // Handshake complete, data channel established
            // WireGuard-style fast path will handle data packets
        }

        if !self.pending_seal.is_empty()
            && self.encrypted_tunnel_live(now_unix_ms)
            && let Some(sent) = self.take_pending_seal(now_unix_ms, scratch)?
        {
            self.observe_contact(now_unix_ms);
            return Ok(sent);
        }

        let polled = match self.live.as_mut() {
            Some(tunnel) => tunnel.poll(now_unix_ms, scratch),
            None => Ok(PollSend::Idle),
        };
        self.observe_contact(now_unix_ms);
        polled
    }

    /// Feeds one datagram from the active upstream.
    ///
    /// # Errors
    ///
    /// [`Error::NoEndpoint`] when no upstream is active.
    /// [`Error::ShortBuffer`] when `scratch` cannot hold the datagram.
    pub fn receive_upstream(
        &mut self,
        from: std::net::SocketAddr,
        datagram: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<UpstreamRead> {
        let now = std::time::Instant::now();

        let guard_index = self.active_chain.as_ref().and_then(|chain| {
            if chain.tor_outer() {
                Some(chain.hops.len().saturating_sub(1))
            } else {
                None
            }
        });
        if let Some(index) = guard_index {
            return self.receive_hop(index, from, datagram, now_unix_ms, scratch);
        }

        // Handle OpenVPN active upstream
        if self.openvpn_active_id.is_some()
            && let Some(openvpn) = self.openvpn.as_mut()
        {
            // First, let handshake driver process the packet
            let was_handshake = openvpn.process_inbound(from, datagram, now)?;

            if was_handshake {
                // Drive the handshake state machine right away so ACKs / TLS replies
                // and Established data-crypto transitions do not wait for the next poll.
                let _ = openvpn.poll_handshake(now);
                if openvpn.is_ready()
                    && let Some(crypto) = openvpn.try_take_data_crypto()
                    && let Some(session) = openvpn.session_mut()
                {
                    session.set_data_crypto(crypto);
                    openvpn.set_data_crypto_ready(true);
                    openvpn.set_status(OpenVpnStatus::Ready);
                }
                if let Some(pkt) = openvpn.take_outbound_handshake() {
                    if scratch.len() < pkt.bytes.len() {
                        return Err(Error::ShortBuffer);
                    }
                    scratch[..pkt.bytes.len()].copy_from_slice(&pkt.bytes);
                    self.observe_contact(now_unix_ms);
                    return Ok(UpstreamRead::ToPeer {
                        len: pkt.bytes.len(),
                        endpoint: pkt.endpoint,
                    });
                }
                self.observe_contact(now_unix_ms);
                return Ok(UpstreamRead::None);
            }

            // Not a handshake packet - try to decapsulate as data channel
            if let Some(session) = openvpn.session_mut() {
                let packets = session.decapsulate(datagram).map_err(|_| {
                    tracing::warn!(
                        event = "LOCKIN_UPSTREAM_READ",
                        subsystem = "openvpn",
                        outcome = "error",
                        reason = "decapsulation_failed",
                        "upstream packet could not be decoded"
                    );
                    Error::BadPacket
                })?;
                for pkt in packets {
                    if let DecapsulatedPacket::IpPacket(bytes) = pkt {
                        if scratch.len() < bytes.len() {
                            return Err(Error::ShortBuffer);
                        }
                        scratch[..bytes.len()].copy_from_slice(&bytes);
                        return Ok(UpstreamRead::ToTun {
                            len: self.rewrite_tunnel_dns(scratch, bytes.len(), now_unix_ms),
                        });
                    }
                }
                return Ok(UpstreamRead::None);
            }
        }

        let read = self.live.as_mut().ok_or(Error::NoEndpoint)?.receive(
            from,
            datagram,
            now_unix_ms,
            scratch,
        )?;
        self.observe_contact(now_unix_ms);
        let UpstreamRead::ToTun { len } = read else {
            return Ok(read);
        };
        Ok(UpstreamRead::ToTun {
            len: self.rewrite_tunnel_dns(scratch, len, now_unix_ms),
        })
    }

    /// A tunnel DNS answer keeps its TTL. When `strip_ech` is set, the copy
    /// written back to the tun drops the ECH parameter and keeps the rest.
    fn rewrite_tunnel_dns(&mut self, scratch: &mut [u8], len: usize, now_unix_ms: i64) -> usize {
        let Some(packet) = scratch.get(..len) else {
            return len;
        };
        let Some(view) = crate::packet::parse(packet) else {
            return len;
        };
        if view.transport != Transport::Udp || view.src_port != 53 {
            return len;
        }
        let payload = view.payload.to_vec();
        let mut out = vec![0_u8; payload.len()];
        let Ok((written, learned)) =
            crate::dnsmsg::rewrite(&payload, 0, self.policy.strip_ech, &mut out)
        else {
            return len;
        };
        let blocked_ips: HashSet<IpAddr> = learned
            .iter()
            .filter(|item| {
                self.names.block_reason_for("", &item.name) == Some(BlockReason::Manual)
                    || (self.names.blocked(&item.name) && !self.names.app_allow_covers(&item.name))
            })
            .map(|item| item.ip)
            .collect();
        for item in learned {
            if blocked_ips.contains(&item.ip) {
                continue;
            }
            let ttl = item.ttl.max(MIN_TUNNEL_DNS_REMEMBER_SECS);
            self.remember(item.ip, &item.name, ttl, now_unix_ms);
        }
        if !self.policy.strip_ech || written >= payload.len() {
            return len;
        }
        let Some(packet) = scratch.get_mut(..len) else {
            return len;
        };
        crate::packet::splice_udp_payload(packet, &out[..written]).unwrap_or(len)
    }

    /// Stashes the question and pins the upstream address so the phone's
    /// forwarder connection is not an unresolved bypass. `false` means the
    /// forwarder is an address with no DNS-over-HTTPS name.
    pub(crate) fn prepare_dns_forward(&mut self, packet: &[u8], now_unix_ms: i64) -> bool {
        self.stash_dns(packet, now_unix_ms, false)
    }

    /// Pins a configured resolver. An unpinned name is not looked up and is not sent.
    pub(crate) fn prepare_pinned_dns(&mut self, packet: &[u8], now_unix_ms: i64) -> bool {
        self.stash_dns(packet, now_unix_ms, true)
    }

    /// Reachability probe for the live hop. A `WireGuard` profile with a plain
    /// resolver is probed as UDP/53 inside the tunnel. Otherwise this returns a
    /// pinned `DoH` spec and remembers that address so the probe socket is allowed.
    #[must_use]
    pub fn dns_probe_spec(&mut self, now_unix_ms: i64) -> Option<String> {
        if self.handshake_live(now_unix_ms)
            && let Some(spec) = self.plain_tunnel_dns_spec()
        {
            return Some(spec);
        }
        let forwarders = self.forwarders().to_vec();
        let pin = forwarders
            .iter()
            .find_map(|item| crate::dnsfwd::pin(item))
            .or_else(|| crate::dnsfwd::pin(LOCAL_DIRECT_DOH))?;
        self.register_dns_pin(&pin, now_unix_ms);
        Some(pin.spec())
    }

    /// Plain IPv4 resolver from the live `WireGuard` profile, such as Surfshark
    /// `162.252.172.57`. Sent as UDP/53 inside the tunnel. An empty profile
    /// still carries the core default `1.1.1.1`.
    pub(crate) fn plain_tunnel_dns(&self) -> Option<std::net::IpAddr> {
        self.live.as_ref()?.dns.iter().find_map(|item| {
            let ip: std::net::IpAddr = item.trim().parse().ok()?;
            ip.is_ipv4().then_some(ip)
        })
    }

    /// Formats `"udp <ip1> [<ip2> ...]"` with all distinct IPv4 resolvers from the live profile.
    pub(crate) fn plain_tunnel_dns_spec(&self) -> Option<String> {
        let live = self.live.as_ref()?;
        let mut ips = Vec::new();
        for item in &live.dns {
            if let Ok(ip) = item.trim().parse::<std::net::IpAddr>()
                && ip.is_ipv4()
                && !ips.contains(&ip)
            {
                ips.push(ip);
            }
        }
        if ips.is_empty() {
            return None;
        }
        let joined = ips
            .into_iter()
            .map(|ip| ip.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        Some(format!("udp {joined}"))
    }

    fn register_dns_pin(&mut self, pin: &crate::dnsfwd::Pin, now_unix_ms: i64) {
        let port = pin.port();
        self.pinned_dns_targets.insert((pin.ip(), port));
        self.remember(pin.ip(), pin.sni(), 300, now_unix_ms);
        if let Some(alt) = pin.fallback_ip() {
            self.pinned_dns_targets.insert((alt, port));
            self.remember(alt, pin.sni(), 300, now_unix_ms);
        }
        // Permit cross-provider DoH failover sockets opened by Lock-In itself.
        for &(octets, sni) in &[
            ([94, 140, 14, 14], "dns.adguard-dns.com"),
            ([94, 140, 15, 15], "dns.adguard-dns.com"),
            ([1, 1, 1, 1], "cloudflare-dns.com"),
            ([1, 0, 0, 1], "cloudflare-dns.com"),
            ([9, 9, 9, 9], "dns.quad9.net"),
            ([149, 112, 112, 112], "dns.quad9.net"),
        ] {
            let ip = IpAddr::from(octets);
            self.pinned_dns_targets.insert((ip, 443));
            self.remember(ip, sni, 300, now_unix_ms);
        }
    }

    fn stash_dns(&mut self, packet: &[u8], now_unix_ms: i64, pinned_only: bool) -> bool {
        if !pinned_only
            && self.handshake_live(now_unix_ms)
            && let Some(spec) = self.plain_tunnel_dns_spec()
        {
            return self.enqueue_dns_forward(packet, now_unix_ms, spec);
        }
        let forwarders = self.forwarders().to_vec();
        let mut pinned = forwarders.iter().find_map(|item| crate::dnsfwd::pin(item));
        if pinned.is_none()
            && !pinned_only
            && (self.live.is_some() || self.openvpn_active())
            && forwarders
                .iter()
                .find_map(|item| crate::dnsfwd::loose_spec(item))
                .is_none()
        {
            pinned = crate::dnsfwd::pin(LOCAL_DIRECT_DOH);
        }
        let spec = if let Some(pin) = &pinned {
            pin.spec()
        } else if pinned_only {
            // Linux opens with an empty resolver list. No upstream still has to
            // answer names. The shipped local resolver is that answer. A list
            // that is present but cannot be pinned stays unanswered.
            if !forwarders.is_empty() {
                return false;
            }
            let Some(fallback) = crate::dnsfwd::pin(LOCAL_DIRECT_DOH) else {
                return false;
            };
            self.register_dns_pin(&fallback, now_unix_ms);
            return self.enqueue_dns_forward(packet, now_unix_ms, fallback.spec());
        } else if let Some(spec) = forwarders
            .iter()
            .find_map(|item| crate::dnsfwd::loose_spec(item))
        {
            spec
        } else {
            return false;
        };
        if let Some(pin) = &pinned {
            self.register_dns_pin(pin, now_unix_ms);
        }
        self.enqueue_dns_forward(packet, now_unix_ms, spec)
    }

    fn enqueue_dns_forward(&mut self, packet: &[u8], now_unix_ms: i64, spec: String) -> bool {
        let Some((id, query)) = dns_question(packet) else {
            return false;
        };
        self.dns_wait
            .retain(|entry| now_unix_ms.saturating_sub(entry.at_unix_ms) < DNS_WAIT_TTL_MS);
        while self.dns_wait.len() >= DNS_WAIT_CAP {
            self.dns_wait.remove(0);
        }
        let token = self.next_dns_token;
        self.next_dns_token = self.next_dns_token.wrapping_add(1).max(1);
        self.dns_wait.push(PendingDns {
            token,
            id,
            packet: packet.to_vec(),
            at_unix_ms: now_unix_ms,
        });
        self.dns_forward = Some(crate::dnsfwd::ForwardJob { token, spec, query });
        true
    }

    #[must_use]
    pub fn take_dns_forward(&mut self) -> Option<(String, Vec<u8>)> {
        self.dns_forward.take().map(|job| (job.spec, job.query))
    }

    #[must_use]
    pub fn take_dns_forward_with_token(&mut self) -> Option<(u64, String, Vec<u8>)> {
        self.dns_forward
            .take()
            .map(|job| (job.token, job.spec, job.query))
    }

    /// Builds the tun reply for one upstream DNS message and remembers its addresses.
    ///
    /// # Errors
    ///
    /// [`Error::BadPacket`] or [`Error::ShortBuffer`] when the stashed query cannot be answered.
    pub fn receive_dns(
        &mut self,
        message: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<Option<usize>> {
        self.receive_dns_with_token(0, message, now_unix_ms, scratch)
    }

    /// Builds the tun reply for one upstream DNS message correlated by `token`
    /// (falling back to the 16-bit DNS transaction ID when `token == 0`).
    ///
    /// # Errors
    ///
    /// [`Error::BadPacket`] or [`Error::ShortBuffer`] when the stashed query cannot be answered.
    pub fn receive_dns_with_token(
        &mut self,
        token: u64,
        message: &[u8],
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<Option<usize>> {
        if message.len() < 12 {
            return Ok(None);
        }
        let id = u16::from_be_bytes([message[0], message[1]]);
        let pos = if token != 0 {
            self.dns_wait.iter().position(|entry| entry.token == token)
        } else {
            self.dns_wait.iter().position(|entry| entry.id == id)
        };
        let Some(pos) = pos else {
            return Ok(None);
        };
        let entry = self.dns_wait.remove(pos);
        let len = crate::packet::write_udp_reply(&entry.packet, message, scratch)?;
        self.note_resolver(message);
        Ok(Some(self.rewrite_tunnel_dns(scratch, len, now_unix_ms)))
    }

    /// A permitted answer is ready. SERVFAIL and a non-answer are failing.
    /// Neither fact is peer contact.
    fn note_resolver(&mut self, message: &[u8]) {
        let fact = match answer_rcode(message) {
            Some(0 | 3) => SessionFact::ResolverReady,
            _ => SessionFact::ResolverFailing,
        };
        self.push_fact(fact);
    }

    #[must_use]
    pub fn network_flow(&self) -> Option<lockin_proto::network::v1::NetworkFlow> {
        let decision = self.last?;
        Some(lockin_proto::network::v1::NetworkFlow {
            at_unix_ms: self.last_at,
            uid: decision.uid,
            app_id: self.app_id.as_str().to_owned(),
            transport: i32::from(decision.transport),
            sni: self.sni.as_str().to_owned(),
            resolved_name: self.resolved_label.as_str().to_owned(),
            destination_ip: self.dest_ip[..self.dest_ip_len].to_vec(),
            destination_port: decision.destination_port,
            outcome: i32::from(decision.outcome),
        })
    }

    #[must_use]
    pub fn last_bypass(&self) -> Option<BypassAttempt> {
        let bypass = self.last_bypass.as_ref()?;
        Some(BypassAttempt {
            at_unix_ms: bypass.at,
            app_id: bypass.app.as_str().to_owned(),
            kind: i32::from(bypass.kind),
            destination_ip: bypass.ip[..bypass.ip_len].to_vec(),
            destination_port: bypass.port,
        })
    }

    pub(crate) fn excepted(&self, app_id: &str, uid: u32) -> bool {
        self.policy
            .exceptions
            .iter()
            .any(|selector| selector.key == app_id || uid_text(&selector.key, uid))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn note_packet(
        &mut self,
        uid: u32,
        view: Option<&crate::packet::View<'_>>,
        now_unix_ms: i64,
        transport: Transport,
        outcome: FlowOutcome,
        bypass: BypassKind,
        egress: Egress,
    ) -> PacketDecision {
        let (seen, port) = match view {
            Some(view) => (view.transport, u32::from(view.dst_port)),
            None => (Transport::Unspecified, 0),
        };
        let transport = if transport == Transport::Unspecified {
            seen
        } else {
            transport
        };
        if let Some(view) = view {
            self.dest_ip_len = ip_bytes(view.dest, &mut self.dest_ip);
        }
        let decision = PacketDecision {
            uid,
            transport,
            destination_port: port,
            outcome,
            bypass,
            egress,
        };
        self.last = Some(decision);
        self.last_at = now_unix_ms;
        if bypass != BypassKind::Unspecified {
            let mut app = TextBuf::new();
            app.set(self.app_id.as_str());
            self.last_bypass = Some(PlainBypass {
                at: now_unix_ms,
                app,
                kind: bypass,
                ip: self.dest_ip,
                ip_len: self.dest_ip_len,
                port,
            });
        }
        if matches!(outcome, FlowOutcome::Blocked | FlowOutcome::BypassBlocked) {
            let is_dns =
                matches!(view, Some(v) if v.transport == Transport::Udp && v.dst_port == 53);
            let host = if is_dns && !self.last_dns_name.as_str().is_empty() {
                self.last_dns_name.as_str()
            } else if !self.sni.as_str().is_empty() {
                self.sni.as_str()
            } else if !self.resolved_label.as_str().is_empty() {
                self.resolved_label.as_str()
            } else {
                ""
            };
            let reason = self.describe_block_reason(uid, host, is_dns, transport, bypass);
            self.blocked_log.record(
                host,
                &self.dest_ip[..self.dest_ip_len],
                port,
                uid,
                self.app_id.as_str(),
                transport,
                outcome,
                bypass,
                reason,
                now_unix_ms,
                is_dns,
                self.blocked_diag(view, now_unix_ms),
            );
        }
        decision
    }

    /// App id, executable name, and desktop id. Empty names are skipped.
    /// A manual block on any of them wins over an allow. Ids are not collapsed.
    pub(crate) fn name_blocked_for_packet(&self, name: &str) -> bool {
        let ids = self.packet_policy_ids();
        if ids.is_empty() {
            return self.names.blocked_for("", name);
        }
        ids.into_iter().any(|id| self.names.blocked_for(id, name))
    }

    fn packet_policy_ids(&self) -> Vec<&str> {
        let mut ids = Vec::new();
        for id in [
            self.app_id.as_str(),
            self.attr.binary_name.as_str(),
            self.attr.desktop_id.as_str(),
        ] {
            if !id.is_empty() {
                ids.push(id);
            }
        }
        ids
    }

    fn block_reason_for_packet(&self, name: &str) -> Option<BlockReason> {
        let ids = self.packet_policy_ids();
        let ids: Vec<&str> = if ids.is_empty() { vec![""] } else { ids };
        let mut other = None;
        for id in ids {
            match self.names.block_reason_for(id, name) {
                Some(BlockReason::Manual) => return Some(BlockReason::Manual),
                Some(reason) if other.is_none() => other = Some(reason),
                _ => {}
            }
        }
        other
    }

    pub(crate) fn sync_hello_gen(&mut self) {
        if self.hello_gen == self.policy_gen {
            return;
        }
        self.hello_holds.clear();
        self.hello_order.clear();
        self.pending_seal.clear();
        self.hello_gen = self.policy_gen;
    }

    #[cfg(test)]
    pub(crate) fn held_hello_count(&self) -> usize {
        self.hello_holds.len()
    }

    fn blocked_diag(
        &self,
        view: Option<&crate::packet::View<'_>>,
        now_unix_ms: i64,
    ) -> BlockedDiag {
        use lockin_proto::network::v1::TlsParseOutcome;

        let payload = view.map_or(&[][..], |seen| seen.payload);
        let is_tcp_syn = view
            .is_some_and(|seen| seen.transport == Transport::Tcp && (seen.tcp_flags & 0x02) != 0);
        let is_tls =
            view.is_some_and(|v| v.transport == Transport::Tcp) && payload.first() == Some(&0x16);
        let tls_handshake_type = if is_tls && payload.len() > 5 {
            Some(u32::from(payload[5]))
        } else {
            None
        };
        let remembered_dns_hit =
            view.is_some_and(|seen| self.remembered_unexpired(seen.dest, now_unix_ms));
        let inferred = if view.is_none() {
            i32::from(TlsParseOutcome::Unspecified)
        } else if payload.is_empty() {
            i32::from(TlsParseOutcome::EmptyPayload)
        } else if is_tls {
            i32::from(TlsParseOutcome::Unspecified)
        } else {
            i32::from(TlsParseOutcome::NotTls)
        };
        let parse_outcome = if self.parse_outcome == i32::from(TlsParseOutcome::Unspecified) {
            inferred
        } else {
            self.parse_outcome
        };
        BlockedDiag {
            binary_name: self.attr.binary_name.clone(),
            desktop_id: self.attr.desktop_id.clone(),
            attribution_kind: self.attr.attribution_kind,
            display_name: self.attr.display_name.clone(),
            safe_target: self.attr.safe_target.clone(),
            icon_key: self.attr.icon_key.clone(),
            filter_mode: self.inspect_filter_mode(now_unix_ms),
            is_tcp_syn,
            is_tls_handshake_0x16: is_tls,
            tls_handshake_type,
            payload_len: u32::try_from(payload.len()).unwrap_or(u32::MAX),
            remembered_dns_hit,
            parse_outcome,
        }
    }

    fn inspect_filter_mode(&self, now_unix_ms: i64) -> i32 {
        use lockin_proto::network::v1::InspectFilterMode;
        if self.physical_forward() == Some(true) {
            return i32::from(InspectFilterMode::LocalDirect);
        }
        if self.running_mode() == NetworkMode::FullVpn && self.route_unavailable(now_unix_ms) {
            return i32::from(InspectFilterMode::FullVpnDown);
        }
        if self.running_mode() == NetworkMode::FullVpn {
            return i32::from(InspectFilterMode::FullVpnLive);
        }
        i32::from(InspectFilterMode::Unspecified)
    }

    fn take_pending_seal(
        &mut self,
        now_unix_ms: i64,
        scratch: &mut [u8],
    ) -> Result<Option<PollSend>> {
        let Some(packet) = self.pending_seal.pop_front() else {
            return Ok(None);
        };
        match self.seal_tunneled(&packet, now_unix_ms, scratch)? {
            crate::live::Seal::Data { len, endpoint } => {
                Ok(Some(PollSend::Datagram { len, endpoint }))
            }
            crate::live::Seal::NotReady | crate::live::Seal::NoRoute => {
                self.pending_seal.clear();
                Ok(None)
            }
        }
    }

    fn describe_block_reason(
        &self,
        uid: u32,
        host: &str,
        is_dns: bool,
        transport: Transport,
        bypass: BypassKind,
    ) -> String {
        if bypass != BypassKind::Unspecified {
            return bypass_reason(bypass).to_owned();
        }
        if self.blocked_uids.manual.contains(&uid) || self.blocked_uids.rule_hit(uid) {
            return "App blocked".to_owned();
        }
        if self.blocked_uids.browser_hit(uid) || (is_dns && self.dns_sunk(uid)) {
            return "Unsupported browser".to_owned();
        }
        if !host.is_empty() {
            if let Some(reason) = self.block_reason_for_packet(host) {
                return match reason {
                    BlockReason::Manual => "Manual block".to_owned(),
                    BlockReason::HostRule => "Host rule".to_owned(),
                    BlockReason::SiteList(slug) if slug.is_empty() => "Site list".to_owned(),
                    BlockReason::SiteList(slug) => format!("Site list: {slug}"),
                };
            }
            if self.domain_allow {
                return "Not on domain allowlist".to_owned();
            }
        }
        if transport == Transport::Quic && self.policy.quic() == QuicHandling::Drop {
            return "QUIC dropped".to_owned();
        }
        "Blocked by policy".to_owned()
    }
}

impl TextBuf {
    pub(crate) fn new() -> Self {
        Self {
            buf: [0; 256],
            len: 0,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }

    pub(crate) fn set(&mut self, text: &str) {
        let max = text.len().min(self.buf.len());
        let len = if text.is_char_boundary(max) {
            max
        } else {
            text.floor_char_boundary(max)
        };
        self.buf[..len].copy_from_slice(&text.as_bytes()[..len]);
        self.len = len;
    }

    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

#[derive(Default)]
struct UidBytes {
    allowed: u64,
    dropped: u64,
}

/// QR answers only. `None` is not a resolver answer.
fn answer_rcode(message: &[u8]) -> Option<u8> {
    if message.len() < 12 {
        return None;
    }
    let flags = u16::from_be_bytes([message[2], message[3]]);
    if flags & 0x8000 == 0 {
        return None;
    }
    Some(u8::try_from(flags & 0x000f).unwrap_or(0))
}

fn dns_question(packet: &[u8]) -> Option<(u16, Vec<u8>)> {
    let view = crate::packet::parse(packet)?;
    let payload = view.payload;
    if payload.len() < 2 {
        return None;
    }
    let id = u16::from_be_bytes([payload[0], payload[1]]);
    Some((id, payload.to_vec()))
}

fn label_allowed(names: &NameSet, name: &str) -> bool {
    if name.is_empty() {
        return true;
    }
    let mut lower = [0_u8; 256];
    if crate::names::lowercase_name(name, &mut lower).is_none() {
        return false;
    }
    names.blocked(name)
}

fn uid_text(key: &str, uid: u32) -> bool {
    let mut buf = [0_u8; 10];
    key.as_bytes() == format_u32(uid, &mut buf)
}

fn format_u32(mut value: u32, buf: &mut [u8; 10]) -> &[u8] {
    if value == 0 {
        buf[9] = b'0';
        return &buf[9..];
    }
    let mut index = 10;
    while value > 0 {
        index -= 1;
        buf[index] = b'0' + u8::try_from(value % 10).unwrap_or(0);
        value /= 10;
    }
    &buf[index..]
}
