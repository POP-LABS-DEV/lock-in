import 'dart:typed_data';

import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// How the protection tile should paint this snapshot.
///
/// [unknown] is a missing fact. It is not off and it is not a healthy VPN.
enum NetworkMark { up, down, off, unknown }

/// One reading of [NetworkRuntimeState] for the screen, the footer, and the
/// notification title. A handshake is not "VPN is on".
class NetworkStatus {
  const NetworkStatus({
    required this.title,
    required this.pill,
    required this.detail,
    required this.tone,
    required this.peer,
    required this.dns,
    required this.handshake,
    required this.action,
    required this.footer,
    required this.mark,
  });

  static const unknown = NetworkStatus(
    title: 'Unknown',
    pill: 'Unknown',
    detail: '',
    tone: LockinTone.neutral,
    peer: 'Unknown',
    dns: 'Unknown',
    handshake: '',
    action: FooterAction.none,
    footer: '',
    mark: NetworkMark.unknown,
  );

  final String title;
  final String pill;
  final String detail;
  final LockinTone tone;
  final String peer;
  final String dns;

  /// `Historical` when an old handshake must not be shown as live.
  final String handshake;
  final FooterAction action;
  final String footer;
  final NetworkMark mark;
}

/// How a newly fetched runtime sits against the one already painted.
///
/// A different session epoch is stale even when its revision is higher.
/// An older revision in the same session is stale. The same revision is
/// the current publication, not a newer one.
enum RuntimeOrder { newer, current, stale }

RuntimeOrder runtimeOrder(Uint8List? shown, Uint8List incoming) {
  final next = runtimeFrom(incoming);
  if (next == null) return RuntimeOrder.stale;
  final previous = runtimeFrom(shown);
  if (previous == null) return RuntimeOrder.newer;
  final nextEpoch = next.sessionEpoch;
  final previousEpoch = previous.sessionEpoch;
  if (!nextEpoch.isZero &&
      !previousEpoch.isZero &&
      nextEpoch != previousEpoch) {
    return RuntimeOrder.stale;
  }
  if (nextEpoch.isZero && !previousEpoch.isZero) return RuntimeOrder.stale;
  if (next.stateRevision < previous.stateRevision) return RuntimeOrder.stale;
  if (next.stateRevision == previous.stateRevision) return RuntimeOrder.current;
  return RuntimeOrder.newer;
}

NetworkRuntimeState? runtimeFrom(List<int>? bytes) {
  if (bytes == null || bytes.isEmpty) return null;
  try {
    return NetworkRuntimeState.fromBuffer(bytes);
  } catch (_) {
    return null;
  }
}

