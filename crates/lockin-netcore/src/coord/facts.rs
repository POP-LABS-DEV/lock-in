//! Platform and protocol boundaries. The coordinator calls these and then waits
//! for a later fact. DNS health is never folded into a handshake result.

use lockin_proto::network::v1::{
    DesiredSwitch, EgressIntent, NetworkRuntimeState, ObservedEgress, OperationPhase, PeerContact,
    ProfileHoldKind, ProfileSelection, ResolverHealth, ResumeCondition, RouteUsability,
};

/// How long an in-progress capture establish may sit before it is Failed.
pub(crate) const ESTABLISH_TIMEOUT_MS: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureStart {
    PermissionRequired,
    Establishing,
    Up,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HopStart {
    Delayed,
    Handshake,
    Failed,
}

/// Capture owner. `establish` returns immediately. Completion arrives later as a fact.
pub trait CapturePlatform {
    fn establish(&mut self, generation: u64) -> CaptureStart;
    fn teardown(&mut self, generation: u64);
}

/// One hop. Handshake and DNS are separate later facts.
pub trait HopProtocol {
    /// `hop_revision` is the revision `begin_hop` just assigned. The capture generation is separate.
    fn connect(&mut self, generation: u64, tunnel_id: &str, hop_revision: u64) -> HopStart;
    fn disconnect(&mut self, generation: u64);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformFact {
    Consent {
        request_id: String,
    },
    CaptureUp {
        generation: u64,
    },
    CaptureGone {
        generation: u64,
    },
    CaptureRevoked {
        generation: u64,
    },
    TeardownFinished {
        generation: u64,
    },
    QueuedStop {
        generation: u64,
    },
    AlwaysOn(lockin_proto::network::v1::AlwaysOnObservation),
    Lockdown(lockin_proto::network::v1::LockdownObservation),
    Filtering(lockin_proto::network::v1::FilteringActivation),
    /// Automation. This is not `ConnectProfile` and must not clear a manual hold.
    OnDemandConnect,
    /// Drops the privacy hop. It does not disable networking or tear capture down.
    OnDemandLeave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolFact {
    /// A replacement physical network validated and its protected socket opened.
    /// Invalidates an old Direct failure; it is not tunnel or DNS evidence.
    DirectReady { generation: u64, hop: u64 },
    Handshake {
        generation: u64,
        /// Revision `begin_hop` assigned. Zero carries no revision.
        hop: u64,
    },
    /// Handshake loss or expiry. Not a route result and not resolver health.
    Peer {
        generation: u64,
        contact: PeerContact,
    },
    Dns {
        generation: u64,
        health: ResolverHealth,
        until_monotonic_ms: u64,
        /// Revision `begin_hop` assigned. Zero carries no revision.
        hop: u64,
    },
    Route {
        generation: u64,
        usability: RouteUsability,
        until_monotonic_ms: u64,
        /// Revision `begin_hop` assigned. Zero carries no revision.
        hop: u64,
    },
}

pub(super) fn desired(value: i32) -> DesiredSwitch {
    DesiredSwitch::try_from(value).unwrap_or(DesiredSwitch::Unspecified)
}

pub(super) fn phase_of(state: &NetworkRuntimeState) -> OperationPhase {
    OperationPhase::try_from(state.operation_phase).unwrap_or(OperationPhase::Unspecified)
}

pub(super) fn capture_of(state: &NetworkRuntimeState) -> lockin_proto::network::v1::CaptureState {
    lockin_proto::network::v1::CaptureState::try_from(state.android_capture)
        .unwrap_or(lockin_proto::network::v1::CaptureState::Unspecified)
}

pub(super) fn peer_of(state: &NetworkRuntimeState) -> lockin_proto::network::v1::PeerContact {
    lockin_proto::network::v1::PeerContact::try_from(state.peer_contact)
        .unwrap_or(lockin_proto::network::v1::PeerContact::Unspecified)
}

pub(super) fn route_of(state: &NetworkRuntimeState) -> RouteUsability {
    RouteUsability::try_from(state.route_usability).unwrap_or(RouteUsability::Unspecified)
}

pub(super) fn resolver_of(state: &NetworkRuntimeState) -> ResolverHealth {
    ResolverHealth::try_from(state.resolver_health).unwrap_or(ResolverHealth::Unspecified)
}

pub(super) fn hold_of(state: &NetworkRuntimeState) -> ProfileHoldKind {
    state
        .intent
        .as_ref()
        .map_or(ProfileHoldKind::Unspecified, |intent| {
            ProfileHoldKind::try_from(intent.profile_hold).unwrap_or(ProfileHoldKind::Unspecified)
        })
}

pub(super) fn egress_of(value: i32) -> EgressIntent {
    EgressIntent::try_from(value).unwrap_or(EgressIntent::Unspecified)
}

pub(super) fn observed_egress(intent: EgressIntent) -> ObservedEgress {
    match intent {
        EgressIntent::LocalDirect => ObservedEgress::LocalDirect,
        EgressIntent::Block => ObservedEgress::Block,
        EgressIntent::Unspecified => ObservedEgress::Unspecified,
    }
}

/// DNS on with networking anything other than enabled is refused.
pub(super) fn dns_conflicts(networking: DesiredSwitch, dns: DesiredSwitch) -> bool {
    dns == DesiredSwitch::Enabled && networking != DesiredSwitch::Enabled
}

pub(super) fn resume_at(condition: Option<&ResumeCondition>) -> Option<i64> {
    condition
        .and_then(|item| item.when.as_ref())
        .map(|lockin_proto::network::v1::resume_condition::When::AtUnixMs(ms)| *ms)
}

pub(super) fn tunnel_id(selection: &ProfileSelection) -> Option<&str> {
    match selection.target.as_ref() {
        Some(lockin_proto::network::v1::profile_selection::Target::Wireguard(profile)) => {
            Some(profile.tunnel_id.as_str())
        }
        _ => None,
    }
}

pub(super) fn same_selection(current: Option<&ProfileSelection>, next: &ProfileSelection) -> bool {
    use lockin_proto::network::v1::profile_selection::Target;
    match (
        current.and_then(|item| item.target.as_ref()),
        next.target.as_ref(),
    ) {
        (None, None) | (Some(Target::LocalDirect(_)), Some(Target::LocalDirect(_))) => true,
        (Some(Target::Wireguard(left)), Some(Target::Wireguard(right))) => {
            left.tunnel_id == right.tunnel_id
        }
        _ => false,
    }
}
