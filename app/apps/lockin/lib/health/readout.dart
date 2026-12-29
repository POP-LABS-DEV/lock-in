import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/health_repo.dart';
import '../data/network_repo.dart';
import '../network/network_status.dart';
import '../platform/capabilities.dart';

class VpnReading {
  const VpnReading({required this.status, required this.caption});

  final ProtectionStatus status;
  final String caption;
}

/// The coordinator snapshot. A handshake is not Up. A missing snapshot is
/// not Off.
Future<VpnReading> vpnReading(
  NetworkRepo repo, {
  required bool required,
}) async {
  List<int> bytes = const [];
  try {
    bytes = await repo.runtime();
  } catch (_) {
    bytes = const [];
  }
  final status = networkStatus(runtimeFrom(bytes));
  return VpnReading(
    status: _vpnStatus(status.mark, required: required),
    caption: status.title,
  );
}

ProtectionStatus _vpnStatus(NetworkMark mark, {required bool required}) {
  return switch (mark) {
    NetworkMark.up => ProtectionStatus.up,
    NetworkMark.off => required ? ProtectionStatus.down : ProtectionStatus.off,
    NetworkMark.down || NetworkMark.unknown => ProtectionStatus.down,
  };
}

List<ProtectionTileView> protectionTiles(
  HealthSnapshot health,
  VpnReading vpn, {
  PermissionBits? permissions,
}) {
  final granted = permissions?.accessibility ?? true;
  final accessibilityUp = granted && health.accessibility.up;
  final permissionTitle = PlatformCapabilities.isIOS
      ? 'Screen Time'
      : 'Accessibility';
  return [
    ProtectionTileView(
      id: ProtectionTileId.accessibility,
      title: permissionTitle,
      caption: granted
          ? sensorCaption(health.accessibility)
          : 'Permission is off',
      status: accessibilityUp ? ProtectionStatus.up : ProtectionStatus.down,
    ),
    ProtectionTileView(
      id: ProtectionTileId.vpn,
      title: 'VPN',
      caption: vpn.caption,
      status: vpn.status,
    ),
    ProtectionTileView(
      id: ProtectionTileId.extensions,
      title: 'Extensions',
      caption: health.extensions.up
          ? 'No browser extension paired'
          : sensorCaption(health.extensions),
      status: health.extensions.up
          ? ProtectionStatus.off
          : ProtectionStatus.down,
    ),
    ProtectionTileView(
      id: ProtectionTileId.clock,
      title: 'Clock',
      caption: health.clock.up
          ? 'No time change seen'
          : sensorCaption(health.clock),
      status: health.clock.up ? ProtectionStatus.up : ProtectionStatus.down,
    ),
  ];
}

List<TamperRowView> tamperRows(HealthSnapshot health) {
  return [
    for (final fact in health.tampers)
      TamperRowView(
        what: fact.what,
        rule: fact.rule,
        when: formatWhen(fact.atUnixMs),
      ),
  ];
}

String sensorCaption(SensorBit bit) {
  if (bit.up) return '';
  final subject = bit.subject.trim();
  final when = shortWhen(bit.sinceUnixMs);
  if (subject.isEmpty && when.isEmpty) return 'No report';
  if (subject.isEmpty) return when;
  if (when.isEmpty) return subject;
  return '$subject\n$when';
}

String formatWhen(int unixMs) {
  if (unixMs <= 0) return 'Unknown time';
  final time = DateTime.fromMillisecondsSinceEpoch(unixMs);
  final hour = time.hour % 12 == 0 ? 12 : time.hour % 12;
  final minute = time.minute.toString().padLeft(2, '0');
  final suffix = time.hour >= 12 ? 'pm' : 'am';
  return '${time.day} ${_months[time.month - 1]} ${time.year}, '
      '$hour:$minute $suffix';
}

String shortWhen(int unixMs) {
  if (unixMs <= 0) return '';
  final time = DateTime.fromMillisecondsSinceEpoch(unixMs);
  return '${time.day} ${_months[time.month - 1]}';
}

String baseName(String path) {
  final trimmed = path.trim();
  if (trimmed.isEmpty) return '';
  final slash = trimmed.lastIndexOf('/');
  if (slash < 0) return trimmed;
  return trimmed.substring(slash + 1);
}

const _months = <String>[
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];
