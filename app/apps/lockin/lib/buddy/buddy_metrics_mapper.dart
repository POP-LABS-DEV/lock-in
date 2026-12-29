import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy_feed_mapper.dart';
import 'ledger.dart';

const _healthExt = 'lock-in.extension.health_connect';
const _wearableExt = 'lock-in.extension.wearable';
const _contextExt = 'lockin.builtin.context';
const _calendarExt = 'lock-in.extension.calendar';
const _drivingExt = 'lock-in.extension.driving';
const _lychnikonExt = 'lock-in.extension.chrisalexanderpop.lychnikon';

const _excludedSignals = <String>{
  'sample_age_s',
  'network_connected',
  'unknown_wifi',
  'network_offline',
  'bluetooth_connected',
};

/// Builds a buddy-safe intraday [MetricsSnapshot] from live on-device signals
/// and bundle metadata (friendly place names & extension labels).
MetricsSnapshot buildBuddyMetricsSnapshot({
  required List<SignalValue> signals,
  required PolicyBundle bundle,
  required int nowMs,
}) {
  final kept = <SignalValue>[];
  for (final sig in signals) {
    if (sig.extensionId.isEmpty || sig.signalId.isEmpty) continue;
    if (_excludedSignals.contains(sig.signalId)) continue;
    if (sig.extensionId == _lychnikonExt &&
        sig.signalId.endsWith('_days_since_miss')) {
      continue;
    }
    kept.add(sig.deepCopy());
  }

  final placeNames = <String, String>{};
  if (bundle.hasContext()) {
    for (final p in bundle.context.places) {
      if (p.id.isEmpty) continue;
      final label = p.name.trim();
      placeNames[p.id] = label.isNotEmpty ? label : p.id;
    }
  }
  final extNames = <String, String>{};
  for (final ext in bundle.extensions) {
    if (!ext.hasManifest() || ext.manifest.id.isEmpty) continue;
    final label = ext.manifest.displayName.trim();
    extNames[ext.manifest.id] = label.isNotEmpty ? label : ext.manifest.id;
  }

  return MetricsSnapshot(
    capturedAtUnixMs: Int64(nowMs),
    signals: kept,
    placeNames: placeNames.entries,
    extensionNames: extNames.entries,
  );
}

/// Projects a partner's received intraday [MetricsSnapshot] history into UI view models.
BuddyMetricsOverviewView? mapBuddyMetrics(BuddyPartnerState partner) {
  if (partner.deviceMetrics.isEmpty && partner.metricsHistory.isEmpty) {
    return null;
  }

  final latestSignals = <String, SignalValue>{};
  final placeNames = <String, String>{};
  final extNames = <String, String>{};
  var latestAtMs = 0;

  final entries = partner.deviceMetrics.values.isNotEmpty
      ? partner.deviceMetrics.values
      : [if (partner.metricsHistory.isNotEmpty) partner.metricsHistory.first];
  for (final entry in entries) {
    if (entry.atUnixMs > latestAtMs) latestAtMs = entry.atUnixMs;
    final snap = entry.snapshot;
    placeNames.addAll(snap.placeNames);
    extNames.addAll(snap.extensionNames);
    for (final sig in snap.signals) {
      final k = '${sig.extensionId}\u0000${sig.signalId}\u0000${sig.key}';
      final prev = latestSignals[k];
      if (prev == null || sig.observedAtUnixMs >= prev.observedAtUnixMs) {
        latestSignals[k] = sig;
      }
    }
  }
  final merged = latestSignals.values.toList();
  if (merged.isEmpty && partner.metricsHistory.isEmpty) return null;

  final highlights = _buildHighlights(merged, placeNames);
  final groups = _buildGroups(merged, placeNames, extNames);
  final timeline = <BuddyMetricCheckInView>[];
  for (final entry in partner.metricsHistory.take(24)) {
    final summary = summarizeMetricsSnapshot(entry.snapshot);
    if (summary.isEmpty) continue;
    timeline.add(
      BuddyMetricCheckInView(
        timeLabel: formatBuddyRelativeOrClock(entry.atUnixMs),
        summary: summary,
        deviceName: entry.deviceName,
      ),
    );
  }

  return BuddyMetricsOverviewView(
    highlights: highlights,
    groups: groups,
    timeline: timeline,
    updatedLabel: formatBuddyRelativeOrClock(latestAtMs),
  );
}

