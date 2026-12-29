//! Multi-hop chaining and gateway topologies (Milestone P7).
//!
//! Extends encapsulation beyond single WireGuard chains to support heterogeneous
//! cascaded hops:
//! `Device (TUN) -> Entry Hop (WireGuard) -> Middle Hop (OpenVPN) -> Exit Hop (Tor / Direct)`
//!
//! Provides nested packet unwinding and decapsulation state machines for reverse traffic,
//! verifying authenticated session and generation tags, Make-Before-Break transitions,
//! and strict fail-closed security.

#![allow(clippy::all, clippy::pedantic, dead_code)]

mod build;
mod chain;
mod direct;
mod node;
mod openvpn;
mod packet;
mod session;
mod tor;
mod types;
mod unwind;

pub use chain::HopChain;
pub use direct::DirectHop;
pub use openvpn::OpenVpnHop;
pub use tor::TorHop;
pub use types::{HopProtocolType, UnwindDropReason, UnwindResult};

#[cfg(test)]
pub(crate) use node::HopNode;
