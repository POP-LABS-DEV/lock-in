import 'dart:convert';
import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'sharing.dart';

class PartnerStatusEntry {
  const PartnerStatusEntry({
    required this.deviceId,
    required this.deviceName,
    required this.atUnixMs,
    required this.snapshot,
  });

  final String deviceId;
  final String deviceName;
  final int atUnixMs;
  final StatusSnapshot snapshot;

  Map<String, Object?> toJson() => {
    'device_id': deviceId,
    'device_name': deviceName,
    'at_unix_ms': atUnixMs,
    'proto_b64': base64Encode(snapshot.writeToBuffer()),
  };

  static PartnerStatusEntry? fromJson(Object? raw) {
    if (raw is! Map) return null;
    final b64 = raw['proto_b64'];
    if (b64 is! String || b64.isEmpty) return null;
    try {
      return PartnerStatusEntry(
        deviceId: (raw['device_id'] ?? '').toString(),
        deviceName: (raw['device_name'] ?? '').toString(),
        atUnixMs: (raw['at_unix_ms'] as num?)?.toInt() ?? 0,
        snapshot: StatusSnapshot.fromBuffer(base64Decode(b64)),
      );
    } catch (_) {
      return null;
    }
  }
}

class PartnerTamperEntry {
  const PartnerTamperEntry({
    required this.deviceId,
    required this.deviceName,
    required this.record,
  });

  final String deviceId;
  final String deviceName;
  final TamperRecord record;

  Map<String, Object?> toJson() => {
    'device_id': deviceId,
    'device_name': deviceName,
    'proto_b64': base64Encode(record.writeToBuffer()),
  };

  static PartnerTamperEntry? fromJson(Object? raw) {
    if (raw is! Map) return null;
    final b64 = raw['proto_b64'];
    if (b64 is! String || b64.isEmpty) return null;
    try {
      return PartnerTamperEntry(
        deviceId: (raw['device_id'] ?? '').toString(),
        deviceName: (raw['device_name'] ?? '').toString(),
        record: TamperRecord.fromBuffer(base64Decode(b64)),
      );
    } catch (_) {
      return null;
    }
  }
}

class PartnerBlockEntry {
  const PartnerBlockEntry({
    required this.deviceId,
    required this.deviceName,
    required this.record,
  });

  final String deviceId;
  final String deviceName;
  final BlockRecord record;

  Map<String, Object?> toJson() => {
    'device_id': deviceId,
    'device_name': deviceName,
    'proto_b64': base64Encode(record.writeToBuffer()),
  };

  static PartnerBlockEntry? fromJson(Object? raw) {
    if (raw is! Map) return null;
    final b64 = raw['proto_b64'];
    if (b64 is! String || b64.isEmpty) return null;
    try {
      return PartnerBlockEntry(
        deviceId: (raw['device_id'] ?? '').toString(),
        deviceName: (raw['device_name'] ?? '').toString(),
        record: BlockRecord.fromBuffer(base64Decode(b64)),
      );
    } catch (_) {
      return null;
    }
  }
}

class PartnerBrowsingEntry {
  const PartnerBrowsingEntry({
    required this.deviceId,
    required this.deviceName,
    required this.record,
  });

  final String deviceId;
  final String deviceName;
  final BrowsingRecord record;

  Map<String, Object?> toJson() => {
    'device_id': deviceId,
    'device_name': deviceName,
    'proto_b64': base64Encode(record.writeToBuffer()),
  };

  static PartnerBrowsingEntry? fromJson(Object? raw) {
    if (raw is! Map) return null;
    final b64 = raw['proto_b64'];
    if (b64 is! String || b64.isEmpty) return null;
    try {
      return PartnerBrowsingEntry(
        deviceId: (raw['device_id'] ?? '').toString(),
        deviceName: (raw['device_name'] ?? '').toString(),
        record: BrowsingRecord.fromBuffer(base64Decode(b64)),
      );
    } catch (_) {
      return null;
    }
  }
}

class PartnerMetricsEntry {
  const PartnerMetricsEntry({
    required this.deviceId,
    required this.deviceName,
    required this.atUnixMs,
    required this.snapshot,
  });

  final String deviceId;
  final String deviceName;
  final int atUnixMs;
  final MetricsSnapshot snapshot;

  Map<String, Object?> toJson() => {
    'device_id': deviceId,
    'device_name': deviceName,
    'at_unix_ms': atUnixMs,
    'proto_b64': base64Encode(snapshot.writeToBuffer()),
  };