/// Concise single-line summary of a single intraday [MetricsSnapshot] check-in.
String summarizeMetricsSnapshot(MetricsSnapshot snapshot) {
  final parts = <String>[];
  final sigs = snapshot.signals;

  final daysSince = _intSig(sigs, _healthExt, 'days_since_workout');
  if (daysSince != null) {
    parts.add(
      daysSince == 0
          ? 'Worked out today'
          : daysSince < 0
          ? 'No workout in 30d'
          : '${daysSince}d since workout',
    );
  }
  final activeKcal = _intSig(sigs, _healthExt, 'active_kcal_1d');
  if (activeKcal != null && activeKcal > 0) {
    parts.add('${_comma(activeKcal)} active kcal');
  }
  final nutritionKcal = _intSig(sigs, _healthExt, 'nutrition_kcal_1d');
  if (nutritionKcal != null && nutritionKcal > 0) {
    parts.add('${_comma(nutritionKcal)} kcal eaten');
  }

  for (final sig in sigs) {
    if (sig.extensionId != _contextExt ||
        sig.signalId != 'place_dwell_minutes_today' ||
        !sig.value.hasIntValue()) {
      continue;
    }
    final mins = sig.value.intValue.toInt();
    final inside =
        _boolSig(sigs, _contextExt, 'inside_place', key: sig.key) ?? false;
    if (mins <= 0 && !inside) continue;
    final place = snapshot.placeNames[sig.key] ?? sig.key;
    parts.add(inside ? 'At $place (${_mins(mins)})' : '$place ${_mins(mins)}');
    if (parts.length >= 4) break;
  }

  final hrMax = _intSig(sigs, _wearableExt, 'hr_max_60m');
  final hrNow = _intSig(sigs, _wearableExt, 'hr_bpm');
  if (hrMax != null && hrMax > 0) {
    parts.add('$hrMax bpm peak');
  } else if (hrNow != null && hrNow > 0) {
    parts.add('$hrNow bpm');
  }

  final unlogged = _intSig(sigs, _calendarExt, 'unlogged_minutes_today');
  if (unlogged != null && parts.length < 4) {
    parts.add(
      unlogged == 0 ? 'Calendar logged' : '${_mins(unlogged)} unlogged',
    );
  }

  if (parts.isEmpty && sigs.isNotEmpty) {
    return '${sigs.length} live ${sigs.length == 1 ? 'metric' : 'metrics'}';
  }
  return parts.take(4).join(' · ');
}

