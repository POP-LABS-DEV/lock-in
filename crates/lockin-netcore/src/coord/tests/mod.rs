//! Deterministic stand-ins. The clock is the numbers the test passes in.

use lockin_proto::network::v1::{
    CancelCommand, CaptureState, ConnectProfile, DesiredSwitch, DisconnectProfile, EgressIntent,
    HopTarget, NetworkCommand, NetworkCommandResult, NetworkCommandStatus, NetworkConfig,
    NetworkRuntimeState, OperationPhase, PauseAutomation, PeerContact, PrivacyFilter,
    ProfileHoldKind, ProfileSelection, ResolverHealth, ResumeCondition, RetryCommand,
    RouteUsability, SetNetworking, SetPrivacy, WireGuardProfile, hop_target, network_command,
    profile_selection, resume_condition,
};

pub(super) use super::desire::{SavedDesire, decode_net_desire, encode_net_desire};
pub(super) use super::{
    CapturePlatform, CaptureStart, Coordinator, ESTABLISH_TIMEOUT_MS, HopProtocol, HopStart,
    PlatformFact, ProtocolFact,
};

mod cases;
mod demand;
mod desire;
mod later;
mod retry;
mod review;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartMode {
    Up,
    Delay,
    Consent,
    Fail,
}

#[derive(Debug)]
pub(super) struct FakePlatform {
    pub(super) mode: StartMode,
    pub(super) establish_calls: u32,
    pub(super) teardown_calls: u32,
    established: Vec<u64>,
}

impl Default for FakePlatform {
    fn default() -> Self {
        Self {
            mode: StartMode::Up,
            establish_calls: 0,
            teardown_calls: 0,
            established: Vec::new(),
        }
    }
}

impl CapturePlatform for FakePlatform {
    fn establish(&mut self, generation: u64) -> CaptureStart {
        self.establish_calls += 1;
        self.established.push(generation);
        match self.mode {
            StartMode::Consent => CaptureStart::PermissionRequired,
            StartMode::Delay => CaptureStart::Establishing,
            StartMode::Fail => CaptureStart::Failed,
            StartMode::Up => CaptureStart::Up,
        }
    }

    fn teardown(&mut self, _generation: u64) {
        self.teardown_calls += 1;
    }
}

#[derive(Debug, Default)]
pub(super) struct FakeProtocol {
    pub(super) connect_calls: u32,
    pub(super) disconnect_calls: u32,
}

impl HopProtocol for FakeProtocol {
    fn connect(&mut self, _generation: u64, _tunnel_id: &str, _hop_revision: u64) -> HopStart {
        self.connect_calls += 1;
        HopStart::Delayed
    }

    fn disconnect(&mut self, _generation: u64) {
        self.disconnect_calls += 1;
    }
}

pub(super) struct World {
    pub(super) coord: Coordinator<FakePlatform, FakeProtocol>,
    pub(super) mono: u64,
    pub(super) unix: i64,
}

impl World {
    pub(super) fn new() -> Self {
        Self::epoch(1)
    }

    pub(super) fn epoch(session_epoch: u64) -> Self {
        Self {
            coord: Coordinator::new(
                session_epoch,
                FakePlatform::default(),
                FakeProtocol::default(),
            ),
            mono: 0,
            unix: 0,
        }
    }

    pub(super) fn mode(&mut self, mode: StartMode) {
        self.coord.platform_mut().mode = mode;
    }

    pub(super) fn command(&mut self, command: NetworkCommand) -> NetworkCommandResult {
        self.coord.command(command, self.mono, self.unix)
    }

    pub(super) fn platform(&mut self, fact: PlatformFact) -> NetworkCommandResult {
        self.coord.on_platform(fact, self.mono, self.unix)
    }

    pub(super) fn protocol(&mut self, fact: ProtocolFact) -> NetworkCommandResult {
        self.coord.on_protocol(fact, self.mono, self.unix)
    }

    pub(super) fn advance(&mut self, mono: u64, unix: i64) -> NetworkCommandResult {
        self.mono = mono;
        self.unix = unix;
        self.coord.advance(self.mono, self.unix)
    }

    pub(super) fn state(&self) -> &NetworkRuntimeState {
        self.coord.state()
    }

    pub(super) fn rev(&self) -> u64 {
        self.state().state_revision
    }

    pub(super) fn generation(&self) -> u64 {
        self.state().resource_generation
    }
}

pub(super) fn status(result: &NetworkCommandResult) -> NetworkCommandStatus {
    NetworkCommandStatus::try_from(result.status).unwrap_or(NetworkCommandStatus::Unspecified)
}

pub(super) fn phase(world: &World) -> OperationPhase {
    OperationPhase::try_from(world.state().operation_phase).unwrap_or(OperationPhase::Unspecified)
}

pub(super) fn capture(world: &World) -> CaptureState {
    CaptureState::try_from(world.state().android_capture).unwrap_or(CaptureState::Unspecified)
}

pub(super) fn peer(world: &World) -> PeerContact {
    PeerContact::try_from(world.state().peer_contact).unwrap_or(PeerContact::Unspecified)
}

pub(super) fn cfg(world: &World) -> &NetworkConfig {
    world.state().intent.as_ref().expect("intent")
}