  static PartnerMetricsEntry? fromJson(Object? raw) {
    if (raw is! Map) return null;
    final b64 = raw['proto_b64'];
    if (b64 is! String || b64.isEmpty) return null;
    try {
      return PartnerMetricsEntry(
        deviceId: (raw['device_id'] ?? '').toString(),
        deviceName: (raw['device_name'] ?? '').toString(),
        atUnixMs: (raw['at_unix_ms'] as num?)?.toInt() ?? 0,
        snapshot: MetricsSnapshot.fromBuffer(base64Decode(b64)),
      );
    } catch (_) {
      return null;
    }
  }
}

/// Isolated per-partnership accountability feeds, profile, and bidirectional sharing state.
class BuddyPartnerState {
  BuddyPartnerState({required this.partnership});

  Partnership partnership;
  SharingPolicy? partnerSharing;
  int partnerSharingUpdatedAtMs = 0;

  Uint8List? avatar;
  String avatarSha256 = '';
  int profileUpdatedAtMs = 0;
  final Map<String, String> deviceNames = {};

  final Map<String, PartnerStatusEntry> deviceStatuses = {};
  final List<StatusSnapshot> statuses = [];
  final List<PartnerTamperEntry> tampers = [];
  final Set<String> _seenTampers = {};
  final Map<int, DailyRollup> dailyRollups = {};
  Insights? latestInsights;
  int insightsAtMs = 0;
  final List<PartnerBlockEntry> blockEntries = [];
  final List<BlockRecord> blocks = [];
  final Set<String> _seenBlocks = {};
  Review? latestReview;
  int reviewAtMs = 0;
  final List<PartnerBrowsingEntry> browsingEntries = [];
  final List<BrowsingRecord> browsingHistory = [];
  final Set<String> _seenBrowsing = {};
  final Map<String, PartnerMetricsEntry> deviceMetrics = {};
  final List<PartnerMetricsEntry> metricsHistory = [];
  final Set<String> _seenMetrics = {};

  String get id => partnership.id;

  String get displayName {
    final trimmed = partnership.partnerDisplayName.trim();
    return trimmed.isEmpty ? 'Buddy' : trimmed;
  }

  List<String> get deviceLabels {
    final seen = <String>{};
    final out = <String>[];
    for (final name in deviceNames.values) {
      final trimmed = name.trim();
      if (trimmed.isNotEmpty && seen.add(trimmed)) out.add(trimmed);
    }
    out.sort((a, b) => a.toLowerCase().compareTo(b.toLowerCase()));
    return out;
  }

  List<DailyRollup> get sortedRollups {
    final days = dailyRollups.values.toList()
      ..sort((a, b) => a.epochDay.compareTo(b.epochDay));
    return days;
  }

  bool recordDeviceName(String deviceId, String rawName) {
    final trimmed = rawName.trim();
    if (deviceId.isEmpty || trimmed.isEmpty) return false;
    if (deviceNames[deviceId] == trimmed) return false;
    deviceNames[deviceId] = trimmed;
    return true;
  }

  String deviceLabel(String deviceId, String fallbackName) {
    if (fallbackName.trim().isNotEmpty) return fallbackName.trim();
    return deviceNames[deviceId] ?? '';
  }

  bool applyPartnerSharing(SharingPolicy policy, int atMs) {
    if (atMs > 0 && atMs < partnerSharingUpdatedAtMs) return false;
    if (atMs > 0) partnerSharingUpdatedAtMs = atMs;
    partnerSharing = policy.deepCopy();
    return true;
  }

  bool recordStatus({
    required String deviceId,
    required String deviceName,
    required int atMs,
    required StatusSnapshot snapshot,
  }) {
    final key = deviceId.isEmpty ? 'default' : deviceId;
    final label = deviceLabel(deviceId, deviceName);
    final copy = snapshot.deepCopy();
    statuses.add(copy);
    final existing = deviceStatuses[key];
    if (existing == null || atMs >= existing.atUnixMs) {
      deviceStatuses[key] = PartnerStatusEntry(
        deviceId: key,
        deviceName: label,
        atUnixMs: atMs,
        snapshot: copy,
      );
    }
    return true;
  }