List<BuddyMetricItemView> _buildHighlights(
  List<SignalValue> sigs,
  Map<String, String> placeNames,
) {
  final out = <BuddyMetricItemView>[];

  final daysSince = _intSig(sigs, _healthExt, 'days_since_workout');
  final workouts7d = _intSig(sigs, _healthExt, 'workouts_7d');
  if (daysSince != null) {
    out.add(
      BuddyMetricItemView(
        label: 'Workout',
        value: _workoutRecency(daysSince),
        detail: workouts7d != null ? '$workouts7d in 7d' : '',
        icon: Icons.fitness_center_rounded,
        tone: daysSince == 0
            ? LockinTone.ok
            : daysSince < 0 || daysSince >= 3
            ? LockinTone.danger
            : LockinTone.info,
      ),
    );
  } else if (workouts7d != null) {
    out.add(
      BuddyMetricItemView(
        label: 'Workouts',
        value: '$workouts7d / 7d',
        icon: Icons.fitness_center_rounded,
        tone: workouts7d > 0 ? LockinTone.ok : LockinTone.neutral,
      ),
    );
  }

  final activeKcal = _intSig(sigs, _healthExt, 'active_kcal_1d');
  final nutritionKcal = _intSig(sigs, _healthExt, 'nutrition_kcal_1d');
  if (activeKcal != null) {
    out.add(
      BuddyMetricItemView(
        label: 'Active',
        value: '${_comma(activeKcal)} kcal',
        detail: nutritionKcal != null && nutritionKcal > 0
            ? '${_comma(nutritionKcal)} eaten'
            : '',
        icon: Icons.local_fire_department_outlined,
        tone: activeKcal > 0 ? LockinTone.accent : LockinTone.neutral,
      ),
    );
  } else if (nutritionKcal != null) {
    out.add(
      BuddyMetricItemView(
        label: 'Nutrition',
        value: '${_comma(nutritionKcal)} kcal',
        icon: Icons.restaurant_outlined,
        tone: LockinTone.info,
      ),
    );
  }

  final placeTop = _topPlaceHighlight(sigs, placeNames);
  if (placeTop != null) out.add(placeTop);

  final hrMax = _intSig(sigs, _wearableExt, 'hr_max_60m');
  final hrNow = _intSig(sigs, _wearableExt, 'hr_bpm');
  if (hrNow != null || hrMax != null) {
    out.add(
      BuddyMetricItemView(
        label: 'Heart Rate',
        value: hrNow != null ? '$hrNow bpm' : '$hrMax bpm',
        detail: hrMax != null ? '$hrMax peak (1h)' : '',
        icon: Icons.monitor_heart_outlined,
        tone: LockinTone.info,
      ),
    );
  }

  final unlogged = _intSig(sigs, _calendarExt, 'unlogged_minutes_today');
  if (unlogged != null && out.length < 4) {
    out.add(
      BuddyMetricItemView(
        label: 'Calendar',
        value: unlogged == 0 ? 'Logged' : '${_mins(unlogged)} open',
        icon: Icons.calendar_today_outlined,
        tone: unlogged == 0 ? LockinTone.ok : LockinTone.neutral,
      ),
    );
  }

  return out.take(4).toList();
}

BuddyMetricItemView? _topPlaceHighlight(
  List<SignalValue> sigs,
  Map<String, String> placeNames,
) {
  String? bestKey;
  var bestMins = -1;
  var bestInside = false;
  for (final sig in sigs) {
    if (sig.extensionId != _contextExt) continue;
    if (sig.signalId == 'place_dwell_minutes_today' &&
        sig.value.hasIntValue()) {
      final mins = sig.value.intValue.toInt();
      final inside =
          _boolSig(sigs, _contextExt, 'inside_place', key: sig.key) ?? false;
      if (inside && !bestInside || (inside == bestInside && mins > bestMins)) {
        bestKey = sig.key;
        bestMins = mins;
        bestInside = inside;
      }
    } else if (sig.signalId == 'inside_place' &&
        sig.value.hasBoolValue() &&
        sig.value.boolValue &&
        bestKey == null) {
      bestKey = sig.key;
      bestMins = 0;
      bestInside = true;
    }
  }
  if (bestKey == null || (!bestInside && bestMins <= 0)) return null;
  final name = placeNames[bestKey] ?? bestKey;
  return BuddyMetricItemView(
    label: name,
    value: bestMins > 0 ? _mins(bestMins) : 'Here now',
    detail: bestInside ? 'Here now' : 'Today',
    icon: Icons.place_outlined,
    tone: bestInside ? LockinTone.ok : LockinTone.accent,
  );
}

