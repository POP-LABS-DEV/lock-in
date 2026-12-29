//! macOS carrier for [`lockin_netcore::Session`].
//!
//! Opens a `utun` device and can install a `pf` anchor scoped to that tunnel.
//! Packet decisions stay in `lockin-netcore`. This crate does not port nftables,
//! `/proc`, `/dev/net/tun`, or `SO_MARK`. Outbound Lock-In sockets use `IP_BOUND_IF`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::doc_markdown,
    clippy::items_after_statements,
    clippy::match_same_arms,
    clippy::missing_errors_doc,
    clippy::must_use_candidate,
    dead_code
)]

mod attrib;
mod bind;
mod carrier;
mod packet;
mod pf;
mod utun;

pub use attrib::{
    PacketOwner, SocketOwnerCache, bundle_id_from_path, local_port_from_socket_fdinfo,
    owner_from_libproc_row,
};
pub use bind::{bind_physical, iface_index, physical_iface, physical_udp};
pub use carrier::{CarrierLoop, run_async_carrier};
pub use packet::{PacketNote, classify_dns_or_tls, handle_session_packet};
pub use pf::{
    PF_ANCHOR, PfSpec, apply_anchor, pf_anchor_rules, pf_available, pf_rules_stay_scoped,
    teardown_anchor, valid_ifname,
};
pub use utun::{
    Utun, UtunError, apply_tunnel_dns, configure_iface, restore_tunnel_dns, teardown_iface_routes,
};

/// Local utun address. DNS answers are served at [`DNS_ADDR`].
pub const TUN_ADDR: &str = "10.7.0.2";
/// Resolver address inside the tunnel.
pub const DNS_ADDR: &str = "10.7.0.1";
/// Default utun unit. The kernel may assign another free unit.
pub const DEFAULT_UTUN_UNIT: u32 = 7;
