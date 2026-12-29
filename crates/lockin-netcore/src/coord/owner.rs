//! Coordinator storage. Observed facts and desired intent live on one snapshot.

use std::collections::HashMap;

use lockin_proto::network::v1::{
    CaptureState, NetworkCommandResult, NetworkCommandStatus, NetworkConfig, NetworkRuntimeState,
    ObservedEgress, OperationPhase, PeerContact, ResolverHealth, RouteUsability,
    network_command::Action,
};

use super::facts::{
    CapturePlatform, ESTABLISH_TIMEOUT_MS, capture_of, peer_of, phase_of, resolver_of, route_of,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LiveKind {
    Capture,
    Hop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Inflight {
    pub request_id: String,
    pub generation: u64,
    pub kind: LiveKind,
    pub deadline_ms: Option<u64>,
}

pub struct Coordinator<P, R> {
    session_epoch: u64,
    pub(super) platform: P,
    pub(super) protocol: R,
    pub(super) state: NetworkRuntimeState,
    next_generation: u64,
    pub(super) inflight: Option<Inflight>,
    pub(super) cancelled_requests: Vec<String>,
    pub(super) cancelled_generations: Vec<u64>,
    /// Commands that passed the revision check, keyed by their own request id.
    pub(super) remembered: HashMap<String, Action>,
    pub(super) route_until_ms: Option<u64>,
    pub(super) resolver_until_ms: Option<u64>,
    /// Generation last passed to `platform.teardown`. Zero names no stop.
    pub(super) teardown_generation: u64,
    /// Revision the last started profile took. Zero means `begin_hop` has not assigned one.
    pub(super) hop_revision: u64,
    pub(super) hop_id: String,
    /// A later profile replaced an earlier one. An unstamped fact is no longer this hop.
    pub(super) hop_switched: bool,
}

impl<P, R> Coordinator<P, R> {
    #[must_use]
    pub fn new(session_epoch: u64, platform: P, protocol: R) -> Self {
        Self {
            session_epoch,
            platform,
            protocol,
            state: NetworkRuntimeState {
                session_epoch,
                android_capture: i32::from(CaptureState::Absent),
                operation_phase: i32::from(OperationPhase::Disabled),
                intent: Some(NetworkConfig::default()),
                ..NetworkRuntimeState::default()
            },
            next_generation: 0,
            inflight: None,
            cancelled_requests: Vec::new(),
            cancelled_generations: Vec::new(),
            remembered: HashMap::new(),
            route_until_ms: None,
            resolver_until_ms: None,
            teardown_generation: 0,
            hop_revision: 0,
            hop_id: String::new(),
            hop_switched: false,
        }
    }

    /// Revision `begin_hop` assigned to the profile it started. Zero means none yet.
    #[must_use]
    pub fn hop_revision(&self) -> u64 {
        self.hop_revision
    }

    /// After a profile switch, only that hop's revision applies.
    /// Before a switch, a fact with no revision still belongs to this capture.
    pub(super) fn hop_matches(&self, revision: u64) -> bool {
        if self.hop_switched {
            revision == self.hop_revision
        } else {
            revision == 0 || revision == self.hop_revision
        }
    }

    #[must_use]
    pub fn state(&self) -> &NetworkRuntimeState {
        &self.state
    }

    #[must_use]
    pub fn platform(&self) -> &P {
        &self.platform
    }

    pub fn platform_mut(&mut self) -> &mut P {
        &mut self.platform
    }

    #[must_use]
    pub(crate) fn protocol(&self) -> &R {
        &self.protocol
    }

    pub(super) fn seen_ok(&self, seen_revision: u64) -> bool {
        seen_revision == self.state.state_revision
    }

    pub(super) fn outcome(
        &self,
        request_id: &str,
        seen_revision: u64,
        status: NetworkCommandStatus,
    ) -> NetworkCommandResult {
        NetworkCommandResult {
            request_id: request_id.to_owned(),
            seen_revision,
            status: i32::from(status),
            resource_generation: self.state.resource_generation,
            state_revision: self.state.state_revision,
        }
    }

    pub(super) fn publish(&mut self, now_monotonic_ms: u64, command_id: &str) {
        self.state.state_revision = self.state.state_revision.saturating_add(1);
        self.state.observed_monotonic_ms = now_monotonic_ms;
        self.state.session_epoch = self.session_epoch;
        if !command_id.is_empty() {
            command_id.clone_into(&mut self.state.command_id);
        }
    }

    pub(super) fn bump_intent(&mut self) {
        let intent = self.intent_mut();
        intent.revision = intent.revision.saturating_add(1);
    }

    pub(super) fn alloc_generation(&mut self) -> u64 {
        self.next_generation = self.next_generation.saturating_add(1);
        self.next_generation
    }

    /// Zero names no generation. A cancelled or foreign generation is not the live owner.
    pub(super) fn owns(&self, generation: u64) -> bool {
        generation != 0
            && generation == self.state.resource_generation
            && !self.cancelled_generations.contains(&generation)
    }

    pub(super) fn push_draining(&mut self, generation: u64) {
        if generation != 0 && !self.state.draining_generation.contains(&generation) {
            self.state.draining_generation.push(generation);
        }
    }

    pub(super) fn set_phase(&mut self, phase: OperationPhase) {
        self.state.operation_phase = i32::from(phase);
    }

    pub(super) fn set_capture(&mut self, capture: CaptureState) {
        self.state.android_capture = i32::from(capture);
    }

    pub(super) fn set_peer(&mut self, peer: PeerContact) {
        self.state.peer_contact = i32::from(peer);
    }

    pub(super) fn set_route(&mut self, route: RouteUsability) {
        self.state.route_usability = i32::from(route);
    }

    pub(super) fn set_resolver(&mut self, health: ResolverHealth) {
        self.state.resolver_health = i32::from(health);
    }

    pub(super) fn set_observed_egress(&mut self, egress: ObservedEgress) {
        self.state.egress = i32::from(egress);
    }

    pub(super) fn intent(&self) -> &NetworkConfig {
        self.state
            .intent
            .as_ref()
            .unwrap_or_else(|| unreachable!("coordinator stores intent"))
    }

    pub(super) fn intent_mut(&mut self) -> &mut NetworkConfig {
        self.state.intent.get_or_insert_with(NetworkConfig::default)
    }

    /// Drops route or resolver evidence that has aged off the monotonic clock.
    /// Expired evidence becomes unknown or missing. It does not stay verified.
    pub(super) fn expire(&mut self, now_monotonic_ms: u64) -> bool {
        let mut changed = false;
        if self
            .route_until_ms
            .is_some_and(|until| now_monotonic_ms >= until)
        {
            if matches!(
                route_of(&self.state),
                RouteUsability::Verified | RouteUsability::Failed | RouteUsability::Unverified
            ) {
                self.set_route(RouteUsability::Unknown);
                if phase_of(&self.state) == OperationPhase::Reconnecting
                    && capture_is_up(&self.state)
                    && peer_of(&self.state) != PeerContact::Handshake
                {
                    self.set_phase(OperationPhase::LocalReady);
                }
                changed = true;
            }
            self.route_until_ms = None;
        }
        if self
            .resolver_until_ms
            .is_some_and(|until| now_monotonic_ms >= until)
        {
            if matches!(
                resolver_of(&self.state),
                ResolverHealth::Ready | ResolverHealth::Failing
            ) {
                self.set_resolver(ResolverHealth::Unspecified);
                changed = true;
            }
            self.resolver_until_ms = None;
        }
        changed
    }

    pub(super) fn establish_timed_out(&self, now_monotonic_ms: u64) -> bool {
        let Some(inflight) = &self.inflight else {
            return false;
        };
        if inflight.kind != LiveKind::Capture {
            return false;
        }
        let Some(deadline) = inflight.deadline_ms else {
            return false;
        };
        if now_monotonic_ms < deadline {
            return false;
        }
        phase_of(&self.state) == OperationPhase::Starting
            || capture_of(&self.state) == CaptureState::Establishing
    }
}

impl<P: CapturePlatform, R> Coordinator<P, R> {
    /// Quarantine a capture that never came up. The snapshot is Failed, not Connected.
    pub(super) fn fail_establish(&mut self, now_monotonic_ms: u64) -> NetworkCommandResult {
        let request_id = self
            .inflight
            .as_ref()
            .map_or_default(|item| item.request_id.clone());
        let seen = self.state.state_revision;
        let generation = self.state.resource_generation;
        if generation != 0 {
            self.platform.teardown(generation);
            self.push_draining(generation);
            self.cancelled_generations.push(generation);
        }
        self.state.resource_generation = 0;
        self.set_capture(CaptureState::Absent);
        self.set_phase(OperationPhase::Error);
        self.inflight = None;
        self.publish(now_monotonic_ms, &request_id);
        self.outcome(&request_id, seen, NetworkCommandStatus::Failed)
    }
}

#[derive(Debug)]
pub(super) enum Tick {
    /// Establish missed its deadline. The caller must not start a new operation.
    Timeout(NetworkCommandResult),
    /// Health evidence aged out and a new revision was published.
    Expired(NetworkCommandResult),
    Quiet,
}

impl<P: CapturePlatform, R> Coordinator<P, R> {
    /// Clock pass. A timed-out establish is Failed and stops the call. Expiry publishes
    /// and leaves the caller to honor `seen_revision` against that new snapshot.
    pub(super) fn tick(&mut self, now_monotonic_ms: u64) -> Tick {
        if self.establish_timed_out(now_monotonic_ms) {
            return Tick::Timeout(self.fail_establish(now_monotonic_ms));
        }
        if self.expire(now_monotonic_ms) {
            let seen = self.state.state_revision;
            self.publish(now_monotonic_ms, "");
            return Tick::Expired(self.outcome("", seen, NetworkCommandStatus::Accepted));
        }
        Tick::Quiet
    }
}

pub(super) fn deadline_from(now_monotonic_ms: u64) -> u64 {
    now_monotonic_ms.saturating_add(ESTABLISH_TIMEOUT_MS)
}

pub(super) fn capture_is_up(state: &NetworkRuntimeState) -> bool {
    capture_of(state) == CaptureState::Up
}

pub(super) fn hop_is_up(state: &NetworkRuntimeState) -> bool {
    peer_of(state) == PeerContact::Handshake && phase_of(state) == OperationPhase::Connected
}