List<BuddyMetricGroupView> _buildGroups(
  List<SignalValue> sigs,
  Map<String, String> placeNames,
  Map<String, String> extNames,
) {
  final groups = <BuddyMetricGroupView>[];

  // 1. Gym & Fitness (Health Connect)
  final fitness = <BuddyMetricItemView>[];
  final daysSince = _intSig(sigs, _healthExt, 'days_since_workout');
  if (daysSince != null) {
    fitness.add(
      BuddyMetricItemView(
        label: 'Last Workout',
        value: _workoutRecency(daysSince),
        icon: Icons.fitness_center_rounded,
        tone: daysSince == 0 ? LockinTone.ok : LockinTone.info,
      ),
    );
  }
  for (final w in const [7, 14, 30]) {
    final c = _intSig(sigs, _healthExt, 'workouts_${w}d');
    if (c != null) {
      fitness.add(
        BuddyMetricItemView(
          label: 'Workouts ($w days)',
          value: '$c ${c == 1 ? 'session' : 'sessions'}',
          icon: Icons.directions_run_rounded,
          tone: c > 0 ? LockinTone.ok : LockinTone.neutral,
        ),
      );
    }
  }
  final active1d = _intSig(sigs, _healthExt, 'active_kcal_1d');
  if (active1d != null) {
    final active7d = _intSig(sigs, _healthExt, 'active_kcal_7d');
    fitness.add(
      BuddyMetricItemView(
        label: 'Active Calories Today',
        value: '${_comma(active1d)} kcal',
        detail: active7d != null ? '7-day total: ${_comma(active7d)} kcal' : '',
        icon: Icons.local_fire_department_outlined,
        tone: LockinTone.accent,
      ),
    );
  }
  final total1d = _intSig(sigs, _healthExt, 'total_kcal_1d');
  if (total1d != null) {
    fitness.add(
      BuddyMetricItemView(
        label: 'Total Burn Today',
        value: '${_comma(total1d)} kcal',
        icon: Icons.bolt_outlined,
        tone: LockinTone.info,
      ),
    );
  }
  final nutrition1d = _intSig(sigs, _healthExt, 'nutrition_kcal_1d');
  if (nutrition1d != null) {
    final nutrition7d = _intSig(sigs, _healthExt, 'nutrition_kcal_7d');
    fitness.add(
      BuddyMetricItemView(
        label: 'Nutrition Today',
        value: '${_comma(nutrition1d)} kcal',
        detail: nutrition7d != null
            ? '7-day total: ${_comma(nutrition7d)} kcal'
            : '',
        icon: Icons.restaurant_outlined,
        tone: LockinTone.info,
      ),
    );
  }
  if (fitness.isNotEmpty) {
    groups.add(BuddyMetricGroupView(title: 'Gym & Fitness', items: fitness));
  }

  // 2. Saved Places Today (Gym, Work, Home, etc.)
  final placeKeys = <String>{
    for (final s in sigs)
      if (s.extensionId == _contextExt &&
          (s.signalId == 'inside_place' ||
              s.signalId == 'place_dwell_minutes_today') &&
          s.key.isNotEmpty)
        s.key,
  }.toList()..sort();
  if (placeKeys.isNotEmpty) {
    final placeItems = <BuddyMetricItemView>[];
    for (final key in placeKeys) {
      final inside =
          _boolSig(sigs, _contextExt, 'inside_place', key: key) ?? false;
      final mins = _intSig(
        sigs,
        _contextExt,
        'place_dwell_minutes_today',
        key: key,
      );
      final name = placeNames[key] ?? key;
      placeItems.add(
        BuddyMetricItemView(
          label: name,
          value: mins != null ? _mins(mins) : (inside ? 'Here now' : 'Away'),
          detail: inside ? 'Currently here' : 'Dwell time today',
          icon: Icons.place_outlined,
          tone: inside ? LockinTone.ok : LockinTone.neutral,
        ),
      );
    }
    groups.add(BuddyMetricGroupView(title: 'Places Today', items: placeItems));
  }

  // 3. Wearable / Heart Rate
  final hrItems = <BuddyMetricItemView>[];
  final hrNow = _intSig(sigs, _wearableExt, 'hr_bpm');
  if (hrNow != null) {
    hrItems.add(
      BuddyMetricItemView(
        label: 'Current Heart Rate',
        value: '$hrNow bpm',
        icon: Icons.monitor_heart_outlined,
        tone: LockinTone.info,
      ),
    );
  }
  final hr15 = _intSig(sigs, _wearableExt, 'hr_max_15m');
  if (hr15 != null && hr15 > 0) {
    hrItems.add(
      BuddyMetricItemView(
        label: '15-Minute Peak',
        value: '$hr15 bpm',
        icon: Icons.show_chart_rounded,
        tone: LockinTone.accent,
      ),
    );
  }
  final hr60 = _intSig(sigs, _wearableExt, 'hr_max_60m');
  if (hr60 != null && hr60 > 0) {
    hrItems.add(
      BuddyMetricItemView(
        label: '60-Minute Peak',
        value: '$hr60 bpm',
        icon: Icons.trending_up_rounded,
        tone: LockinTone.accent,
      ),
    );
  }
  final linked = _boolSig(sigs, _wearableExt, 'watch_linked');
  if (linked != null) {
    hrItems.add(
      BuddyMetricItemView(
        label: 'Watch Link',
        value: linked ? 'Connected' : 'Disconnected',
        icon: Icons.watch_outlined,
        tone: linked ? LockinTone.ok : LockinTone.neutral,
      ),
    );
  }
  if (hrItems.isNotEmpty) {
    groups.add(
      BuddyMetricGroupView(title: 'Heart Rate & Watch', items: hrItems),
    );
  }

  // 4. Calendar Logging
  final calItems = <BuddyMetricItemView>[];
  final unlogged = _intSig(sigs, _calendarExt, 'unlogged_minutes_today');
  if (unlogged != null) {
    calItems.add(
      BuddyMetricItemView(
        label: 'Unlogged Time Today',
        value: unlogged == 0 ? 'None' : _mins(unlogged),
        icon: Icons.calendar_today_outlined,
        tone: unlogged == 0 ? LockinTone.ok : LockinTone.info,
      ),
    );
  }
  final largestGap = _intSig(sigs, _calendarExt, 'largest_gap_minutes');
  if (largestGap != null) {
    calItems.add(
      BuddyMetricItemView(
        label: 'Largest Gap',
        value: largestGap == 0 ? 'None' : _mins(largestGap),
        icon: Icons.hourglass_empty_rounded,
        tone: LockinTone.neutral,
      ),
    );
  }
  final sinceEntry = _intSig(sigs, _calendarExt, 'minutes_since_last_entry');
  if (sinceEntry != null && sinceEntry >= 0) {
    calItems.add(
      BuddyMetricItemView(
        label: 'Since Last Entry',
        value: _mins(sinceEntry),
        icon: Icons.history_rounded,
        tone: LockinTone.neutral,
      ),
    );
  }
  if (calItems.isNotEmpty) {
    groups.add(
      BuddyMetricGroupView(title: 'Calendar Logging', items: calItems),
    );
  }

  // 5. Driving
  final driveItems = <BuddyMetricItemView>[];
  final trip = _boolSig(sigs, _drivingExt, 'trip_active');
  final speed = _intSig(sigs, _drivingExt, 'speed_kmh');
  if (trip != null) {
    driveItems.add(
      BuddyMetricItemView(
        label: 'Driving Trip',
        value: trip ? 'In progress' : 'Parked',
        detail: speed != null && trip ? '$speed km/h' : '',
        icon: Icons.directions_car_outlined,
        tone: trip ? LockinTone.info : LockinTone.neutral,
      ),
    );
  }
  final overLimit = _intSig(sigs, _drivingExt, 'over_limit_for_s');
  if (overLimit != null && overLimit > 0) {
    driveItems.add(
      BuddyMetricItemView(
        label: 'Over Road Limit',
        value: '${overLimit}s',
        icon: Icons.speed_rounded,
        tone: LockinTone.danger,
      ),
    );
  }
  if (driveItems.isNotEmpty) {
    groups.add(BuddyMetricGroupView(title: 'Driving', items: driveItems));
  }

  // 6. Daily Routines (binary completion only, never scored)
  const routines = [
    ('morning', 'Morning Prayers'),
    ('readings', 'Daily Readings'),
    ('evening', 'Evening Prayers'),
    ('weekday_prayers', 'Weekday Prayers'),
    ('evening_plains', 'Evening Plains'),
  ];
  final routineItems = <BuddyMetricItemView>[];
  for (final (id, label) in routines) {
    final enabled = _boolSig(sigs, _lychnikonExt, '${id}_enabled');
    final done = _boolSig(sigs, _lychnikonExt, '${id}_done');
    if (enabled == true && done != null) {
      routineItems.add(
        BuddyMetricItemView(
          label: label,
          value: done ? 'Done' : 'Open',
          icon: done
              ? Icons.check_circle_outline_rounded
              : Icons.radio_button_unchecked_rounded,
          tone: done ? LockinTone.ok : LockinTone.neutral,
        ),
      );
    }
  }
  if (routineItems.isNotEmpty) {
    groups.add(
      BuddyMetricGroupView(title: 'Daily Routines', items: routineItems),
    );
  }

  // 7. Any other custom extension signals
  const knownExts = {
    _healthExt,
    _wearableExt,
    _contextExt,
    _calendarExt,
    _drivingExt,
    _lychnikonExt,
  };
  final byExt = <String, List<SignalValue>>{};
  for (final sig in sigs) {
    if (knownExts.contains(sig.extensionId)) continue;
    (byExt[sig.extensionId] ??= []).add(sig);
  }
  for (final entry in byExt.entries) {
    final title = extNames[entry.key] ?? _titleCase(entry.key.split('.').last);
    final items = [
      for (final sig in entry.value)
        BuddyMetricItemView(
          label: sig.key.isNotEmpty
              ? '${_titleCase(sig.signalId)} (${sig.key})'
              : _titleCase(sig.signalId),
          value: _formatValue(sig.value),
          icon: Icons.sensors_rounded,
          tone: LockinTone.info,
        ),
    ];
    if (items.isNotEmpty) {
      groups.add(BuddyMetricGroupView(title: title, items: items));
    }
  }

  return groups;
}

