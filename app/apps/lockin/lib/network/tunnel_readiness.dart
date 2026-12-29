import 'package:lockin_proto/lockin_proto.dart';

/// Full VPN is selected and the WireGuard handshake is not live.
///
/// Direct and off do not wait on a handshake, so they stay quiet.
bool showConnectingVpn({
  required TunnelPlane plane,
  required bool handshakeLive,
}) {
  return plane == TunnelPlane.TUNNEL_PLANE_FULL_VPN && !handshakeLive;
}
