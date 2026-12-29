//! Desired-state commands. Applied is returned only after the snapshot shows it.

use lockin_proto::network::v1::{
    AlwaysOnObservation, CaptureState, ConnectProfile, DesiredSwitch, DisconnectProfile,
    EgressIntent, LockdownObservation, NetworkCommand, NetworkCommandResult, NetworkCommandStatus,
    NetworkRuntimeState, ObservedEgress, OperationPhase, PauseAutomation, PrivacyFilter,
    ProfileHoldKind, SetPrivacy, network_command,
};

use super::facts::{
    CapturePlatform, HopProtocol, capture_of, desired, dns_conflicts, egress_of, hold_of,
    observed_egress, phase_of, tunnel_id,
};
use super::owner::{Coordinator, Tick, capture_is_up};

impl<P: CapturePlatform, R: HopProtocol> Coordinator<P, R> {
    #[must_use]
    pub fn command(
        &mut self,
        command: NetworkCommand,
        now_monotonic_ms: u64,
        now_unix_ms: i64,
    ) -> NetworkCommandResult {
        let _ = now_unix_ms;
        if let Tick::Timeout(result) = self.tick(now_monotonic_ms) {
            return result;
        }
        let request_id = command.request_id.clone();
        let seen = command.seen_revision;
        if !self.seen_ok(seen) {
            return self.outcome(&request_id, seen, NetworkCommandStatus::Superseded);
        }
        let Some(action) = command.action else {
            return self.outcome(&request_id, seen, NetworkCommandStatus::Failed);
        };
        self.perform(action, &request_id, seen, now_monotonic_ms)
    }

    /// Runs `action` as `request_id`. A retry replays the saved command under that id.
    fn perform(
        &mut self,
        action: network_command::Action,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if let network_command::Action::Retry(retry) = &action {
            let target = retry.target_request_id.clone();
            return self.retry_target(&target, request_id, seen, now_monotonic_ms);
        }
        self.remembered
            .insert(request_id.to_owned(), action.clone());
        self.dispatch(action, request_id, seen, now_monotonic_ms)
    }

    /// Unknown and cancelled targets fail closed. They do not open a capture.
    fn retry_target(
        &mut self,
        target_request_id: &str,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if self
            .cancelled_requests
            .iter()
            .any(|cancelled| cancelled == target_request_id)
        {
            return self.outcome(request_id, seen, NetworkCommandStatus::Failed);
        }
        let Some(saved) = self.remembered.get(target_request_id).cloned() else {
            return self.outcome(request_id, seen, NetworkCommandStatus::Failed);
        };
        if hold_of(&self.state) == ProfileHoldKind::ManualDisconnect
            && matches!(
                saved,
                network_command::Action::ConnectProfile(_)
                    | network_command::Action::PauseAutomation(_)
            )
        {
            return self.outcome(request_id, seen, NetworkCommandStatus::BlockedByPolicy);
        }
        self.perform(saved, request_id, seen, now_monotonic_ms)
    }

    fn dispatch(
        &mut self,
        action: network_command::Action,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        match action {
            network_command::Action::SetNetworking(set) => {
                self.set_networking(set.networking, set.dns, request_id, seen, now_monotonic_ms)
            }
            network_command::Action::ConnectProfile(connect) => {
                self.connect_profile(connect, request_id, seen, now_monotonic_ms)
            }
            network_command::Action::DisconnectProfile(disconnect) => {
                self.disconnect_profile(&disconnect, request_id, seen, now_monotonic_ms)
            }
            network_command::Action::PauseAutomation(pause) => {
                self.pause_automation(&pause, request_id, seen, now_monotonic_ms)
            }
            network_command::Action::Cancel(cancel) => self.cancel(
                &cancel.target_request_id,
                request_id,
                seen,
                now_monotonic_ms,
            ),
            network_command::Action::SetPrivacy(set) => {
                self.set_privacy(set, request_id, seen, now_monotonic_ms)
            }
            network_command::Action::Retry(_) => {
                self.outcome(request_id, seen, NetworkCommandStatus::Failed)
            }
        }
    }