int? _intSig(List<SignalValue> sigs, String ext, String id, {String key = ''}) {
  for (final s in sigs) {
    if (s.extensionId == ext && s.signalId == id && s.key == key) {
      if (s.value.hasIntValue()) return s.value.intValue.toInt();
      if (s.value.hasDoubleValue()) return s.value.doubleValue.round();
    }
  }
  return null;
}

bool? _boolSig(
  List<SignalValue> sigs,
  String ext,
  String id, {
  String key = '',
}) {
  for (final s in sigs) {
    if (s.extensionId == ext &&
        s.signalId == id &&
        s.key == key &&
        s.value.hasBoolValue()) {
      return s.value.boolValue;
    }
  }
  return null;
}

String _workoutRecency(int days) {
  if (days < 0) return 'None in 30d';
  if (days == 0) return 'Today';
  if (days == 1) return 'Yesterday';
  return '${days}d ago';
}

String _mins(int minutes) {
  if (minutes < 60) return '${minutes}m';
  final h = minutes ~/ 60;
  final m = minutes % 60;
  return m == 0 ? '${h}h' : '${h}h ${m}m';
}

String _comma(int value) {
  final s = value.toString();
  final buf = StringBuffer();
  for (var i = 0; i < s.length; i++) {
    if (i > 0 && (s.length - i) % 3 == 0) buf.write(',');
    buf.write(s[i]);
  }
  return buf.toString();
}

String _titleCase(String raw) {
  return raw
      .split(RegExp(r'[_\-]+'))
      .where((p) => p.isNotEmpty)
      .map((p) => '${p[0].toUpperCase()}${p.substring(1)}')
      .join(' ');
}

String _formatValue(Value v) {
  return switch (v.whichKind()) {
    Value_Kind.boolValue => v.boolValue ? 'Yes' : 'No',
    Value_Kind.intValue => _comma(v.intValue.toInt()),
    Value_Kind.doubleValue => v.doubleValue.toStringAsFixed(1),
    Value_Kind.stringValue => v.stringValue,
    _ => '—',
  };
}
