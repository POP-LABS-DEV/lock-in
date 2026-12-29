package chrisalexanderpop.lockin.app.vpn

import com.google.protobuf.InvalidProtocolBufferException
import dev.lockin.proto.network.v1.CaptureState
import dev.lockin.proto.network.v1.NetworkRuntimeState
import dev.lockin.proto.network.v1.ObservedEgress
import dev.lockin.proto.network.v1.OperationPhase
import dev.lockin.proto.network.v1.PeerContact
import dev.lockin.proto.network.v1.ResolverHealth
import dev.lockin.proto.network.v1.RouteUsability

/**
 * Notification title for one coordinator snapshot.
 * The same titles as `networkStatus` in network_status.dart.
 * A handshake is not "VPN is on".
 */
internal fun networkStatusTitle(bytes: ByteArray): String {
    if (bytes.isEmpty()) return "Unknown"
    val state = try {
        NetworkRuntimeState.parseFrom(bytes)
    } catch (_: InvalidProtocolBufferException) {
        return "Unknown"
    }
    return titleOf(state)
}

private fun titleOf(state: NetworkRuntimeState): String {
    val capture = state.androidCapture
    val phase = state.operationPhase
    val peer = state.peerContact
    val route = state.routeUsability
    val resolver = state.resolverHealth
    val egress = state.egress
    if (
        capture == CaptureState.CAPTURE_STATE_UNSPECIFIED &&
        phase == OperationPhase.OPERATION_PHASE_UNSPECIFIED &&
        peer == PeerContact.PEER_CONTACT_UNSPECIFIED &&
        route == RouteUsability.ROUTE_USABILITY_UNSPECIFIED &&
        resolver == ResolverHealth.RESOLVER_HEALTH_UNSPECIFIED &&
        egress == ObservedEgress.OBSERVED_EGRESS_UNSPECIFIED
    ) {
        return "Unknown"
    }
    if (phase == OperationPhase.OPERATION_PHASE_STOPPING) return "Stopping"
    if (
        capture == CaptureState.CAPTURE_STATE_ESTABLISHING ||
        capture == CaptureState.CAPTURE_STATE_PERMISSION_REQUIRED ||
        phase == OperationPhase.OPERATION_PHASE_STARTING ||
        phase == OperationPhase.OPERATION_PHASE_PERMISSION_REQUIRED
    ) {
        return "Starting networking"
    }
    if (phase == OperationPhase.OPERATION_PHASE_RECONNECTING) return "Reconnecting"
    if (
        capture == CaptureState.CAPTURE_STATE_ABSENT ||
        capture == CaptureState.CAPTURE_STATE_REVOKED
    ) {
        return "Networking inactive"
    }
    if (route == RouteUsability.ROUTE_USABILITY_FAILED) return "Traffic blocked"
    val hopUp = peer == PeerContact.PEER_CONTACT_HANDSHAKE ||
        phase == OperationPhase.OPERATION_PHASE_CONNECTED ||
        phase == OperationPhase.OPERATION_PHASE_DEGRADED
    val captureUp = capture == CaptureState.CAPTURE_STATE_UP
    if (captureUp && egress == ObservedEgress.OBSERVED_EGRESS_BLOCK) return "Traffic blocked"
    if (captureUp && egress == ObservedEgress.OBSERVED_EGRESS_LOCAL_DIRECT) {
        return "Local networking active"
    }
    if (phase == OperationPhase.OPERATION_PHASE_CONNECTING) {
        return "Connecting"
    }
    if (captureUp &&
        phase == OperationPhase.OPERATION_PHASE_LOCAL_READY &&
        egress == ObservedEgress.OBSERVED_EGRESS_UNSPECIFIED
    ) {
        return "Starting networking"
    }
    if (hopUp && resolver == ResolverHealth.RESOLVER_HEALTH_FAILING && egress == ObservedEgress.OBSERVED_EGRESS_PRIVACY_HOP) return "DNS unavailable"
    if (
        peer == PeerContact.PEER_CONTACT_HANDSHAKE &&
        (route == RouteUsability.ROUTE_USABILITY_UNVERIFIED ||
            route == RouteUsability.ROUTE_USABILITY_UNKNOWN ||
            route == RouteUsability.ROUTE_USABILITY_UNSPECIFIED)
    ) {
        return "Tunnel established, reachability unverified"
    }
    if (
        captureUp &&
        peer == PeerContact.PEER_CONTACT_HANDSHAKE &&
        route == RouteUsability.ROUTE_USABILITY_VERIFIED &&
        resolver == ResolverHealth.RESOLVER_HEALTH_READY
    ) {
        return "Tunnel established"
    }
    return "Unknown"
}
