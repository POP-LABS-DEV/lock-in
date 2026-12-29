//! Dynamic server pool rotation and generation-pinned flow draining (Milestone P9).
//!
//! Provides automated IP rotation triggered by duration intervals (10m, 30m, 1h)
//! or data volume thresholds (500MB, 1GB), cryptographically secure server selection
//! from an authorized pool of `WireGuard` and `OpenVPN` tunnels, integration with
//! forward generation pinning ($N \to N+1$), and bounded flow draining deadlines.

use std::collections::{HashMap, HashSet};

use ring::rand::{SecureRandom, SystemRandom};
use thiserror::Error;

use crate::forward::{Forwarder, RouteEntry};

pub const TEN_MINUTES_MS: u64 = 10 * 60 * 1000;
pub const THIRTY_MINUTES_MS: u64 = 30 * 60 * 1000;
pub const ONE_HOUR_MS: u64 = 60 * 60 * 1000;

pub const FIVE_HUNDRED_MB_BYTES: u64 = 500 * 1024 * 1024;
pub const ONE_GB_BYTES: u64 = 1024 * 1024 * 1024;

pub const DEFAULT_MAX_DRAIN_DEADLINE_MS: u64 = 300_000; // 5 minutes
pub const OLD_GEN_IDLE_DRAIN_MS: u64 = 60_000; // 60s idle pinning

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RotationError {
    #[error("server pool is empty or has no enabled servers")]
    EmptyPool,
    #[error("selected server '{0}' is not in the authorized pool")]
    UnauthorizedServer(String),
    #[error("cryptographic random number generation failed")]
    RngFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerProtocol {
    WireGuard,
    OpenVpn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolServer {
    pub id: String,
    pub protocol: ServerProtocol,
    pub endpoint: String,
    pub weight: u32,
    pub enabled: bool,
}

impl PoolServer {
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        protocol: ServerProtocol,
        endpoint: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            protocol,
            endpoint: endpoint.into(),
            weight: 1,
            enabled: true,
        }
    }

    #[must_use]
    pub fn with_weight(mut self, weight: u32) -> Self {
        self.weight = weight.max(1);
        self
    }
}

pub struct ServerPool {
    servers: HashMap<String, PoolServer>,
    authorized: HashSet<String>,
    rng: SystemRandom,
}

impl Default for ServerPool {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerPool {
    #[must_use]
    pub fn new() -> Self {
        Self {
            servers: HashMap::new(),
            authorized: HashSet::new(),
            rng: SystemRandom::new(),
        }
    }

    pub fn add_server(&mut self, server: PoolServer) {
        self.authorized.insert(server.id.clone());
        self.servers.insert(server.id.clone(), server);
    }

    pub fn remove_server(&mut self, id: &str) -> bool {
        self.authorized.remove(id);
        self.servers.remove(id).is_some()
    }

    pub fn set_server_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(server) = self.servers.get_mut(id) {
            server.enabled = enabled;
            true
        } else {
            false
        }
    }

    pub fn authorize(&mut self, id: impl Into<String>) {
        self.authorized.insert(id.into());
    }

    pub fn deauthorize(&mut self, id: &str) {
        self.authorized.remove(id);
    }

    #[must_use]
    pub fn is_authorized(&self, id: &str) -> bool {
        self.authorized.contains(id)
    }

    #[must_use]
    pub fn servers(&self) -> &HashMap<String, PoolServer> {
        &self.servers
    }

    #[must_use]
    pub fn server(&self, id: &str) -> Option<&PoolServer> {
        self.servers.get(id)
    }

