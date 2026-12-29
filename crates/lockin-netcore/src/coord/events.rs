//! Platform and protocol facts. Each fact updates only its own field.

use lockin_proto::network::v1::{
    AlwaysOnObservation, CaptureState, DesiredSwitch, EgressIntent, FilteringActivation,
    LockdownObservation, NetworkCommandResult, NetworkCommandStatus, ObservedEgress,
    OperationPhase, PeerContact, ProfileHoldKind, ResolverHealth, RouteUsability,
};

use super::facts::{
    CapturePlatform, HopProtocol, PlatformFact, ProtocolFact, capture_of, desired, egress_of,
    hold_of, peer_of, phase_of, resume_at, tunnel_id,
};
use super::owner::{Coordinator, Tick, capture_is_up, hop_is_up};

impl<P: CapturePlatform, R: HopProtocol> Coordinator<P, R> {
    #[must_use]
    pub fn on_platform(
        &mut self,
        fact: PlatformFact,
        now_monotonic_ms: u64,
        now_unix_ms: i64,
    ) -> NetworkCommandResult {
        if let Tick::Timeout(result) = self.tick(now_monotonic_ms) {
            return result;
        }
        match fact {
            PlatformFact::Consent { request_id } => self.consent(&request_id, now_monotonic_ms),
            PlatformFact::CaptureUp { generation } => self.capture_up(generation, now_monotonic_ms),
            PlatformFact::CaptureGone { generation } => {
                self.capture_lost(generation, false, now_monotonic_ms)
            }
            PlatformFact::CaptureRevoked { generation } => {
                self.capture_lost(generation, true, now_monotonic_ms)
            }
            PlatformFact::TeardownFinished { generation } => {
                self.teardown_finished(generation, now_monotonic_ms)
            }
            PlatformFact::QueuedStop { generation } => {
                self.queued_stop(generation, now_monotonic_ms)
            }
            PlatformFact::AlwaysOn(observation) => {
                self.note_always_on(observation, now_monotonic_ms)
            }
            PlatformFact::Lockdown(observation) => {
                self.note_lockdown(observation, now_monotonic_ms)
            }
            PlatformFact::Filtering(activation) => {
                self.note_filtering(activation, now_monotonic_ms)
            }
            PlatformFact::OnDemandConnect => self.on_demand(now_monotonic_ms, now_unix_ms),
            PlatformFact::OnDemandLeave => self.on_demand_leave(now_monotonic_ms),
        }
    }

    #[must_use]
    pub fn on_protocol(
        &mut self,
        fact: ProtocolFact,
        now_monotonic_ms: u64,
        now_unix_ms: i64,
    ) -> NetworkCommandResult {
        let _ = now_unix_ms;
        if let Tick::Timeout(result) = self.tick(now_monotonic_ms) {
            return result;
        }
        match fact {
            ProtocolFact::DirectReady { generation, hop } => {
                self.direct_ready(generation, hop, now_monotonic_ms)
            }
            ProtocolFact::Handshake { generation, hop } => {
                self.handshake(generation, hop, now_monotonic_ms)
            }
            ProtocolFact::Peer {
                generation,
                contact,
            } => self.peer_contact(generation, contact, now_monotonic_ms),
            ProtocolFact::Dns {
                generation,
                health,
                until_monotonic_ms,
                hop,
            } => self.dns(
                generation,
                hop,
                health,
                until_monotonic_ms,
                now_monotonic_ms,
            ),
            ProtocolFact::Route {
                generation,
                usability,
                until_monotonic_ms,
                hop,
            } => self.route(
                generation,
                hop,
                usability,
                until_monotonic_ms,
                now_monotonic_ms,
            ),
        }
    }

    fn consent(&mut self, request_id: &str, now_monotonic_ms: u64) -> NetworkCommandResult {
        if self
            .cancelled_requests
            .iter()
            .any(|cancelled| cancelled == request_id)
        {
            return self.outcome(
                request_id,
                self.state.state_revision,
                NetworkCommandStatus::Cancelled,
            );
        }
        let Some(generation) = self.inflight.as_ref().and_then(|item| {
            (item.request_id == request_id
                && (phase_of(&self.state) == OperationPhase::PermissionRequired
                    || capture_of(&self.state) == CaptureState::PermissionRequired))
                .then_some(item.generation)
        }) else {
            return self.leave();
        };
        let seen = self.state.state_revision;
        self.resume_establish(generation, request_id, seen, now_monotonic_ms)
    }

