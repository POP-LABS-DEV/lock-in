//! Private latency sampling.
//!
//! Evaluates candidate server endpoints using lightweight, non-leaking RTT
//! sampling without broadcasting user selection lists or leaking metadata to
//! unselected third parties or recursive DNS resolvers.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use super::ProviderError;

/// Maximum number of candidate servers evaluated in a single private sampling run.
///
/// Bounding the candidate set prevents traffic pattern fingerprinting and prevents
/// exposing wide server preference lists to local network observers.
pub const MAX_CANDIDATE_POOL: usize = 8;

/// Default timeout per probe in milliseconds.
pub const DEFAULT_PROBE_TIMEOUT_MS: u64 = 1500;

/// Default EWMA smoothing factor (0.0 < alpha <= 1.0).
pub const DEFAULT_EWMA_ALPHA: f64 = 0.3;

/// Private candidate endpoint to sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateEndpoint {
    /// Server identifier.
    pub server_id: String,
    /// Direct IP address and port to evaluate.
    pub endpoint: SocketAddr,
}

impl CandidateEndpoint {
    /// Creates a candidate from direct IP and port.
    #[must_use]
    pub fn new(server_id: impl Into<String>, ip: IpAddr, port: u16) -> Self {
        Self {
            server_id: server_id.into(),
            endpoint: SocketAddr::new(ip, port),
        }
    }
}

/// Latency and stability sample result for a server.
#[derive(Debug, Clone, PartialEq)]
pub struct LatencySample {
    /// Server identifier.
    pub server_id: String,
    /// Destination endpoint tested.
    pub endpoint: SocketAddr,
    /// Minimum measured RTT in milliseconds.
    pub min_rtt_ms: u32,
    /// Median measured RTT in milliseconds.
    pub median_rtt_ms: u32,
    /// Exponential weighted moving average RTT in milliseconds.
    pub ewma_rtt_ms: u32,
    /// Measured RTT jitter (variation) in milliseconds.
    pub jitter_ms: u32,
    /// Packet / probe loss percentage (0.0 to 100.0).
    pub packet_loss_percent: f32,
    /// Timestamp when sample completed.
    pub sampled_at_unix_ms: i64,
}

/// Configuration options for private latency sampling.
#[derive(Debug, Clone)]
pub struct PrivateLatencyConfig {
    /// Maximum candidates allowed per run (must be <= [`MAX_CANDIDATE_POOL`]).
    pub max_candidates: usize,
    /// Number of probe iterations per candidate (typically 1 to 3).
    pub probes_per_candidate: usize,
    /// Probe timeout.
    pub probe_timeout: Duration,
    /// Inter-probe stagger delay to prevent burst pattern detection.
    pub inter_probe_delay: Duration,
    /// EWMA alpha smoothing factor.
    pub ewma_alpha: f64,
}

impl Default for PrivateLatencyConfig {
    fn default() -> Self {
        Self {
            max_candidates: 4,
            probes_per_candidate: 2,
            probe_timeout: Duration::from_millis(DEFAULT_PROBE_TIMEOUT_MS),
            inter_probe_delay: Duration::from_millis(15),
            ewma_alpha: DEFAULT_EWMA_ALPHA,
        }
    }
}

/// RTT probe executor interface for live sockets and deterministic tests.
pub trait RttProbe: Send + Sync {
    /// Measures RTT to a single endpoint in milliseconds, or `None` on timeout/failure.
    fn probe(&self, endpoint: SocketAddr, timeout: Duration) -> Option<Duration>;
}

/// Real network probe using non-leaking direct TCP connect timing.
///
/// Measures transport-layer SYN -> SYN-ACK round-trip time directly against
/// candidate IP without sending application payload or leaking queries to DNS.
#[derive(Debug, Default)]
pub struct DirectTcpProbe;

impl RttProbe for DirectTcpProbe {
    fn probe(&self, endpoint: SocketAddr, timeout: Duration) -> Option<Duration> {
        let start = std::time::Instant::now();
        let stream = std::net::TcpStream::connect_timeout(&endpoint, timeout).ok()?;
        let elapsed = start.elapsed();
        drop(stream);
        Some(elapsed)
    }
}

/// Simulated probe for deterministic testing.
#[derive(Debug, Default)]
pub struct MockRttProbe {
    rtts: HashMap<SocketAddr, Vec<Option<Duration>>>,
}

impl MockRttProbe {
    /// Creates a mock probe with predefined RTT responses per endpoint.
    #[must_use]
    pub fn new(rtts: HashMap<SocketAddr, Vec<Option<Duration>>>) -> Self {
        Self { rtts }
    }
}