    #[must_use]
    pub fn advance(&mut self, now_monotonic_ms: u64, now_unix_ms: i64) -> NetworkCommandResult {
        // Wall time does not clear a manual disconnect. Only monotonic evidence moves.
        let _ = now_unix_ms;
        match self.tick(now_monotonic_ms) {
            Tick::Timeout(result) | Tick::Expired(result) => result,
            Tick::Quiet => self.outcome(
                "",
                self.state.state_revision,
                NetworkCommandStatus::Accepted,
            ),
        }
    }

    fn set_privacy(
        &mut self,
        set: SetPrivacy,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        let always_on = desired(set.always_on);
        if always_on != DesiredSwitch::Unspecified {
            self.intent_mut().always_on = i32::from(always_on);
        }
        if set.replace_privacy_filter {
            self.intent_mut().privacy_filter = set.privacy_filter;
        }
        let filtering = desired(set.privacy_filtering);
        if filtering != DesiredSwitch::Unspecified {
            self.intent_mut().privacy_filtering = i32::from(filtering);
        }
        self.bump_intent();
        self.publish(now_monotonic_ms, request_id);
        self.outcome(request_id, seen, NetworkCommandStatus::Applied)
    }

    /// External callbacks never replace the snapshot, even with a higher revision.
    #[must_use]
    pub(crate) fn ingest_snapshot(
        &mut self,
        _snapshot: NetworkRuntimeState,
        now_monotonic_ms: u64,
        now_unix_ms: i64,
    ) -> NetworkCommandResult {
        let _ = (now_monotonic_ms, now_unix_ms);
        self.outcome(
            "",
            self.state.state_revision,
            NetworkCommandStatus::Superseded,
        )
    }

    fn set_networking(
        &mut self,
        networking: i32,
        dns: i32,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        let current_net = desired(self.intent_mut().networking);
        let current_dns = desired(self.intent_mut().dns);
        let next_net = if desired(networking) == DesiredSwitch::Unspecified {
            current_net
        } else {
            desired(networking)
        };
        let next_dns = if desired(dns) == DesiredSwitch::Unspecified {
            current_dns
        } else {
            desired(dns)
        };
        if dns_conflicts(next_net, next_dns) {
            return self.outcome(request_id, seen, NetworkCommandStatus::BlockedByPolicy);
        }
        if next_net == DesiredSwitch::Disabled
            && let Some(status) = self.stop_denied()
        {
            return self.outcome(request_id, seen, status);
        }
        if next_net == current_net && next_dns == current_dns && self.networking_already(next_net) {
            return self.outcome(request_id, seen, NetworkCommandStatus::Applied);
        }
        self.intent_mut().networking = i32::from(next_net);
        self.intent_mut().dns = i32::from(next_dns);
        if next_net == DesiredSwitch::Enabled {
            self.choose_open_egress();
        }
        self.bump_intent();
        if next_net == DesiredSwitch::Disabled {
            return self.begin_stop(request_id, seen, now_monotonic_ms);
        }
        if next_net == DesiredSwitch::Enabled {
            if capture_is_up(&self.state) && self.capture_healthy() {
                self.write_local_egress();
                self.publish(now_monotonic_ms, request_id);
                return self.outcome(request_id, seen, NetworkCommandStatus::Applied);
            }
            if self.inflight_capture() {
                self.publish(now_monotonic_ms, request_id);
                return self.outcome(request_id, seen, NetworkCommandStatus::Pending);
            }
            return self.begin_capture(request_id, seen, now_monotonic_ms);
        }
        self.publish(now_monotonic_ms, request_id);
        self.outcome(request_id, seen, NetworkCommandStatus::Applied)
    }

    fn connect_profile(
        &mut self,
        connect: ConnectProfile,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        let Some(profile) = connect.profile else {
            return self.outcome(request_id, seen, NetworkCommandStatus::Failed);
        };
        if profile.target.is_none() {
            return self.outcome(request_id, seen, NetworkCommandStatus::Failed);
        }
        if self.same_effective(&profile) {
            return self.outcome(request_id, seen, NetworkCommandStatus::Applied);
        }
        if matches!(
            hold_of(&self.state),
            ProfileHoldKind::ManualDisconnect | ProfileHoldKind::PausedUntil
        ) {
            self.intent_mut().profile_hold = i32::from(ProfileHoldKind::Automatic);
        }
        self.intent_mut().selected_profile = Some(profile.clone());
        if tunnel_id(&profile).is_some() {
            self.hold_private_route();
        }
        self.bump_intent();
        if desired(self.intent_mut().networking) != DesiredSwitch::Enabled
            || !capture_is_up(&self.state)
        {
            self.publish(now_monotonic_ms, request_id);
            return self.outcome(request_id, seen, NetworkCommandStatus::Applied);
        }
        if let Some(id) = tunnel_id(&profile) {
            let id = id.to_owned();
            self.begin_hop(&id, request_id, seen, now_monotonic_ms)
        } else {
            self.drop_hop(
                request_id,
                seen,
                now_monotonic_ms,
                NetworkCommandStatus::Applied,
            )
        }
    }