  bool recordTamper({
    required String deviceId,
    required String deviceName,
    required TamperRecord record,
  }) {
    final dedupe = record.id.isNotEmpty
        ? '$deviceId:${record.id}'
        : '$deviceId:${record.atUnixMs}:${record.kind.value}:${record.appId}';
    if (!_seenTampers.add(dedupe)) return false;
    tampers.add(
      PartnerTamperEntry(
        deviceId: deviceId,
        deviceName: deviceLabel(deviceId, deviceName),
        record: record.deepCopy(),
      ),
    );
    tampers.sort((a, b) => b.record.atUnixMs.compareTo(a.record.atUnixMs));
    if (tampers.length > 200) {
      tampers.removeRange(200, tampers.length);
    }
    return true;
  }

  bool recordDailyRollup(DailyRollup rollup) {
    final day = rollup.epochDay.toInt();
    dailyRollups[day] = rollup.deepCopy();
    if (dailyRollups.length > 30) {
      final oldest = dailyRollups.keys.toList()..sort();
      for (final key in oldest.take(dailyRollups.length - 30)) {
        dailyRollups.remove(key);
      }
    }
    return true;
  }

  bool recordInsights(Insights insights, int atMs) {
    if (atMs > 0 && atMs < insightsAtMs) return false;
    if (atMs > 0) insightsAtMs = atMs;
    latestInsights = insights.deepCopy();
    for (final day in insights.days) {
      dailyRollups.putIfAbsent(day.epochDay.toInt(), () => day.deepCopy());
    }
    return true;
  }

  bool recordBlock({
    required String deviceId,
    required String deviceName,
    required BlockRecord record,
  }) {
    final id = record.id;
    if (id.isNotEmpty && !_seenBlocks.add('$deviceId:$id')) return false;
    final copy = record.deepCopy();
    blocks.add(copy);
    blockEntries.add(
      PartnerBlockEntry(
        deviceId: deviceId,
        deviceName: deviceLabel(deviceId, deviceName),
        record: copy,
      ),
    );
    blockEntries.sort((a, b) => b.record.atUnixMs.compareTo(a.record.atUnixMs));
    if (blockEntries.length > 300) {
      blockEntries.removeRange(300, blockEntries.length);
    }
    return true;
  }

  bool recordReview(Review review, int atMs) {
    if (atMs > 0 && atMs < reviewAtMs) return false;
    if (atMs > 0) reviewAtMs = atMs;
    latestReview = review.deepCopy();
    return true;
  }

  bool recordBrowsing({
    required String deviceId,
    required String deviceName,
    required BrowsingRecord record,
  }) {
    final id = record.id;
    if (id.isNotEmpty && !_seenBrowsing.add('$deviceId:$id')) return false;
    final copy = record.deepCopy();
    browsingHistory.add(copy);
    if (browsingHistory.length > 500) {
      browsingHistory.removeRange(0, browsingHistory.length - 500);
    }
    browsingEntries.add(
      PartnerBrowsingEntry(
        deviceId: deviceId,
        deviceName: deviceLabel(deviceId, deviceName),
        record: copy,
      ),
    );
    browsingEntries.sort(
      (a, b) => b.record.atUnixMs.compareTo(a.record.atUnixMs),
    );
    if (browsingEntries.length > 500) {
      browsingEntries.removeRange(500, browsingEntries.length);
    }
    return true;
  }

  bool recordMetrics({
    required String deviceId,
    required String deviceName,
    required int atMs,
    required MetricsSnapshot snapshot,
  }) {
    final key = deviceId.isEmpty ? 'default' : deviceId;
    final stamp = snapshot.capturedAtUnixMs.toInt() > 0
        ? snapshot.capturedAtUnixMs.toInt()
        : atMs;
    final dedupe = '$key:$stamp:${snapshot.signals.length}';
    if (!_seenMetrics.add(dedupe)) return false;
    final label = deviceLabel(deviceId, deviceName);
    final entry = PartnerMetricsEntry(
      deviceId: key,
      deviceName: label,
      atUnixMs: stamp,
      snapshot: snapshot.deepCopy(),
    );
    final existing = deviceMetrics[key];
    if (existing == null || stamp >= existing.atUnixMs) {
      deviceMetrics[key] = entry;
    }
    metricsHistory.add(entry);
    metricsHistory.sort((a, b) => b.atUnixMs.compareTo(a.atUnixMs));
    if (metricsHistory.length > 120) {
      metricsHistory.removeRange(120, metricsHistory.length);
    }
    return true;
  }