    /// Cryptographically secure selection from the authorized pool of WireGuard/OpenVPN tunnels.
    ///
    /// If multiple servers are available, avoids re-selecting `current_id` to ensure rotation.
    ///
    /// # Errors
    ///
    /// Returns [`RotationError::EmptyPool`] if no authorized and enabled servers exist.
    /// Returns [`RotationError::RngFailed`] if the system cryptographic RNG fails.
    pub fn select_next(&self, current_id: Option<&str>) -> Result<PoolServer, RotationError> {
        let candidates: Vec<&PoolServer> = self
            .servers
            .values()
            .filter(|s| s.enabled && self.authorized.contains(&s.id))
            .collect();

        if candidates.is_empty() {
            return Err(RotationError::EmptyPool);
        }

        // If more than one candidate, prefer rotating away from current_id
        let pool = if candidates.len() > 1 {
            if let Some(curr) = current_id {
                let filtered: Vec<&PoolServer> = candidates
                    .iter()
                    .copied()
                    .filter(|s| s.id != curr)
                    .collect();
                if filtered.is_empty() {
                    candidates
                } else {
                    filtered
                }
            } else {
                candidates
            }
        } else {
            candidates
        };

        let total_weight: u64 = pool.iter().map(|s| u64::from(s.weight)).sum();
        if total_weight == 0 {
            return Err(RotationError::EmptyPool);
        }

        let mut random_bytes = [0u8; 8];
        self.rng
            .fill(&mut random_bytes)
            .map_err(|_| RotationError::RngFailed)?;
        let rand_val = u64::from_le_bytes(random_bytes) % total_weight;

        let mut cumulative = 0u64;
        for s in &pool {
            cumulative = cumulative.saturating_add(u64::from(s.weight));
            if rand_val < cumulative {
                if !self.authorized.contains(&s.id) {
                    return Err(RotationError::UnauthorizedServer(s.id.clone()));
                }
                return Ok((*s).clone());
            }
        }

        // Fallback to first candidate
        let chosen = pool[0].clone();
        if !self.authorized.contains(&chosen.id) {
            return Err(RotationError::UnauthorizedServer(chosen.id));
        }
        Ok(chosen)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotationTrigger {
    IntervalOnly,
    VolumeOnly,
    IntervalOrVolume,
    ManualOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotationPolicy {
    pub trigger: RotationTrigger,
    pub interval_ms: u64,
    pub volume_threshold_bytes: u64,
    pub max_drain_deadline_ms: u64,
}

impl RotationPolicy {
    #[must_use]
    pub fn by_interval(interval_ms: u64) -> Self {
        Self {
            trigger: RotationTrigger::IntervalOnly,
            interval_ms,
            volume_threshold_bytes: 0,
            max_drain_deadline_ms: DEFAULT_MAX_DRAIN_DEADLINE_MS,
        }
    }

    #[must_use]
    pub fn by_volume(volume_threshold_bytes: u64) -> Self {
        Self {
            trigger: RotationTrigger::VolumeOnly,
            interval_ms: 0,
            volume_threshold_bytes,
            max_drain_deadline_ms: DEFAULT_MAX_DRAIN_DEADLINE_MS,
        }
    }

    #[must_use]
    pub fn combined(interval_ms: u64, volume_threshold_bytes: u64) -> Self {
        Self {
            trigger: RotationTrigger::IntervalOrVolume,
            interval_ms,
            volume_threshold_bytes,
            max_drain_deadline_ms: DEFAULT_MAX_DRAIN_DEADLINE_MS,
        }
    }

    #[must_use]
    pub fn manual() -> Self {
        Self {
            trigger: RotationTrigger::ManualOnly,
            interval_ms: 0,
            volume_threshold_bytes: 0,
            max_drain_deadline_ms: DEFAULT_MAX_DRAIN_DEADLINE_MS,
        }
    }

    #[must_use]
    pub fn with_drain_deadline(mut self, deadline_ms: u64) -> Self {
        self.max_drain_deadline_ms = deadline_ms;
        self
    }

    #[must_use]
    pub fn should_rotate(&self, elapsed_ms: u64, volume_bytes: u64) -> bool {
        match self.trigger {
            RotationTrigger::IntervalOnly => self.interval_ms > 0 && elapsed_ms >= self.interval_ms,
            RotationTrigger::VolumeOnly => {
                self.volume_threshold_bytes > 0 && volume_bytes >= self.volume_threshold_bytes
            }
            RotationTrigger::IntervalOrVolume => {
                (self.interval_ms > 0 && elapsed_ms >= self.interval_ms)
                    || (self.volume_threshold_bytes > 0
                        && volume_bytes >= self.volume_threshold_bytes)
            }
            RotationTrigger::ManualOnly => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotationEvent {
    pub old_generation: u64,
    pub new_generation: u64,
    pub previous_server_id: Option<String>,
    pub new_server: PoolServer,
    pub rotated_at_unix_ms: i64,
    pub drain_deadline_unix_ms: i64,
}

pub struct RotationManager {
    pub policy: RotationPolicy,
    pub pool: ServerPool,
    current_generation: u64,
    current_server_id: Option<String>,
    last_rotation_unix_ms: i64,
    accumulated_bytes: u64,
}

impl RotationManager {
    #[must_use]
    pub fn new(
        policy: RotationPolicy,
        pool: ServerPool,
        initial_gen: u64,
        now_unix_ms: i64,
    ) -> Self {
        Self {
            policy,
            pool,
            current_generation: initial_gen,
            current_server_id: None,
            last_rotation_unix_ms: now_unix_ms,
            accumulated_bytes: 0,
        }
    }

    pub fn record_traffic(&mut self, bytes: u64) {
        self.accumulated_bytes = self.accumulated_bytes.saturating_add(bytes);
    }

    #[must_use]
    pub fn should_rotate(&self, now_unix_ms: i64) -> bool {
        let elapsed =
            u64::try_from(now_unix_ms.saturating_sub(self.last_rotation_unix_ms)).unwrap_or(0);
        self.policy.should_rotate(elapsed, self.accumulated_bytes)
    }

    #[must_use]
    pub fn current_generation(&self) -> u64 {
        self.current_generation
    }

    #[must_use]
    pub fn current_server_id(&self) -> Option<&str> {
        self.current_server_id.as_deref()
    }

    #[must_use]
    pub fn last_rotation_unix_ms(&self) -> i64 {
        self.last_rotation_unix_ms
    }

    #[must_use]
    pub fn accumulated_bytes(&self) -> u64 {
        self.accumulated_bytes
    }

    /// Triggers rotation to the next server: advances generation $N \to N+1$, sets bounded drain deadline
    /// on generation $N$, and activates generation $N+1$ in the forwarder.
    ///
    /// # Errors
    ///
    /// Returns [`RotationError`] if the server pool selection fails.
    pub fn rotate(
        &mut self,
        forwarder: &mut Forwarder,
        route: RouteEntry,
        now_unix_ms: i64,
    ) -> Result<RotationEvent, RotationError> {
        let next_server = self.pool.select_next(self.current_server_id.as_deref())?;
        let old_gen = self.current_generation;
        let new_gen = old_gen.saturating_add(1);
        let drain_ms = i64::try_from(self.policy.max_drain_deadline_ms).unwrap_or(i64::MAX);

        forwarder.rotate(new_gen, route, Some(drain_ms), now_unix_ms);

        let previous_server_id = self.current_server_id.take();
        self.current_server_id = Some(next_server.id.clone());
        self.current_generation = new_gen;
        self.last_rotation_unix_ms = now_unix_ms;
        self.accumulated_bytes = 0;

        Ok(RotationEvent {
            old_generation: old_gen,
            new_generation: new_gen,
            previous_server_id,
            new_server: next_server,
            rotated_at_unix_ms: now_unix_ms,
            drain_deadline_unix_ms: now_unix_ms.saturating_add(drain_ms),
        })
    }
}