    fn disconnect_profile(
        &mut self,
        disconnect: &DisconnectProfile,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        // One live hop. The command names the egress to keep, not a second tunnel.
        let egress = egress_of(disconnect.egress);
        self.intent_mut().profile_hold = i32::from(ProfileHoldKind::ManualDisconnect);
        self.intent_mut().egress = i32::from(egress);
        self.bump_intent();
        self.set_observed_egress(observed_egress(egress));
        self.drop_hop(
            request_id,
            seen,
            now_monotonic_ms,
            NetworkCommandStatus::Applied,
        )
    }

    fn pause_automation(
        &mut self,
        pause: &PauseAutomation,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        self.intent_mut().profile_hold = i32::from(ProfileHoldKind::PausedUntil);
        self.intent_mut().pause_until = pause.until;
        self.bump_intent();
        self.drop_hop(
            request_id,
            seen,
            now_monotonic_ms,
            NetworkCommandStatus::Applied,
        )
    }

    /// `None` when both OS observations are Off. On is the OS. Anything else is missing.
    #[must_use]
    fn stop_denied(&self) -> Option<NetworkCommandStatus> {
        let always = AlwaysOnObservation::try_from(self.state.os_always_on)
            .unwrap_or(AlwaysOnObservation::Unspecified);
        let lockdown = LockdownObservation::try_from(self.state.os_lockdown)
            .unwrap_or(LockdownObservation::Unspecified);
        if always == AlwaysOnObservation::Off && lockdown == LockdownObservation::Off {
            return None;
        }
        let held = always == AlwaysOnObservation::On || lockdown == LockdownObservation::On;
        Some(if held {
            NetworkCommandStatus::BlockedByOs
        } else {
            NetworkCommandStatus::BlockedByPolicy
        })
    }

    fn cancel(
        &mut self,
        target_request_id: &str,
        request_id: &str,
        seen: u64,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        if capture_is_up(&self.state) {
            let status = self.stop_denied().unwrap_or(NetworkCommandStatus::Failed);
            return self.outcome(request_id, seen, status);
        }
        let cancellable = matches!(
            phase_of(&self.state),
            OperationPhase::Starting | OperationPhase::PermissionRequired
        ) || matches!(
            capture_of(&self.state),
            CaptureState::Establishing | CaptureState::PermissionRequired
        );
        let matches_inflight = self
            .inflight
            .as_ref()
            .is_some_and(|item| item.request_id == target_request_id);
        if !cancellable || !matches_inflight {
            return self.outcome(request_id, seen, NetworkCommandStatus::Failed);
        }
        let generation = self.inflight.as_ref().map_or(0, |item| item.generation);
        let started_tun = capture_of(&self.state) == CaptureState::Establishing
            || phase_of(&self.state) == OperationPhase::Starting;
        self.cancelled_requests.push(target_request_id.to_owned());
        if generation != 0 {
            self.cancelled_generations.push(generation);
        }
        self.inflight = None;
        if started_tun && generation != 0 {
            self.platform.teardown(generation);
            self.push_draining(generation);
        }
        self.state.resource_generation = 0;
        self.set_capture(CaptureState::Absent);
        self.set_phase(OperationPhase::Error);
        self.publish(now_monotonic_ms, request_id);
        self.outcome(request_id, seen, NetworkCommandStatus::Cancelled)
    }

    /// No selected `WireGuard` profile and an unset egress is the fresh local choice.
    /// Block stays block. A selected profile is not rewritten to direct.
    fn choose_open_egress(&mut self) {
        if self
            .intent()
            .selected_profile
            .as_ref()
            .and_then(tunnel_id)
            .is_some()
        {
            return;
        }
        if egress_of(self.intent().egress) == EgressIntent::Unspecified {
            self.intent_mut().egress = i32::from(EgressIntent::LocalDirect);
        }
    }