    fn capture_up(&mut self, generation: u64, now_monotonic_ms: u64) -> NetworkCommandResult {
        let waiting = phase_of(&self.state) == OperationPhase::Starting
            || capture_of(&self.state) == CaptureState::Establishing;
        if !self.owns(generation) || !waiting {
            return self.leave();
        }
        let request_id = self
            .inflight
            .as_ref()
            .map_or_default(|item| item.request_id.clone());
        let seen = self.state.state_revision;
        self.set_capture(CaptureState::Up);
        self.set_phase(OperationPhase::LocalReady);
        self.set_peer(PeerContact::None);
        self.write_local_egress();
        self.inflight = None;
        let auto_tunnel = (!matches!(
            hold_of(&self.state),
            ProfileHoldKind::ManualDisconnect | ProfileHoldKind::PausedUntil
        ) && egress_of(self.intent().egress) != EgressIntent::Block)
            .then(|| {
                self.intent()
                    .selected_profile
                    .as_ref()
                    .and_then(tunnel_id)
                    .map(str::to_owned)
            })
            .flatten();
        if let Some(id) = auto_tunnel {
            let _ = self.begin_hop(&id, &request_id, seen, now_monotonic_ms);
            return self.outcome(&request_id, seen, NetworkCommandStatus::Applied);
        }
        self.publish(now_monotonic_ms, &request_id);
        self.outcome(&request_id, seen, NetworkCommandStatus::Applied)
    }

    fn capture_lost(
        &mut self,
        generation: u64,
        revoked: bool,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if !self.owns(generation) {
            return self.leave();
        }
        if matches!(
            peer_of(&self.state),
            PeerContact::Handshake | PeerContact::Lost
        ) {
            self.set_peer(PeerContact::Historical);
        }
        if revoked {
            self.set_capture(CaptureState::Revoked);
            self.set_phase(OperationPhase::Revoked);
            if !self.os_always_on_holds() {
                self.intent_mut().networking = i32::from(DesiredSwitch::Disabled);
                self.bump_intent();
            }
        } else {
            self.set_capture(CaptureState::Absent);
            self.set_phase(OperationPhase::Disabled);
        }
        if self.state.egress == i32::from(ObservedEgress::PrivacyHop) {
            self.set_observed_egress(ObservedEgress::Unspecified);
        }
        self.inflight = None;
        self.publish(now_monotonic_ms, "");
        self.outcome(
            "",
            self.state.state_revision.saturating_sub(1),
            NetworkCommandStatus::Accepted,
        )
    }

    fn teardown_finished(
        &mut self,
        generation: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if generation == 0 {
            return self.leave();
        }
        let draining = self.state.draining_generation.contains(&generation);
        let live = generation == self.state.resource_generation;
        if live && phase_of(&self.state) != OperationPhase::Stopping {
            return self.leave();
        }
        if !draining && !live {
            return self.leave();
        }
        self.state
            .draining_generation
            .retain(|item| *item != generation);
        let closing = generation == self.teardown_generation
            && phase_of(&self.state) == OperationPhase::Stopping
            && draining;
        if closing {
            self.teardown_generation = 0;
            if peer_of(&self.state) == PeerContact::Handshake {
                self.set_peer(PeerContact::Historical);
            }
            self.set_capture(CaptureState::Absent);
            self.set_phase(OperationPhase::Disabled);
        }
        if closing || draining {
            self.publish(now_monotonic_ms, "");
        }
        self.outcome(
            "",
            self.state.state_revision,
            NetworkCommandStatus::Accepted,
        )
    }

    fn queued_stop(&mut self, generation: u64, now_monotonic_ms: u64) -> NetworkCommandResult {
        if generation == 0 || generation != self.teardown_generation {
            return self.leave();
        }
        if phase_of(&self.state) != OperationPhase::Stopping {
            return self.leave();
        }
        self.teardown_finished(generation, now_monotonic_ms)
    }

    fn note_always_on(
        &mut self,
        observation: AlwaysOnObservation,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        self.state.os_always_on = i32::from(observation);
        self.publish(now_monotonic_ms, "");
        self.outcome(
            "",
            self.state.state_revision.saturating_sub(1),
            NetworkCommandStatus::Accepted,
        )
    }

