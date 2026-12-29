import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/network/network_status.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

NetworkRuntimeState _state({
  CaptureState? capture,
  OperationPhase? phase,
  PeerContact? peer,
  RouteUsability? route,
  ResolverHealth? resolver,
  ObservedEgress? egress,
}) {
  return NetworkRuntimeState(
    androidCapture: capture,
    operationPhase: phase,
    peerContact: peer,
    routeUsability: route,
    resolverHealth: resolver,
    egress: egress,
  );
}

void main() {
  test('establishing or permission required is starting, and cancel', () {
    for (final capture in [
      CaptureState.CAPTURE_STATE_ESTABLISHING,
      CaptureState.CAPTURE_STATE_PERMISSION_REQUIRED,
    ]) {
      final status = networkStatus(_state(capture: capture));
      expect(status.title, 'Starting networking');
      expect(status.footer, 'Cancel');
      expect(status.action, FooterAction.cancel);
      expect(status.title.contains('VPN is on'), isFalse);
    }
    final phase = networkStatus(
      _state(phase: OperationPhase.OPERATION_PHASE_STARTING),
    );
    expect(phase.title, 'Starting networking');
    expect(phase.footer, 'Cancel');

    final connecting = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        phase: OperationPhase.OPERATION_PHASE_CONNECTING,
      ),
    );
    expect(connecting.title, 'Connecting');
    expect(connecting.footer, 'Stop');
    expect(connecting.mark, NetworkMark.down);

    final localUnspecified = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        phase: OperationPhase.OPERATION_PHASE_LOCAL_READY,
      ),
    );
    expect(localUnspecified.title, 'Starting networking');
    expect(localUnspecified.footer, 'Stop');
  });

  test('local direct is not VPN on', () {
    final status = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        egress: ObservedEgress.OBSERVED_EGRESS_LOCAL_DIRECT,
        peer: PeerContact.PEER_CONTACT_NONE,
      ),
    );
    expect(status.title, 'Local networking active');
    expect(status.detail, 'Upstream disconnected.');
    expect(status.footer, 'Stop');
    expect(status.title.contains('VPN is on'), isFalse);
  });

  test('egress block is traffic blocked', () {
    final status = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        egress: ObservedEgress.OBSERVED_EGRESS_BLOCK,
      ),
    );
    expect(status.title, 'Traffic blocked');
    expect(status.mark, isNot(NetworkMark.up));
  });

  test('handshake with an unverified or unknown route is not all healthy', () {
    for (final route in [
      RouteUsability.ROUTE_USABILITY_UNVERIFIED,
      RouteUsability.ROUTE_USABILITY_UNKNOWN,
      RouteUsability.ROUTE_USABILITY_UNSPECIFIED,
    ]) {
      final status = networkStatus(
        _state(
          capture: CaptureState.CAPTURE_STATE_UP,
          peer: PeerContact.PEER_CONTACT_HANDSHAKE,
          route: route,
          resolver: ResolverHealth.RESOLVER_HEALTH_READY,
        ),
      );
      expect(status.title, 'Tunnel established, reachability unverified');
      expect(status.peer, 'Peer contacted');
      expect(status.dns, 'DNS ready');
      expect(status.peer, isNot('Live'));
      expect(status.tone, isNot(LockinTone.ok));
      expect(status.mark, isNot(NetworkMark.up));
    }
  });

  test('a failed route or a reconnect is not a success', () {
    final failed = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        route: RouteUsability.ROUTE_USABILITY_FAILED,
        peer: PeerContact.PEER_CONTACT_HANDSHAKE,
      ),
    );
    expect(failed.title, 'Traffic blocked');
    expect(failed.mark, isNot(NetworkMark.up));

    final reconnecting = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        phase: OperationPhase.OPERATION_PHASE_RECONNECTING,
        peer: PeerContact.PEER_CONTACT_HANDSHAKE,
        route: RouteUsability.ROUTE_USABILITY_VERIFIED,
      ),
    );
    expect(reconnecting.title, 'Reconnecting');
    expect(reconnecting.tone, isNot(LockinTone.ok));
  });

  test('a failing resolver on a privacy hop is DNS unavailable', () {
    final status = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        peer: PeerContact.PEER_CONTACT_HANDSHAKE,
        route: RouteUsability.ROUTE_USABILITY_VERIFIED,
        resolver: ResolverHealth.RESOLVER_HEALTH_FAILING,
        egress: ObservedEgress.OBSERVED_EGRESS_PRIVACY_HOP,
      ),
    );
    expect(status.title, 'DNS unavailable');
    expect(status.dns, 'DNS unavailable');
    expect(status.peer, 'Peer contacted');
    expect(status.mark, isNot(NetworkMark.up));
  });

  test('a failing resolver on local direct is local networking active', () {
    final status = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        peer: PeerContact.PEER_CONTACT_HANDSHAKE,
        route: RouteUsability.ROUTE_USABILITY_VERIFIED,
        resolver: ResolverHealth.RESOLVER_HEALTH_FAILING,
        egress: ObservedEgress.OBSERVED_EGRESS_LOCAL_DIRECT,
      ),
    );
    expect(status.title, 'Local networking active');
    expect(status.detail, 'Upstream handshake stale.');
    expect(status.mark, isNot(NetworkMark.up));
  });

  test('an old handshake is historical when capture is absent', () {
    final status = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_ABSENT,
        peer: PeerContact.PEER_CONTACT_HISTORICAL,
      ),
    );
    expect(status.title, 'Networking inactive');
    expect(status.peer, 'Historical');
    expect(status.handshake, 'Historical');
    expect(status.peer, isNot('Live'));
    expect(status.footer, 'Start networking');
  });

  test('stopping is stopping', () {
    final status = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        phase: OperationPhase.OPERATION_PHASE_STOPPING,
      ),
    );
    expect(status.title, 'Stopping');
    expect(status.footer, 'Stop');
  });

  test('missing fields stay unknown', () {
    final status = networkStatus(NetworkRuntimeState());
    expect(status.title, 'Unknown');
    expect(status.peer, 'Unknown');
    expect(status.dns, 'Unknown');
    expect(status.action, FooterAction.none);
    expect(status.mark, NetworkMark.unknown);
    expect(status.title, isNot('Off'));
    expect(status.mark, isNot(NetworkMark.up));
    expect(networkStatus(null).title, 'Unknown');

    final handshakeOnly = networkStatus(
      _state(
        capture: CaptureState.CAPTURE_STATE_UP,
        peer: PeerContact.PEER_CONTACT_HANDSHAKE,
      ),
    );
    expect(handshakeOnly.title, 'Tunnel established, reachability unverified');
    expect(handshakeOnly.title, isNot('Tunnel established'));
    expect(handshakeOnly.title, isNot('Unknown'));
    expect(handshakeOnly.peer, 'Peer contacted');
    expect(handshakeOnly.dns, 'Unknown');
    expect(handshakeOnly.mark, isNot(NetworkMark.up));
  });

  test('another epoch is stale even with a higher revision', () {
    final shown = NetworkRuntimeState(
      sessionEpoch: Int64(4),
      stateRevision: Int64(2),
      androidCapture: CaptureState.CAPTURE_STATE_UP,
      egress: ObservedEgress.OBSERVED_EGRESS_LOCAL_DIRECT,
      peerContact: PeerContact.PEER_CONTACT_NONE,
    );
    final foreign = NetworkRuntimeState(
      sessionEpoch: Int64(9),
      stateRevision: Int64(80),
      androidCapture: CaptureState.CAPTURE_STATE_UP,
      peerContact: PeerContact.PEER_CONTACT_HANDSHAKE,
      routeUsability: RouteUsability.ROUTE_USABILITY_VERIFIED,
      resolverHealth: ResolverHealth.RESOLVER_HEALTH_READY,
    );
    expect(networkStatus(shown).title, 'Local networking active');
    expect(networkStatus(foreign).title, 'Tunnel established');
    expect(
      runtimeOrder(shown.writeToBuffer(), foreign.writeToBuffer()),
      RuntimeOrder.stale,
    );

    final older = NetworkRuntimeState(
      sessionEpoch: Int64(4),
      stateRevision: Int64(1),
      androidCapture: CaptureState.CAPTURE_STATE_UP,
      peerContact: PeerContact.PEER_CONTACT_HANDSHAKE,
    );
    expect(
      networkStatus(older).title,
      'Tunnel established, reachability unverified',
    );
    expect(
      runtimeOrder(shown.writeToBuffer(), older.writeToBuffer()),
      RuntimeOrder.stale,
    );
    expect(
      runtimeOrder(shown.writeToBuffer(), shown.writeToBuffer()),
      RuntimeOrder.current,
    );
  });
}
