//! Whether an already-allowed packet may leave on the physical network.
//!
//! The coordinator is not modified here. This reads the snapshot it already
//! published: observed egress, route usability, and the operation phase.

use lockin_proto::network::v1::{
    DesiredSwitch, EgressIntent, NetworkConfig, NetworkRuntimeState, ObservedEgress,
    OperationPhase, ProfileHoldKind, RouteUsability, profile_selection,
};

mod flow;
mod generation;
mod stack;
mod virt;

#[cfg(test)]
pub(crate) use generation::{HALF_CLOSE_IDLE_MS, HANDSHAKE_IDLE_MS, MAX_FLOWS, MAX_PENDING_TX};
pub use stack::{Forwarded, Forwarder, Outbound, PacedReply, RouteEntry};

/// Local-direct forwarding is open only when networking is enabled, the
/// observed egress is local-direct, no privacy hop is selected, the route is
/// not failed, and a hop is not still coming up.
#[must_use]
pub fn admit(state: &NetworkRuntimeState) -> bool {
    let Some(intent) = state.intent.as_ref() else {
        return false;
    };
    if desired(intent.networking) != DesiredSwitch::Enabled {
        return false;
    }
    if desired_egress(intent.egress) == EgressIntent::Block {
        return false;
    }
    let egress = observed(state.egress);
    if egress != ObservedEgress::LocalDirect || privacy_hop(intent, egress) {
        return false;
    }
    if route(state.route_usability) == RouteUsability::Failed {
        return false;
    }
    !connecting(phase(state.operation_phase))
}

fn privacy_hop(intent: &NetworkConfig, egress: ObservedEgress) -> bool {
    if egress == ObservedEgress::PrivacyHop {
        return true;
    }
    let saved_wireguard = matches!(
        intent
            .selected_profile
            .as_ref()
            .and_then(|profile| profile.target.as_ref()),
        Some(profile_selection::Target::Wireguard(_))
    );
    if !saved_wireguard {
        return false;
    }
    // A disconnected saved profile may stay selected. Explicit local-direct is
    // not that hop. Unspecified desire is not local-direct.
    let hold =
        ProfileHoldKind::try_from(intent.profile_hold).unwrap_or(ProfileHoldKind::Unspecified);
    let want = desired_egress(intent.egress);
    hold != ProfileHoldKind::ManualDisconnect || want != EgressIntent::LocalDirect
}

fn connecting(phase: OperationPhase) -> bool {
    matches!(
        phase,
        OperationPhase::Starting | OperationPhase::Connecting | OperationPhase::Reconnecting
    )
}

fn desired(value: i32) -> DesiredSwitch {
    DesiredSwitch::try_from(value).unwrap_or(DesiredSwitch::Unspecified)
}

fn desired_egress(value: i32) -> EgressIntent {
    EgressIntent::try_from(value).unwrap_or(EgressIntent::Unspecified)
}

fn observed(value: i32) -> ObservedEgress {
    ObservedEgress::try_from(value).unwrap_or(ObservedEgress::Unspecified)
}

fn route(value: i32) -> RouteUsability {
    RouteUsability::try_from(value).unwrap_or(RouteUsability::Unspecified)
}

fn phase(value: i32) -> OperationPhase {
    OperationPhase::try_from(value).unwrap_or(OperationPhase::Unspecified)
}