/// Labels for one coordinator snapshot. Null and an all-unset message stay
/// unknown. They are not off and they are not a success.
NetworkStatus networkStatus(NetworkRuntimeState? state) {
  if (state == null || _blank(state)) return NetworkStatus.unknown;
  final capture = state.androidCapture;
  final phase = state.operationPhase;
  final peer = state.peerContact;
  final route = state.routeUsability;
  final resolver = state.resolverHealth;
  final egress = state.egress;
  final historical =
      peer == PeerContact.PEER_CONTACT_HISTORICAL ||
      (capture == CaptureState.CAPTURE_STATE_ABSENT &&
          peer == PeerContact.PEER_CONTACT_HANDSHAKE);
  final peerText = historical ? 'Historical' : _peer(peer);
  final dnsText = _dns(resolver);
  final handshake = historical ? 'Historical' : '';

  if (phase == OperationPhase.OPERATION_PHASE_STOPPING) {
    return _status(
      title: 'Stopping',
      pill: 'Stopping',
      tone: LockinTone.info,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.stop,
      footer: 'Stop',
      mark: NetworkMark.down,
    );
  }
  if (_starting(capture, phase)) {
    return _status(
      title: 'Starting networking',
      pill: 'Starting',
      tone: LockinTone.info,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.cancel,
      footer: 'Cancel',
      mark: NetworkMark.down,
    );
  }
  if (phase == OperationPhase.OPERATION_PHASE_RECONNECTING) {
    return _status(
      title: 'Reconnecting',
      pill: 'Reconnecting',
      tone: LockinTone.danger,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: _hold(capture),
      footer: _hold(capture) == FooterAction.stop ? 'Stop' : '',
      mark: NetworkMark.down,
    );
  }
  if (capture == CaptureState.CAPTURE_STATE_ABSENT ||
      capture == CaptureState.CAPTURE_STATE_REVOKED) {
    return _status(
      title: 'Networking inactive',
      pill: 'Inactive',
      detail: capture == CaptureState.CAPTURE_STATE_REVOKED
          ? 'Permission revoked.'
          : '',
      tone: LockinTone.neutral,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.start,
      footer: 'Start networking',
      mark: NetworkMark.off,
    );
  }
  if (route == RouteUsability.ROUTE_USABILITY_FAILED) {
    return _status(
      title: 'Traffic blocked',
      pill: 'Blocked',
      tone: LockinTone.danger,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: _hold(capture),
      footer: _hold(capture) == FooterAction.stop ? 'Stop' : '',
      mark: NetworkMark.down,
    );
  }
  final hopUp = _hopUp(peer, phase);
  final captureUp = capture == CaptureState.CAPTURE_STATE_UP;
  if (captureUp && egress == ObservedEgress.OBSERVED_EGRESS_BLOCK) {
    return _status(
      title: 'Traffic blocked',
      pill: 'Blocked',
      tone: LockinTone.danger,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.stop,
      footer: 'Stop',
      mark: NetworkMark.down,
    );
  }
  if (captureUp && egress == ObservedEgress.OBSERVED_EGRESS_LOCAL_DIRECT) {
    return _status(
      title: 'Local networking active',
      pill: 'Local',
      detail: hopUp ? 'Upstream handshake stale.' : 'Upstream disconnected.',
      tone: LockinTone.info,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.stop,
      footer: 'Stop',
      mark: NetworkMark.down,
    );
  }
  if (phase == OperationPhase.OPERATION_PHASE_CONNECTING) {
    return _status(
      title: 'Connecting',
      pill: 'Connecting',
      tone: LockinTone.info,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.stop,
      footer: 'Stop',
      mark: NetworkMark.down,
    );
  }
  if (captureUp &&
      phase == OperationPhase.OPERATION_PHASE_LOCAL_READY &&
      egress == ObservedEgress.OBSERVED_EGRESS_UNSPECIFIED) {
    return _status(
      title: 'Starting networking',
      pill: 'Starting',
      tone: LockinTone.info,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.stop,
      footer: 'Stop',
      mark: NetworkMark.down,
    );
  }
  if (hopUp &&
      resolver == ResolverHealth.RESOLVER_HEALTH_FAILING &&
      egress == ObservedEgress.OBSERVED_EGRESS_PRIVACY_HOP) {
    return _status(
      title: 'DNS unavailable',
      pill: 'DNS',
      tone: LockinTone.danger,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.stop,
      footer: 'Stop',
      mark: NetworkMark.down,
    );
  }
  if (peer == PeerContact.PEER_CONTACT_HANDSHAKE &&
      (route == RouteUsability.ROUTE_USABILITY_UNVERIFIED ||
          route == RouteUsability.ROUTE_USABILITY_UNKNOWN ||
          route == RouteUsability.ROUTE_USABILITY_UNSPECIFIED)) {
    return _status(
      title: 'Tunnel established, reachability unverified',
      pill: 'Unverified',
      tone: LockinTone.info,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.stop,
      footer: 'Stop',
      mark: NetworkMark.down,
    );
  }
  if (captureUp &&
      peer == PeerContact.PEER_CONTACT_HANDSHAKE &&
      route == RouteUsability.ROUTE_USABILITY_VERIFIED &&
      resolver == ResolverHealth.RESOLVER_HEALTH_READY) {
    return _status(
      title: 'Tunnel established',
      pill: 'Tunnel',
      tone: LockinTone.info,
      peer: peerText,
      dns: dnsText,
      handshake: handshake,
      action: FooterAction.stop,
      footer: 'Stop',
      mark: NetworkMark.up,
    );
  }
  return _status(
    title: 'Unknown',
    pill: 'Unknown',
    tone: LockinTone.neutral,
    peer: peerText,
    dns: dnsText,
    handshake: handshake,
    action: FooterAction.none,
    footer: '',
    mark: NetworkMark.unknown,
  );
}