impl RttProbe for MockRttProbe {
    fn probe(&self, endpoint: SocketAddr, _timeout: Duration) -> Option<Duration> {
        self.rtts
            .get(&endpoint)
            .and_then(|list| list.first().copied().flatten())
    }
}

/// Calculates Exponential Weighted Moving Average (EWMA).
///
/// Formula: `ewma = alpha * new_val + (1.0 - alpha) * prev_ewma`.
#[must_use]
pub fn calculate_ewma(current_ewma: Option<f64>, new_sample: f64, alpha: f64) -> f64 {
    let alpha = alpha.clamp(0.01, 1.0);
    match current_ewma {
        Some(prev) => (alpha * new_sample) + ((1.0 - alpha) * prev),
        None => new_sample,
    }
}

/// Calculates jitter from a series of RTT samples (mean absolute difference between adjacent samples).
#[must_use]
pub fn calculate_jitter(rtts: &[u32]) -> u32 {
    if rtts.len() < 2 {
        return 0;
    }
    let mut sum_diff = 0u64;
    for window in rtts.windows(2) {
        let diff = window[0].abs_diff(window[1]);
        sum_diff += u64::from(diff);
    }
    let count = rtts.len() - 1;
    let avg = sum_diff / count as u64;
    u32::try_from(avg).unwrap_or(u32::MAX)
}

/// Samples candidates privately using the specified [`RttProbe`] backend.
///
/// # Privacy Guarantees
/// 1. Candidates are clamped to [`MAX_CANDIDATE_POOL`] to prevent broadcast probing.
/// 2. Evaluation occurs directly against provided IP endpoints; zero DNS lookups are issued.
/// 3. Probes carry no user metadata or candidate collection lists.
/// 4. Probes are staggered with `inter_probe_delay`.
///
/// # Errors
/// Returns [`ProviderError::InvalidFilter`] if candidate list is empty.
pub fn sample_candidates_private(
    candidates: &[CandidateEndpoint],
    config: &PrivateLatencyConfig,
    probe: &dyn RttProbe,
    now_ms: i64,
) -> Result<Vec<LatencySample>, ProviderError> {
    if candidates.is_empty() {
        return Err(ProviderError::InvalidFilter(
            "candidate list for latency sampling cannot be empty".to_string(),
        ));
    }

    let max_pool = config.max_candidates.min(MAX_CANDIDATE_POOL);
    let selected_candidates = &candidates[..candidates.len().min(max_pool)];

    let mut samples = Vec::with_capacity(selected_candidates.len());

    for (idx, candidate) in selected_candidates.iter().enumerate() {
        if idx > 0 && config.inter_probe_delay > Duration::ZERO {
            std::thread::sleep(config.inter_probe_delay);
        }

        let mut rtts = Vec::new();
        let mut timeouts = 0usize;

        for _ in 0..config.probes_per_candidate {
            match probe.probe(candidate.endpoint, config.probe_timeout) {
                Some(dur) => {
                    let ms = u32::try_from(dur.as_millis()).unwrap_or(u32::MAX);
                    rtts.push(ms);
                }
                None => {
                    timeouts += 1;
                }
            }
        }

        let total_probes = config.probes_per_candidate;
        let loss_percent = if total_probes == 0 {
            100.0
        } else {
            #[allow(clippy::cast_precision_loss)]
            let loss = (timeouts as f64 / total_probes as f64) * 100.0;
            #[allow(clippy::cast_possible_truncation)]
            let loss_f32 = loss as f32;
            loss_f32
        };

        if rtts.is_empty() {
            samples.push(LatencySample {
                server_id: candidate.server_id.clone(),
                endpoint: candidate.endpoint,
                min_rtt_ms: u32::MAX,
                median_rtt_ms: u32::MAX,
                ewma_rtt_ms: u32::MAX,
                jitter_ms: 0,
                packet_loss_percent: loss_percent,
                sampled_at_unix_ms: now_ms,
            });
            continue;
        }

        rtts.sort_unstable();
        let min_rtt = rtts[0];
        let median_rtt = rtts[rtts.len() / 2];
        let jitter = calculate_jitter(&rtts);

        let mut ewma = None;
        for &r in &rtts {
            ewma = Some(calculate_ewma(ewma, f64::from(r), config.ewma_alpha));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ewma_ms = ewma.map_or(median_rtt, |v| {
            v.round().clamp(0.0, f64::from(u32::MAX)) as u32
        });

        samples.push(LatencySample {
            server_id: candidate.server_id.clone(),
            endpoint: candidate.endpoint,
            min_rtt_ms: min_rtt,
            median_rtt_ms: median_rtt,
            ewma_rtt_ms: ewma_ms,
            jitter_ms: jitter,
            packet_loss_percent: loss_percent,
            sampled_at_unix_ms: now_ms,
        });
    }

    Ok(samples)
}
