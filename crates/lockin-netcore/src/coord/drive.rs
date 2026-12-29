//! Capture establish, teardown, and hop transitions.

use lockin_proto::network::v1::{
    CaptureState, DesiredSwitch, EgressIntent, NetworkCommandResult, NetworkCommandStatus,
    ObservedEgress, OperationPhase, PeerContact, ProfileHoldKind, ProfileSelection, ResolverHealth,
    RouteUsability,
};

use super::facts::{
    CapturePlatform, CaptureStart, HopProtocol, HopStart, desired, egress_of, hold_of,
    observed_egress, peer_of, phase_of, same_selection, tunnel_id,
};
use super::owner::{Coordinator, Inflight, LiveKind, capture_is_up, deadline_from, hop_is_up};

impl<P: CapturePlatform, R: HopProtocol> Coordinator<P, R> {
    pub(super) fn begin_capture(
        &mut self,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        let generation = self.alloc_generation();
        self.state.resource_generation = generation;
        self.resume_establish(generation, request_id, seen, now_monotonic_ms)
    }

    /// Consent for a still-live request. Reuses the generation. Does not allocate another.
    pub(super) fn resume_establish(
        &mut self,
        generation: u64,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        let outcome = self.platform.establish(generation);
        let (status, deadline) = match outcome {
            CaptureStart::PermissionRequired => {
                self.set_phase(OperationPhase::PermissionRequired);
                self.set_capture(CaptureState::PermissionRequired);
                (NetworkCommandStatus::Pending, None)
            }
            CaptureStart::Establishing => {
                self.set_phase(OperationPhase::Starting);
                self.set_capture(CaptureState::Establishing);
                (
                    NetworkCommandStatus::Pending,
                    Some(deadline_from(now_monotonic_ms)),
                )
            }
            CaptureStart::Up => {
                self.set_capture(CaptureState::Up);
                self.set_phase(OperationPhase::LocalReady);
                self.set_peer(PeerContact::None);
                self.write_local_egress();
                (NetworkCommandStatus::Applied, None)
            }
            CaptureStart::Failed => {
                self.set_capture(CaptureState::Absent);
                self.set_phase(OperationPhase::Error);
                (NetworkCommandStatus::Failed, None)
            }
        };
        if status == NetworkCommandStatus::Pending {
            self.inflight = Some(Inflight {
                request_id: request_id.to_owned(),
                generation,
                kind: LiveKind::Capture,
                deadline_ms: deadline,
            });
        } else {
            self.inflight = None;
        }
        self.publish(now_monotonic_ms, request_id);
        self.outcome(request_id, seen, status)
    }

    pub(super) fn begin_stop(
        &mut self,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        let generation = self.state.resource_generation;
        if generation != 0 {
            if hop_is_up(&self.state)
                || matches!(
                    phase_of(&self.state),
                    OperationPhase::Connecting | OperationPhase::Reconnecting
                )
            {
                self.protocol.disconnect(generation);
            }
            self.platform.teardown(generation);
            self.push_draining(generation);
            self.cancelled_generations.push(generation);
            self.teardown_generation = generation;
        }
        self.inflight = None;
        self.state.resource_generation = 0;
        self.set_phase(OperationPhase::Stopping);
        self.publish(now_monotonic_ms, request_id);
        self.outcome(request_id, seen, NetworkCommandStatus::Pending)
    }

    pub(super) fn begin_hop(
        &mut self,
        tunnel_id: &str,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        let generation = self.state.resource_generation;
        if !self.owns(generation) || !capture_is_up(&self.state) {
            self.publish(now_monotonic_ms, request_id);
            return self.outcome(request_id, seen, NetworkCommandStatus::Failed);
        }
        if self
            .inflight
            .as_ref()
            .is_some_and(|item| item.kind == LiveKind::Hop && item.generation == generation)
            && self.hop_id == tunnel_id
        {
            self.publish(now_monotonic_ms, request_id);
            return self.outcome(request_id, seen, NetworkCommandStatus::Pending);
        }
        // Facts carry the capture generation and no profile id. Drop the previous
        // hop's health before this connect so it is not read as the new profile.
        // The capture generation stays. This revision is what a later fact must carry.
        let next_hop = self.hop_revision.saturating_add(1);
        if !self.hop_id.is_empty() && self.hop_id != tunnel_id {
            self.hop_switched = true;
        }
        self.hop_revision = next_hop;
        tunnel_id.clone_into(&mut self.hop_id);
        self.set_peer(PeerContact::None);
        self.set_route(RouteUsability::Unspecified);
        self.set_resolver(ResolverHealth::Unspecified);
        self.route_until_ms = None;
        self.resolver_until_ms = None;
        let status = match self.protocol.connect(generation, tunnel_id, next_hop) {
            HopStart::Delayed => {
                self.set_phase(OperationPhase::Connecting);
                self.inflight = Some(Inflight {
                    request_id: request_id.to_owned(),
                    generation,
                    kind: LiveKind::Hop,
                    deadline_ms: None,
                });
                NetworkCommandStatus::Pending
            }
            HopStart::Handshake => {
                self.note_live_handshake();
                self.inflight = None;
                NetworkCommandStatus::Applied
            }
            HopStart::Failed => {
                self.set_phase(OperationPhase::Error);
                self.inflight = None;
                NetworkCommandStatus::Failed
            }
        };
        self.publish(now_monotonic_ms, request_id);
        self.outcome(request_id, seen, status)
    }

