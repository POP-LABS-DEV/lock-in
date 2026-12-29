import 'dart:typed_data';

import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'host_events.dart';

/// One sensor the protection page can show. Only outages are reported, so no
/// report is up. The page combines this with the permission bits.
class SensorBit {
  const SensorBit({this.up = true, this.subject = '', this.sinceUnixMs = 0});

  final bool up;
  final String subject;
  final int sinceUnixMs;
}

class TamperFact {
  const TamperFact({
    required this.what,
    required this.rule,
    required this.atUnixMs,
  });

  final String what;
  final String rule;
  final int atUnixMs;
}

class HealthSnapshot {
  const HealthSnapshot({
    required this.watchDown,
    required this.watchSinceUnixMs,
    required this.weightFile,
    required this.watchReason,
    required this.accessibility,
    required this.extensions,
    required this.clock,
    required this.tampers,
  });

  final bool watchDown;
  final int watchSinceUnixMs;
  final String weightFile;
  final String watchReason;
  final SensorBit accessibility;
  final SensorBit extensions;
  final SensorBit clock;
  final List<TamperFact> tampers;
}

abstract class HealthRepo {
  Future<Uint8List> screenStatus();

  Future<Uint8List> tampers(int sinceMs);

  Future<HealthSnapshot> snapshot();
}

/// Live enforcer wrapper. [onTamper] events stay in memory. The core log is
/// empty until a store exists. There is no poll.
class EnforcerHealthRepo implements HealthRepo {
  EnforcerHealthRepo(this._enforcer) {
    tamperEvents.stream.listen(_keepTamper);
    sensorEvents.stream.listen(_keepSensor);
  }

  final Enforcer _enforcer;
  final List<TamperRecord> _memory = [];
  SensorBit _accessibility = const SensorBit();
  SensorBit _extensions = const SensorBit();
  SensorBit _clock = const SensorBit();

  @override
  Future<Uint8List> screenStatus() async {
    final status = await _enforcer.screenStatus();
    return status.writeToBuffer();
  }

  @override
  Future<Uint8List> tampers(int sinceMs) async {
    final stored = await _enforcer.tampers(sinceMs);
    if (_memory.isEmpty) return stored.writeToBuffer();
    final seen = <String>{};
    final records = <TamperRecord>[];
    void add(TamperRecord record) {
      if (record.atUnixMs.toInt() < sinceMs) return;
      if (record.id.isNotEmpty && !seen.add(record.id)) return;
      records.add(record);
    }

    for (final record in stored.records) {
      add(record);
    }
    for (final record in _memory) {
      add(record);
    }
    records.sort((a, b) => b.atUnixMs.compareTo(a.atUnixMs));
    return TamperLog(records: records).writeToBuffer();
  }

  @override
  Future<HealthSnapshot> snapshot() async {
    Uint8List status;
    Uint8List log;
    try {
      status = await screenStatus();
    } catch (_) {
      status = ScreenWatchStatus(
        watchDown: true,
        reason: 'No report',
      ).writeToBuffer();
    }
    try {
      log = await tampers(0);
    } catch (_) {
      log = Uint8List(0);
    }
    return healthSnapshot(
      status: status,
      log: log,
      accessibility: _accessibility,
      extensions: _extensions,
      clock: _clock,
    );
  }

  void _keepTamper(Uint8List bytes) {
    final TamperRecord record;
    try {
      record = TamperRecord.fromBuffer(bytes);
    } catch (_) {
      return;
    }
    if (record.id.isEmpty &&
        record.detail.isEmpty &&
        record.appId.isEmpty &&
        record.atUnixMs.toInt() == 0 &&
        record.kind == TamperKind.TAMPER_KIND_UNSPECIFIED) {
      return;
    }
    _memory.removeWhere((row) => row.id.isNotEmpty && row.id == record.id);
    _memory.add(record);
    if (_memory.length > 50) {
      _memory.removeRange(0, _memory.length - 50);
    }
  }

  void _keepSensor(Uint8List bytes) {
    final SensorOutage outage;
    try {
      outage = SensorOutage.fromBuffer(bytes);
    } catch (_) {
      return;
    }
    final bit = SensorBit(
      up: false,
      subject: outage.subject,
      sinceUnixMs: outage.sinceUnixMs.toInt(),
    );
    if (outage.sensor == Sensor.SENSOR_ACCESSIBILITY) {
      _accessibility = bit;
    } else if (outage.sensor == Sensor.SENSOR_BROWSER_EXTENSION) {
      _extensions = bit;
    } else if (outage.sensor == Sensor.SENSOR_CLOCK) {
      _clock = bit;
    }
  }
}

HealthSnapshot healthSnapshot({
  required Uint8List status,
  required Uint8List log,
  required SensorBit accessibility,
  required SensorBit extensions,
  required SensorBit clock,
}) {
  final watch = ScreenWatchStatus.fromBuffer(status);
  final records = TamperLog.fromBuffer(log).records;
  return HealthSnapshot(
    watchDown: watch.watchDown,
    watchSinceUnixMs: watch.sinceUnixMs.toInt(),
    weightFile: watch.weightFile,
    watchReason: watch.reason,
    accessibility: accessibility,
    extensions: extensions,
    clock: clock,
    tampers: tamperFacts(records),
  );
}

List<TamperFact> tamperFacts(Iterable<TamperRecord> records) {
  final facts = [for (final record in records) tamperFact(record)];
  facts.sort((a, b) => b.atUnixMs.compareTo(a.atUnixMs));
  return facts;
}

TamperFact tamperFact(TamperRecord record) {
  final label = _kindLabel(record.kind);
  final detail = record.detail.trim();
  return TamperFact(
    what: detail.isEmpty ? label : '$label. $detail',
    rule: 'No rule recorded',
    atUnixMs: record.atUnixMs.toInt(),
  );
}

String _kindLabel(TamperKind kind) {
  if (kind == TamperKind.TAMPER_KIND_SETTINGS_SURFACE) {
    return 'Settings changed';
  }
  if (kind == TamperKind.TAMPER_KIND_ACCESSIBILITY_DISABLED) {
    return 'Accessibility turned off';
  }
  if (kind == TamperKind.TAMPER_KIND_FORCE_STOP) return 'Force stop';
  if (kind == TamperKind.TAMPER_KIND_UNINSTALL_ATTEMPT) {
    return 'Uninstall attempt';
  }
  if (kind == TamperKind.TAMPER_KIND_DEVICE_ADMIN) {
    return 'Device admin changed';
  }
  if (kind == TamperKind.TAMPER_KIND_VPN_CHANGE) return 'VPN changed';
  if (kind == TamperKind.TAMPER_KIND_PRIVATE_DNS_CHANGE) {
    return 'Private DNS changed';
  }
  if (kind == TamperKind.TAMPER_KIND_CLOCK_CHANGE) return 'Clock changed';
  if (kind == TamperKind.TAMPER_KIND_BROWSER_EXTENSION_MISSING) {
    return 'Browser extension missing';
  }
  if (kind == TamperKind.TAMPER_KIND_DAEMON_STOP_ATTEMPT) {
    return 'Daemon stop attempt';
  }
  if (kind == TamperKind.TAMPER_KIND_SOURCE_ROOT_CHANGE) {
    return 'Source root changed';
  }
  if (kind == TamperKind.TAMPER_KIND_APP_OVERWRITE) {
    return 'App overwrite attempt';
  }
  return 'Tamper';
}
