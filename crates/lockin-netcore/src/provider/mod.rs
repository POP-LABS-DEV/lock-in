//! Commercial VPN provider catalog, private latency sampling, and credential rotation.

pub mod catalog;
pub mod credentials;
pub mod latency;

pub use catalog::{
    filter_catalog, filter_servers, parse_catalog, parse_ivpn_catalog, parse_mullvad_catalog,
    parse_proton_catalog, parse_surfshark_catalog, select_best_server, sort_by_country_and_city,
    sort_by_latency, sort_by_load,
};
pub use credentials::{
    CredentialHealthReport, CredentialHealthStatus, CredentialManager, DEFAULT_MAX_KEY_AGE_MS,
    DEFAULT_RENEWAL_WINDOW_MS, ProviderCredentialsExt, RotatedKeyPair, generate_x25519_keypair,
};
pub use latency::{
    CandidateEndpoint, DEFAULT_PROBE_TIMEOUT_MS, DirectTcpProbe, LatencySample, MAX_CANDIDATE_POOL,
    MockRttProbe, PrivateLatencyConfig, RttProbe, calculate_ewma, calculate_jitter,
    sample_candidates_private,
};
pub use lockin_proto::network::v1::{
    ProviderCatalog, ProviderCredentials, ProviderProtocol, ProviderServer, ServerFilter,
    VpnProvider,
};
use thiserror::Error;

/// Errors originating from commercial provider catalog ingestion, latency sampling, or credential rotation.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProviderError {
    /// Failed to parse JSON catalog.
    #[error("invalid provider catalog JSON: {0}")]
    InvalidCatalogJson(String),

    /// Catalog ingestion is unsupported for the specified provider.
    #[error("unsupported VPN provider: {0}")]
    UnsupportedProvider(String),

    /// A required field is missing.
    #[error("missing required field: {0}")]
    MissingField(&'static str),

    /// Cryptographic key generation or rotation failed.
    #[error("cryptographic operation failed: {0}")]
    CryptoError(String),

    /// Filter criteria is invalid or empty.
    #[error("invalid server filter: {0}")]
    InvalidFilter(String),

    /// Network error during probe.
    #[error("network probe error: {0}")]
    NetworkError(String),
}