  Map<String, Object?> toCacheJson() => {
    'partnership_id': partnership.id,
    if (partnerSharing != null) 'partner_sharing': sharingMap(partnerSharing!),
    'partner_sharing_at': partnerSharingUpdatedAtMs,
    'device_statuses': [for (final e in deviceStatuses.values) e.toJson()],
    'tampers': [for (final e in tampers.take(100)) e.toJson()],
    'daily_rollups': [
      for (final d in sortedRollups) base64Encode(d.writeToBuffer()),
    ],
    if (latestInsights != null)
      'insights_b64': base64Encode(latestInsights!.writeToBuffer()),
    'insights_at': insightsAtMs,
    'blocks': [for (final e in blockEntries.take(150)) e.toJson()],
    if (latestReview != null)
      'review_b64': base64Encode(latestReview!.writeToBuffer()),
    'review_at': reviewAtMs,
    'browsing': [for (final e in browsingEntries.take(250)) e.toJson()],
    'metrics_history': [for (final e in metricsHistory.take(80)) e.toJson()],
  };

  void applyCacheJson(Map<String, Object?> raw) {
    final rawSharing = raw['partner_sharing'];
    if (rawSharing is Map) {
      applyPartnerSharing(
        sharingFromMap(rawSharing),
        (raw['partner_sharing_at'] as num?)?.toInt() ?? 0,
      );
    }
    final rawStatuses = raw['device_statuses'];
    if (rawStatuses is List) {
      for (final item in rawStatuses) {
        final parsed = PartnerStatusEntry.fromJson(item);
        if (parsed != null) {
          recordStatus(
            deviceId: parsed.deviceId,
            deviceName: parsed.deviceName,
            atMs: parsed.atUnixMs,
            snapshot: parsed.snapshot,
          );
        }
      }
    }
    final rawTampers = raw['tampers'];
    if (rawTampers is List) {
      for (final item in rawTampers) {
        final parsed = PartnerTamperEntry.fromJson(item);
        if (parsed != null) {
          recordTamper(
            deviceId: parsed.deviceId,
            deviceName: parsed.deviceName,
            record: parsed.record,
          );
        }
      }
    }
    final rawRollups = raw['daily_rollups'];
    if (rawRollups is List) {
      for (final item in rawRollups) {
        if (item is String && item.isNotEmpty) {
          try {
            recordDailyRollup(DailyRollup.fromBuffer(base64Decode(item)));
          } catch (_) {}
        }
      }
    }
    final insightsB64 = raw['insights_b64'];
    if (insightsB64 is String && insightsB64.isNotEmpty) {
      try {
        recordInsights(
          Insights.fromBuffer(base64Decode(insightsB64)),
          (raw['insights_at'] as num?)?.toInt() ?? 0,
        );
      } catch (_) {}
    }
    final rawBlocks = raw['blocks'];
    if (rawBlocks is List) {
      for (final item in rawBlocks) {
        final parsed = PartnerBlockEntry.fromJson(item);
        if (parsed != null) {
          recordBlock(
            deviceId: parsed.deviceId,
            deviceName: parsed.deviceName,
            record: parsed.record,
          );
        }
      }
    }
    final reviewB64 = raw['review_b64'];
    if (reviewB64 is String && reviewB64.isNotEmpty) {
      try {
        recordReview(
          Review.fromBuffer(base64Decode(reviewB64)),
          (raw['review_at'] as num?)?.toInt() ?? 0,
        );
      } catch (_) {}
    }
    final rawBrowsing = raw['browsing'];
    if (rawBrowsing is List) {
      for (final item in rawBrowsing) {
        final parsed = PartnerBrowsingEntry.fromJson(item);
        if (parsed != null) {
          recordBrowsing(
            deviceId: parsed.deviceId,
            deviceName: parsed.deviceName,
            record: parsed.record,
          );
        }
      }
    }
    final rawMetrics = raw['metrics_history'];
    if (rawMetrics is List) {
      for (final item in rawMetrics) {
        final parsed = PartnerMetricsEntry.fromJson(item);
        if (parsed != null) {
          recordMetrics(
            deviceId: parsed.deviceId,
            deviceName: parsed.deviceName,
            atMs: parsed.atUnixMs,
            snapshot: parsed.snapshot,
          );
        }
      }
    }
  }
}

/// Formats a `DailyRollup` epoch day into a UTC midnight `DateTime`.
DateTime dateForEpochDay(Int64 epochDay) => DateTime.fromMillisecondsSinceEpoch(
  epochDay.toInt() * Duration.millisecondsPerDay,
  isUtc: true,
);
