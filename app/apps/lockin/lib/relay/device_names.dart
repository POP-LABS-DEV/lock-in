import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';

/// Per-device names inside the encrypted account profile.
///
/// A stamped rename wins for that device. Names saved before stamps existed
/// use the profile time and lose to any stamped rename. This matches
/// `lockin_sync::device_names`.

class _Stamp {
  const _Stamp.exact(this.millis) : legacy = false;
  const _Stamp.legacy(this.millis) : legacy = true;

  final int millis;
  final bool legacy;
}

class _Entry {
  const _Entry(this.name, this.stamp);

  final String name;
  final _Stamp stamp;
}

/// True when [deviceId] has a per-device rename time.
bool hasExactDeviceNameStamp(SyncedAccountProfile profile, String deviceId) {
  final stamp = profile.deviceNameUpdatedAtUnixMs[deviceId];
  return stamp != null && stamp > Int64.ZERO;
}

/// Local name to write, or null when the encrypted name should stay.
///
/// An explicit custom name replaces an unstamped entry. A fallback name
/// (model or hostname) only fills a device that has no name yet.
String? localDeviceNameToPublish({
  required SyncedAccountProfile profile,
  required String deviceId,
  required String explicit,
  required String fallback,
}) {
  final current = (profile.deviceNames[deviceId] ?? '').trim();
  final custom = explicit.trim();
  final plain = fallback.trim();
  if (custom.isNotEmpty &&
      custom != current &&
      !hasExactDeviceNameStamp(profile, deviceId)) {
    return custom;
  }
  if (current.isEmpty && custom.isEmpty && plain.isNotEmpty) return plain;
  return null;
}

/// Writes one device name and its stamp onto [profile].
void stampDeviceName(
  SyncedAccountProfile profile,
  String deviceId,
  String name,
  int nowUnixMs,
) {
  final trimmed = name.trim();
  if (deviceId.isEmpty || trimmed.isEmpty) return;
  profile.deviceNames[deviceId] = trimmed;
  profile.deviceNameUpdatedAtUnixMs[deviceId] = Int64(nowUnixMs);
  if (profile.updatedAtUnixMs < Int64(nowUnixMs)) {
    profile.updatedAtUnixMs = Int64(nowUnixMs);
  }
}

/// Encrypted name when one is set. Otherwise the relay label, unless that
/// label is the raw device id.
String syncedDeviceLabel({
  required String deviceId,
  SyncedAccountProfile? profile,
  String relayName = '',
}) {
  final synced = (profile?.deviceNames[deviceId] ?? '').trim();
  if (synced.isNotEmpty && synced != deviceId) return synced;
  final relay = relayName.trim();
  if (relay.isNotEmpty && relay != deviceId) return relay;
  return '';
}

/// Applies encrypted names onto a shared app inventory.
void applySyncedDeviceLabels(
  SyncedDeviceApps apps,
  SyncedAccountProfile profile,
) {
  for (final inventory in apps.byDevice.values) {
    final label = syncedDeviceLabel(
      deviceId: inventory.deviceId,
      profile: profile,
      relayName: inventory.displayName,
    );
    if (label.isNotEmpty) inventory.displayName = label;
  }
}

/// Merges device names. The higher stamp wins per device id.
({Map<String, String> names, Map<String, int> stamps}) mergeDeviceNames(
  SyncedAccountProfile local,
  SyncedAccountProfile remote,
) {
  final ids = <String>{...local.deviceNames.keys, ...remote.deviceNames.keys};
  final names = <String, String>{};
  final stamps = <String, int>{};
  for (final id in ids) {
    if (id.isEmpty) continue;
    final left = _entry(local, id);
    final right = _entry(remote, id);
    final _Entry? chosen;
    if (left != null && right != null) {
      if (_beats(left.stamp, right.stamp)) {
        chosen = left;
      } else if (_beats(right.stamp, left.stamp)) {
        chosen = right;
      } else if (remote.updatedAtUnixMs > local.updatedAtUnixMs) {
        chosen = right;
      } else {
        chosen = left;
      }
    } else {
      chosen = left ?? right;
    }
    if (chosen == null) continue;
    final name = chosen.name.trim();
    if (name.isEmpty) continue;
    names[id] = name;
    if (chosen.stamp.millis > 0) stamps[id] = chosen.stamp.millis;
  }
  return (names: names, stamps: stamps);
}

_Entry? _entry(SyncedAccountProfile profile, String deviceId) {
  final name = (profile.deviceNames[deviceId] ?? '').trim();
  if (name.isEmpty) return null;
  return _Entry(name, _stamp(profile, deviceId));
}

_Stamp _stamp(SyncedAccountProfile profile, String deviceId) {
  final raw = profile.deviceNameUpdatedAtUnixMs[deviceId];
  if (raw != null && raw > Int64.ZERO) return _Stamp.exact(raw.toInt());
  final anyExact = profile.deviceNameUpdatedAtUnixMs.values.any(
    (stamp) => stamp > Int64.ZERO,
  );
  if (anyExact) return const _Stamp.exact(0);
  final updated = profile.updatedAtUnixMs.toInt();
  return _Stamp.legacy(updated < 0 ? 0 : updated);
}

bool _beats(_Stamp left, _Stamp right) {
  if (!left.legacy && !right.legacy) return left.millis > right.millis;
  if (!left.legacy && right.legacy) return left.millis > 0;
  if (left.legacy && !right.legacy) return right.millis <= 0;
  return left.millis > right.millis;
}