String lockdownLine(LockdownObservation value) {
  if (value == LockdownObservation.LOCKDOWN_OBSERVATION_ON) return 'On';
  if (value == LockdownObservation.LOCKDOWN_OBSERVATION_OFF) return 'Off';
  return 'Unknown';
}

bool _blank(NetworkRuntimeState state) {
  return state.androidCapture == CaptureState.CAPTURE_STATE_UNSPECIFIED &&
      state.operationPhase == OperationPhase.OPERATION_PHASE_UNSPECIFIED &&
      state.peerContact == PeerContact.PEER_CONTACT_UNSPECIFIED &&
      state.routeUsability == RouteUsability.ROUTE_USABILITY_UNSPECIFIED &&
      state.resolverHealth == ResolverHealth.RESOLVER_HEALTH_UNSPECIFIED &&
      state.egress == ObservedEgress.OBSERVED_EGRESS_UNSPECIFIED;
}

bool _starting(CaptureState capture, OperationPhase phase) {
  return capture == CaptureState.CAPTURE_STATE_ESTABLISHING ||
      capture == CaptureState.CAPTURE_STATE_PERMISSION_REQUIRED ||
      phase == OperationPhase.OPERATION_PHASE_STARTING ||
      phase == OperationPhase.OPERATION_PHASE_PERMISSION_REQUIRED;
}

bool _hopUp(PeerContact peer, OperationPhase phase) {
  return peer == PeerContact.PEER_CONTACT_HANDSHAKE ||
      phase == OperationPhase.OPERATION_PHASE_CONNECTED ||
      phase == OperationPhase.OPERATION_PHASE_DEGRADED;
}

FooterAction _hold(CaptureState capture) {
  if (capture == CaptureState.CAPTURE_STATE_UP) return FooterAction.stop;
  return FooterAction.none;
}

String _peer(PeerContact contact) {
  if (contact == PeerContact.PEER_CONTACT_HANDSHAKE) return 'Peer contacted';
  if (contact == PeerContact.PEER_CONTACT_HISTORICAL) return 'Historical';
  if (contact == PeerContact.PEER_CONTACT_NONE) return 'None';
  if (contact == PeerContact.PEER_CONTACT_LOST) return 'Lost';
  return 'Unknown';
}

String _dns(ResolverHealth health) {
  if (health == ResolverHealth.RESOLVER_HEALTH_READY) return 'DNS ready';
  if (health == ResolverHealth.RESOLVER_HEALTH_FAILING) {
    return 'DNS unavailable';
  }
  if (health == ResolverHealth.RESOLVER_HEALTH_NOT_IN_USE) {
    return 'DNS not in use';
  }
  return 'Unknown';
}

NetworkStatus _status({
  required String title,
  required String pill,
  String detail = '',
  required LockinTone tone,
  required String peer,
  required String dns,
  required String handshake,
  required FooterAction action,
  required String footer,
  required NetworkMark mark,
}) {
  return NetworkStatus(
    title: title,
    pill: pill,
    detail: detail,
    tone: tone,
    peer: peer,
    dns: dns,
    handshake: handshake,
    action: action,
    footer: footer,
    mark: mark,
  );
}