    /// Selecting `WireGuard` replaces a fresh local-direct choice. The route is not up yet.
    fn hold_private_route(&mut self) {
        if egress_of(self.intent().egress) == EgressIntent::LocalDirect {
            self.intent_mut().egress = i32::from(EgressIntent::Unspecified);
        }
        if self.state.egress == i32::from(ObservedEgress::LocalDirect)
            && egress_of(self.intent().egress) != EgressIntent::LocalDirect
        {
            self.set_observed_egress(ObservedEgress::Unspecified);
        }
    }

    fn note_saved_egress(&mut self, saved: &super::desire::SavedDesire) {
        if saved.egress == EgressIntent::Unspecified {
            return;
        }
        self.intent_mut().egress = i32::from(saved.egress);
    }

    /// Puts a persisted switch and hold back. Enabled uses the enable path.
    /// The hold is stored as given, so a manual disconnect is not `ConnectProfile`.
    pub fn replay(
        &mut self,
        networking: DesiredSwitch,
        hold: ProfileHoldKind,
        request_id: &str,
        now_monotonic_ms: u64,
        now_unix_ms: i64,
    ) -> NetworkCommandResult {
        let _ = now_unix_ms;
        if let Tick::Timeout(result) = self.tick(now_monotonic_ms) {
            return result;
        }
        self.replay_after_tick(networking, hold, request_id, now_monotonic_ms)
    }

    /// Restores a desire file. Unspecified always-on and filtering leave those switches.
    /// `replace` false keeps the filter list. Disabled or unspecified networking does not
    /// start capture and does not connect a profile. A missing egress stays unspecified.
    /// Disabled networking does not publish local-direct.
    pub fn replay_saved(
        &mut self,
        saved: &super::desire::SavedDesire,
        request_id: &str,
        now_monotonic_ms: u64,
        now_unix_ms: i64,
    ) -> NetworkCommandResult {
        let _ = now_unix_ms;
        if let Tick::Timeout(result) = self.tick(now_monotonic_ms) {
            return result;
        }
        self.note_privacy(
            saved.always_on,
            &saved.privacy_filter,
            saved.replace_privacy_filter,
            saved.privacy_filtering,
        );
        self.note_saved_egress(saved);
        self.replay_after_tick(saved.networking, saved.hold, request_id, now_monotonic_ms)
    }

    fn note_privacy(
        &mut self,
        always_on: DesiredSwitch,
        filters: &[String],
        replace: bool,
        filtering: DesiredSwitch,
    ) {
        if always_on != DesiredSwitch::Unspecified {
            self.intent_mut().always_on = i32::from(always_on);
        }
        if replace {
            self.intent_mut().privacy_filter = filters
                .iter()
                .filter(|id| !id.is_empty())
                .map(|id| PrivacyFilter {
                    list_id: (*id).clone(),
                })
                .collect();
        }
        if filtering != DesiredSwitch::Unspecified {
            self.intent_mut().privacy_filtering = i32::from(filtering);
        }
    }

    fn replay_after_tick(
        &mut self,
        networking: DesiredSwitch,
        hold: ProfileHoldKind,
        request_id: &str,
        now_monotonic_ms: u64,
    ) -> NetworkCommandResult {
        let seen = self.state.state_revision;
        self.intent_mut().profile_hold = i32::from(hold);
        self.intent_mut().networking = i32::from(networking);
        self.bump_intent();
        if networking != DesiredSwitch::Enabled {
            self.publish(now_monotonic_ms, request_id);
            return self.outcome(request_id, seen, NetworkCommandStatus::Accepted);
        }
        if capture_is_up(&self.state) && self.capture_healthy() {
            self.publish(now_monotonic_ms, request_id);
            return self.outcome(request_id, seen, NetworkCommandStatus::Applied);
        }
        if self.inflight_capture() {
            self.publish(now_monotonic_ms, request_id);
            return self.outcome(request_id, seen, NetworkCommandStatus::Pending);
        }
        self.begin_capture(request_id, seen, now_monotonic_ms)
    }
}