    fn note_lockdown(
        &mut self,
        observation: LockdownObservation,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        self.state.os_lockdown = i32::from(observation);
        self.publish(now_monotonic_ms, "");
        self.outcome(
            "",
            self.state.state_revision.saturating_sub(1),
            NetworkCommandStatus::Accepted,
        )
    }

    fn note_filtering(
        &mut self,
        activation: FilteringActivation,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        self.state.filtering_activation = i32::from(activation);
        self.publish(now_monotonic_ms, "");
        self.outcome(
            "",
            self.state.state_revision.saturating_sub(1),
            NetworkCommandStatus::Accepted,
        )
    }

    /// On-demand is not `ConnectProfile`. Disabled networking, a revoked slot, and a manual hold stay.
    fn on_demand(&mut self, now_monotonic_ms: u64, now_unix_ms: i64) -> NetworkCommandResult {
        if desired(self.intent().networking) == DesiredSwitch::Disabled
            || capture_of(&self.state) == CaptureState::Revoked
        {
            return self.outcome(
                "",
                self.state.state_revision,
                NetworkCommandStatus::BlockedByPolicy,
            );
        }
        let mut released = false;
        match hold_of(&self.state) {
            ProfileHoldKind::ManualDisconnect => {
                return self.outcome(
                    "",
                    self.state.state_revision,
                    NetworkCommandStatus::BlockedByPolicy,
                );
            }
            ProfileHoldKind::PausedUntil => {
                let Some(until) = resume_at(self.intent_mut().pause_until.as_ref()) else {
                    return self.outcome(
                        "",
                        self.state.state_revision,
                        NetworkCommandStatus::BlockedByPolicy,
                    );
                };
                if now_unix_ms < until {
                    return self.outcome(
                        "",
                        self.state.state_revision,
                        NetworkCommandStatus::BlockedByPolicy,
                    );
                }
                self.intent_mut().profile_hold = i32::from(ProfileHoldKind::Automatic);
                self.bump_intent();
                released = true;
            }
            ProfileHoldKind::Automatic | ProfileHoldKind::Unspecified => {}
        }
        if !capture_is_up(&self.state) {
            let seen = self.state.state_revision;
            self.intent_mut().networking = i32::from(DesiredSwitch::Enabled);
            self.bump_intent();
            if self.inflight_capture() {
                self.publish(now_monotonic_ms, "");
                return self.outcome("", seen, NetworkCommandStatus::Pending);
            }
            return self.begin_capture("", seen, now_monotonic_ms);
        }
        if hop_is_up(&self.state) && capture_is_up(&self.state) {
            if released {
                self.publish(now_monotonic_ms, "");
            }
            return self.outcome("", self.state.state_revision, NetworkCommandStatus::Applied);
        }
        let tunnel = self
            .intent()
            .selected_profile
            .as_ref()
            .and_then(tunnel_id)
            .map(str::to_owned);
        if let Some(id) = tunnel.filter(|_| capture_is_up(&self.state)) {
            return self.begin_hop(&id, "", self.state.state_revision, now_monotonic_ms);
        }
        if released {
            self.publish(now_monotonic_ms, "");
        }
        self.outcome(
            "",
            self.state.state_revision,
            NetworkCommandStatus::Accepted,
        )
    }

    /// Leave drops the hop. Desired networking and the profile hold stay as they are.
    fn on_demand_leave(&mut self, now_monotonic_ms: u64) -> NetworkCommandResult {
        let seen = self.state.state_revision;
        self.drop_hop("", seen, now_monotonic_ms, NetworkCommandStatus::Applied)
    }

    fn handshake(
        &mut self,
        generation: u64,
        hop: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if !self.owns(generation) || !self.hop_matches(hop) {
            return self.leave();
        }
        let request_id = self
            .inflight
            .as_ref()
            .filter(|item| item.kind == super::owner::LiveKind::Hop)
            .map_or_default(|item| item.request_id.clone());
        let completing = !request_id.is_empty();
        if capture_is_up(&self.state) {
            self.note_live_handshake();
        } else {
            self.set_peer(PeerContact::Historical);
            if phase_of(&self.state) == OperationPhase::Connected {
                self.set_phase(OperationPhase::Disabled);
            }
        }
        if completing {
            self.inflight = None;
        }
        let seen = self.state.state_revision;
        self.publish(now_monotonic_ms, &request_id);
        let status = if completing && hop_is_up(&self.state) {
            NetworkCommandStatus::Applied
        } else {
            NetworkCommandStatus::Accepted
        };
        self.outcome(&request_id, seen, status)
    }