pub(super) fn hold(world: &World) -> ProfileHoldKind {
    ProfileHoldKind::try_from(cfg(world).profile_hold).unwrap_or(ProfileHoldKind::Unspecified)
}

pub(super) fn intent_egress(world: &World) -> EgressIntent {
    EgressIntent::try_from(cfg(world).egress).unwrap_or(EgressIntent::Unspecified)
}

pub(super) fn route(world: &World) -> RouteUsability {
    RouteUsability::try_from(world.state().route_usability).unwrap_or(RouteUsability::Unspecified)
}

pub(super) fn resolver(world: &World) -> ResolverHealth {
    ResolverHealth::try_from(world.state().resolver_health).unwrap_or(ResolverHealth::Unspecified)
}

pub(super) fn tunnel(world: &World) -> Option<String> {
    cfg(world)
        .selected_profile
        .as_ref()
        .and_then(|profile| match profile.target.as_ref() {
            Some(profile_selection::Target::Wireguard(wg)) => Some(wg.tunnel_id.clone()),
            _ => None,
        })
}

pub(super) fn set_net(
    id: &str,
    seen: u64,
    networking: DesiredSwitch,
    dns: DesiredSwitch,
) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::SetNetworking(SetNetworking {
            networking: i32::from(networking),
            dns: i32::from(dns),
        })),
    }
}

pub(super) fn connect_wg(id: &str, seen: u64, tunnel_id: &str) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::ConnectProfile(ConnectProfile {
            profile: Some(wg_profile(tunnel_id)),
        })),
    }
}

pub(super) fn disconnect(
    id: &str,
    seen: u64,
    tunnel_id: &str,
    egress: EgressIntent,
) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::DisconnectProfile(
            DisconnectProfile {
                hop: Some(hop(tunnel_id)),
                egress: i32::from(egress),
            },
        )),
    }
}

pub(super) fn pause(id: &str, seen: u64, tunnel_id: &str, until: i64) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::PauseAutomation(PauseAutomation {
            hop: Some(hop(tunnel_id)),
            until: Some(ResumeCondition {
                when: Some(resume_condition::When::AtUnixMs(until)),
            }),
        })),
    }
}

pub(super) fn retry(id: &str, seen: u64, target: &str) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::Retry(RetryCommand {
            target_request_id: target.to_owned(),
        })),
    }
}

pub(super) fn cancel(id: &str, seen: u64, target: &str) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::Cancel(CancelCommand {
            target_request_id: target.to_owned(),
        })),
    }
}

fn wg_profile(tunnel_id: &str) -> ProfileSelection {
    ProfileSelection {
        target: Some(profile_selection::Target::Wireguard(WireGuardProfile {
            tunnel_id: tunnel_id.to_owned(),
        })),
    }
}

fn hop(tunnel_id: &str) -> HopTarget {
    HopTarget {
        protocol: Some(hop_target::Protocol::Wireguard(WireGuardProfile {
            tunnel_id: tunnel_id.to_owned(),
        })),
    }
}

pub(super) fn enable(world: &mut World, id: &str) -> NetworkCommandResult {
    let seen = world.rev();
    world.command(set_net(
        id,
        seen,
        DesiredSwitch::Enabled,
        DesiredSwitch::Disabled,
    ))
}

pub(super) fn release_os(world: &mut World) {
    world.platform(PlatformFact::AlwaysOn(
        lockin_proto::network::v1::AlwaysOnObservation::Off,
    ));
    world.platform(PlatformFact::Lockdown(
        lockin_proto::network::v1::LockdownObservation::Off,
    ));
}

pub(super) fn bring_up(world: &mut World) {
    let result = enable(world, "up");
    assert_eq!(status(&result), NetworkCommandStatus::Applied);
    assert_eq!(capture(world), CaptureState::Up);
    assert_eq!(phase(world), OperationPhase::LocalReady);
}

pub(super) fn select_and_shake(world: &mut World, tunnel_id: &str) {
    let seen = world.rev();
    let pending = world.command(connect_wg("hop", seen, tunnel_id));
    assert_eq!(status(&pending), NetworkCommandStatus::Pending);
    let generation = world.generation();
    let shook = world.protocol(ProtocolFact::Handshake { generation, hop: 0 });
    assert_eq!(status(&shook), NetworkCommandStatus::Applied);
    assert_eq!(peer(world), PeerContact::Handshake);
    assert_eq!(phase(world), OperationPhase::Connected);
}

pub(super) fn filter(id: &str) -> PrivacyFilter {
    PrivacyFilter {
        list_id: id.to_owned(),
    }
}

pub(super) fn set_privacy(
    id: &str,
    seen: u64,
    always_on: DesiredSwitch,
    filters: Vec<PrivacyFilter>,
    replace: bool,
    filtering: DesiredSwitch,
) -> NetworkCommand {
    NetworkCommand {
        request_id: id.to_owned(),
        seen_revision: seen,
        action: Some(network_command::Action::SetPrivacy(SetPrivacy {
            always_on: i32::from(always_on),
            privacy_filter: filters,
            replace_privacy_filter: replace,
            privacy_filtering: i32::from(filtering),
        })),
    }
}

pub(super) fn timeout_ms() -> u64 {
    ESTABLISH_TIMEOUT_MS
}
