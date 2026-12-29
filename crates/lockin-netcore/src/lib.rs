//! Lock-In's client inside the single `VpnService` slot.
//!
//! Apps send packets into the Lock-In TUN. This crate answers DNS, reads SNI and QUIC
//! Initial, and attributes the uid the platform already resolved. Allowed packets are
//! encapsulated toward the active `WireGuard` upstream, or copied straight out when no
//! upstream is active. It does not open the VPN slot and it does not start threads.
//! The caller owns the scratch buffer and polls [`Session::next_wakeup_unix_ms`].

mod blocked_log;
mod browser_vpn;
mod canonical;
mod coord;
mod demand;
mod dnsfwd;
mod dnsmsg;
mod error;
mod filter;
mod forward;
mod hop;
mod live;
mod names;
pub mod openvpn;
mod packet;
pub mod pmtu;
mod privacy;
pub mod provider;
mod quic;
mod resolver;
pub mod rotation;
mod route;
mod session;
mod split;
mod throughput;
pub mod tor;
mod tunnels;
pub mod wgquick;
pub mod wgzip;

#[cfg(test)]
mod tests;

pub use canonical::{canonical_config, config_sha256};
pub use coord::{
    CapturePlatform, CaptureStart, Coordinator, HopProtocol, HopStart, PlatformFact, ProtocolFact,
    SavedDesire, decode_net_desire,
};
pub use error::{Error, Result};
pub use forward::{Forwarded, Forwarder, Outbound, PacedReply, RouteEntry};
pub use hop::{
    DirectHop, HopChain, HopProtocolType, OpenVpnHop, TorHop, UnwindDropReason, UnwindResult,
};
pub use live::{PeerStats, PollSend, UpstreamRead};
pub use names::{HostIndex, canonical_host, encode_hosts, hash_host_sequence};
pub use pmtu::{
    DEFAULT_CONFIG_MTU, MIN_TUN_MTU, WG_OVERHEAD, calculate_effective_mtu, effective_mtu,
};
pub use quic::client_initial;
pub use rotation::{
    PoolServer, RotationError, RotationEvent, RotationManager, RotationPolicy, RotationTrigger,
    ServerPool, ServerProtocol,
};
pub use session::{
    DnsVerdict, Egress, LOCAL_DIRECT_DOH, PacketAttr, PacketDecision, Session, SessionConfig,
    full_vpn_policy, local_direct_forwarders,
};
pub use split::{IpNet, RouteDecision, SplitPolicy, is_loopback};
pub use throughput::{UpstreamCost, VPN_BUDGET, upstream_cost};
pub use wgquick::{WgConfig, WgConfigError, WgPeer, parse_wg_quick};
pub use wgzip::{MAX_ENTRY_BYTES, MAX_ZIP_BYTES, MAX_ZIP_ENTRIES, WgZipError, parse_wg_zip};
