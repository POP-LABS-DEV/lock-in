//! Tor & Arti stream adapter for Lock-In.
//!
//! Tor is one upstream: bootstrap Arti, then TCP egress. obfs4 and Snowflake
//! run only when the managed binary is in the injected pt directory. A missing
//! binary stays Failed. `TorHop` dials guards through an inner WireGuard or
//! OpenVPN hop. Guard TCP is encapsulated by that hop. A missing or dropped
//! inner hop stays `TorUnavailable` and never falls back to a clearnet socket.

#![allow(clippy::pedantic)]

#[cfg(feature = "arti")]
pub mod arti_engine;
pub mod config;
pub mod dormant;
pub mod filter;
pub mod onion_dns;
pub mod protect;
pub mod runtime;
pub mod stream;

pub use config::{BridgeConfig, BridgeType, TorConfig, TorConfigError};
pub use dormant::{DormancyState, TorDormancyManager};
pub use filter::{TorFilterVerdict, craft_icmpv4_port_unreachable, filter_tor_packet};
pub use onion_dns::{OnionDnsResult, OnionLookup, SyntheticOnionDns};
pub use protect::{ProtectFn, set_socket_protect};
pub use runtime::{TorRuntime, TorStatus, TorStream};
pub use stream::{StreamIsolationManager, StreamIsolationToken};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum TorError {
    #[error("config error: {0}")]
    Config(#[from] TorConfigError),
    #[error("tor client not ready (bootstrapping or stopped)")]
    NotReady,
    #[error("tor unavailable (not ready, failed, or pluggable transport)")]
    Unavailable,
    #[error("protocol unsupported: {0}")]
    UnsupportedProtocol(&'static str),
}