    /// Profile disconnect and pause keep the local engine. They do not tear the capture down.
    pub(super) fn drop_hop(
        &mut self,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
        status: NetworkCommandStatus,
    ) -> NetworkCommandResult {
        let generation = self.state.resource_generation;
        self.set_observed_egress(observed_egress(egress_of(self.intent().egress)));
        // A handshake that already died is not "up" and is not "connecting", so the
        // old check left the server loaded. The filter then treats every packet as
        // a dead VPN. Disconnect clears that flag and leaves capture up.
        self.protocol.disconnect(generation);
        if capture_is_up(&self.state) {
            self.set_peer(PeerContact::None);
            self.set_phase(OperationPhase::LocalReady);
        }
        if self
            .inflight
            .as_ref()
            .is_some_and(|item| item.kind == LiveKind::Hop)
        {
            self.inflight = None;
        }
        self.publish(now_monotonic_ms, request_id);
        self.outcome(request_id, seen, status)
    }

    pub(super) fn note_live_handshake(&mut self) {
        // Handshake is not resolver health and not route usability.
        self.set_peer(PeerContact::Handshake);
        self.set_phase(OperationPhase::Connected);
        self.set_observed_egress(lockin_proto::network::v1::ObservedEgress::PrivacyHop);
    }

    pub(super) fn os_always_on_holds(&self) -> bool {
        lockin_proto::network::v1::AlwaysOnObservation::try_from(self.state.os_always_on)
            .unwrap_or(lockin_proto::network::v1::AlwaysOnObservation::Unspecified)
            == lockin_proto::network::v1::AlwaysOnObservation::On
    }

    pub(super) fn networking_already(&self, next: DesiredSwitch) -> bool {
        match next {
            DesiredSwitch::Enabled => capture_is_up(&self.state) && self.capture_healthy(),
            DesiredSwitch::Disabled => {
                !capture_is_up(&self.state)
                    && phase_of(&self.state) == OperationPhase::Disabled
                    && self.state.resource_generation == 0
            }
            DesiredSwitch::Unspecified => false,
        }
    }

    pub(super) fn capture_healthy(&self) -> bool {
        matches!(
            phase_of(&self.state),
            OperationPhase::LocalReady
                | OperationPhase::Connected
                | OperationPhase::Connecting
                | OperationPhase::Reconnecting
                | OperationPhase::Degraded
                | OperationPhase::Switching
        )
    }

    pub(super) fn inflight_capture(&self) -> bool {
        self.inflight
            .as_ref()
            .is_some_and(|item| item.kind == LiveKind::Capture)
    }

    pub(super) fn same_effective(&self, profile: &ProfileSelection) -> bool {
        if !same_selection(self.intent().selected_profile.as_ref(), profile) {
            return false;
        }
        if desired(self.intent().networking) != DesiredSwitch::Enabled
            || !capture_is_up(&self.state)
        {
            return false;
        }
        match tunnel_id(profile) {
            Some(_) => hop_is_up(&self.state),
            None => {
                phase_of(&self.state) == OperationPhase::LocalReady
                    && peer_of(&self.state) != PeerContact::Handshake
            }
        }
    }

    /// Capture is up. Record the chosen policy. A required `WireGuard` route stays closed.
    pub(super) fn write_local_egress(&mut self) {
        let want = egress_of(self.intent().egress);
        if want == EgressIntent::Block {
            self.set_observed_egress(ObservedEgress::Block);
            return;
        }
        let wireguard = self
            .intent()
            .selected_profile
            .as_ref()
            .and_then(tunnel_id)
            .is_some();
        let manual_local = hold_of(&self.state) == ProfileHoldKind::ManualDisconnect
            && want == EgressIntent::LocalDirect;
        if wireguard && !manual_local {
            return;
        }
        if want == EgressIntent::LocalDirect {
            self.set_observed_egress(ObservedEgress::LocalDirect);
        }
    }
}