    /// Loss or expiry. Capture already down becomes historical. Route and resolver stay.
    fn peer_contact(
        &mut self,
        generation: u64,
        contact: PeerContact,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if !self.owns(generation) {
            return self.leave();
        }
        let contact = match contact {
            PeerContact::Lost if !capture_is_up(&self.state) => PeerContact::Historical,
            PeerContact::Lost | PeerContact::Historical => contact,
            _ => return self.leave(),
        };
        self.set_peer(contact);
        let seen = self.state.state_revision;
        self.publish(now_monotonic_ms, "");
        self.outcome("", seen, NetworkCommandStatus::Accepted)
    }

    fn dns(
        &mut self,
        generation: u64,
        hop: u64,
        health: ResolverHealth,
        until_monotonic_ms: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if !self.owns(generation) || !self.hop_matches(hop) {
            return self.leave();
        }
        self.set_resolver(health);
        self.resolver_until_ms = Some(until_monotonic_ms);
        // A successful resolver exchange has traveled through the selected
        // tunnel and returned. Use that end-to-end response as positive route
        // evidence; resolver failure alone cannot prove the route is down.
        if health == ResolverHealth::Ready {
            self.set_route(RouteUsability::Verified);
            self.route_until_ms = Some(until_monotonic_ms);
            if phase_of(&self.state) == OperationPhase::Reconnecting && capture_is_up(&self.state) {
                self.set_phase(if peer_of(&self.state) == PeerContact::Handshake {
                    OperationPhase::Connected
                } else {
                    OperationPhase::LocalReady
                });
            }
        }
        let seen = self.state.state_revision;
        self.publish(now_monotonic_ms, "");
        self.outcome("", seen, NetworkCommandStatus::Accepted)
    }

    fn direct_ready(&mut self, generation: u64, hop: u64, now: u64) -> NetworkCommandResult {
        if !self.owns(generation)
            || !self.hop_matches(hop)
            || !capture_is_up(&self.state)
            || super::facts::route_of(&self.state) != RouteUsability::Failed
        {
            return self.leave();
        }
        // In-session loss is Reconnecting. A restarted capture publishes
        // LocalReady and keeps the previous carrier's Failed route.
        if !matches!(
            phase_of(&self.state),
            OperationPhase::Reconnecting | OperationPhase::LocalReady
        ) {
            return self.leave();
        }
        // Only erase the old carrier's failure if the existing policy would
        // admit this route. Never convert a connecting privacy hop to Direct.
        let mut candidate = self.state.clone();
        candidate.route_usability = i32::from(RouteUsability::Unknown);
        candidate.operation_phase = i32::from(OperationPhase::LocalReady);
        if !crate::forward::admit(&candidate) {
            return self.leave();
        }
        let seen = self.state.state_revision;
        self.route_until_ms = None;
        self.set_route(RouteUsability::Unknown);
        self.set_phase(OperationPhase::LocalReady);
        self.publish(now, "");
        self.outcome("", seen, NetworkCommandStatus::Accepted)
    }

    fn route(
        &mut self,
        generation: u64,
        hop: u64,
        usability: RouteUsability,
        until_monotonic_ms: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if !self.owns(generation) || !self.hop_matches(hop) {
            return self.leave();
        }
        self.set_route(usability);
        self.route_until_ms = Some(until_monotonic_ms);
        if usability == RouteUsability::Failed && capture_is_up(&self.state) {
            self.set_phase(OperationPhase::Reconnecting);
        } else if usability == RouteUsability::Verified
            && phase_of(&self.state) == OperationPhase::Reconnecting
            && capture_is_up(&self.state)
        {
            self.set_phase(if peer_of(&self.state) == PeerContact::Handshake {
                OperationPhase::Connected
            } else {
                OperationPhase::LocalReady
            });
        }
        let seen = self.state.state_revision;
        self.publish(now_monotonic_ms, "");
        self.outcome("", seen, NetworkCommandStatus::Accepted)
    }

    fn leave(&self) -> NetworkCommandResult {
        self.outcome(
            "",
            self.state.state_revision,
            NetworkCommandStatus::Accepted,
        )
    }
}
