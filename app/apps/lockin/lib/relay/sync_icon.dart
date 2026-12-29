import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:lockin_proto/lockin_proto.dart';

/// One launcher icon in the shared inventory. Larger PNGs are shrunk or dropped.
const syncedIconMaxBytes = 12 * 1024;

/// All icons on one device, within the state sync pad.
const syncedInventoryIconBudget = 1536 * 1024;

final _shrunk = <int, Uint8List>{};

int _mix(List<int> bytes) {
  var hash = 0x811c9dc5;
  for (final byte in bytes) {
    hash ^= byte;
    hash = (hash * 0x01000193) & 0x7fffffff;
  }
  return hash ^ bytes.length;
}

/// PNG bytes safe to put in [SyncedAppEntry.icon].
///
/// Icons that already fit are returned unchanged so a desktop scan and the
/// phone publish the same bytes. Larger PNGs are redrawn at 48 px, then 32.
Future<Uint8List> iconForSync(List<int> raw) async {
  if (raw.isEmpty) return Uint8List(0);
  if (raw.length <= syncedIconMaxBytes) {
    return raw is Uint8List ? raw : Uint8List.fromList(raw);
  }
  final key = _mix(raw);
  final cached = _shrunk[key];
  if (cached != null) return cached;
  final shrunk = await _shrinkPng(raw);
  _shrunk[key] = shrunk;
  return shrunk;
}

Future<Uint8List> _shrinkPng(List<int> raw) async {
  try {
    final bytes = Uint8List.fromList(raw);
    for (final edge in const [48, 32]) {
      final codec = await ui.instantiateImageCodec(
        bytes,
        targetWidth: edge,
        targetHeight: edge,
      );
      final frame = await codec.getNextFrame();
      final data = await frame.image.toByteData(format: ui.ImageByteFormat.png);
      frame.image.dispose();
      codec.dispose();
      if (data == null) continue;
      final png = data.buffer.asUint8List();
      if (png.length <= syncedIconMaxBytes) return png;
    }
  } catch (_) {}
  return Uint8List(0);
}

/// Drops launcher icons that are too large for the encrypted device-apps blob.
///
/// Icons over [syncedIconMaxBytes] are cleared first. If the rest still exceed
/// [syncedInventoryIconBudget], the largest remaining icons are cleared until
/// the inventory fits. App ids and labels stay.
void fitSyncedAppIcons(List<SyncedAppEntry> apps) {
  for (final app in apps) {
    if (app.icon.length > syncedIconMaxBytes) app.icon = <int>[];
  }
  var total = 0;
  for (final app in apps) {
    total += app.icon.length;
  }
  if (total <= syncedInventoryIconBudget) return;
  final order = [for (var i = 0; i < apps.length; i++) i]
    ..sort((left, right) {
      final bySize = apps[right].icon.length.compareTo(apps[left].icon.length);
      if (bySize != 0) return bySize;
      return left.compareTo(right);
    });
  for (final index in order) {
    if (total <= syncedInventoryIconBudget) break;
    total -= apps[index].icon.length;
    apps[index].icon = <int>[];
  }
}
