import 'dart:math' as math;

import 'package:flutter/material.dart' hide Flow;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/policy_repo.dart';
import 'replay_request.dart';

const _shortDays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

SimulateImpactData? _screenWatchImpact(Flow flow) {
  if (!flow.screenWatch &&
      !flow.selects.any(
        (s) => s.extensionId == 'lockin.builtin.detect' && s.kind == 'category',
      )) {
    return null;
  }
  return SimulateImpactData.unavailable(
    ruleTitle: flow.title.isEmpty ? 'Draft Rule' : flow.title,
    reason:
        'Screen Check impact can’t be estimated from past app usage. '
        'The usage history does not contain screenshots or model scores.',
  );
}

/// Runs the real Rust `lockin_policy::simulate` engine over the past 7 days via
/// `policyRepo.previewNow(...)`, honoring nested `ALL`/`ANY`/`NOT`, Cooldown,
/// Quotas, Schedules, Signals, and `PunishmentBranch`es. Falls back cleanly to
/// [computeSimulateImpact] when running in pure widget tests without native FFI.
Future<SimulateImpactData> computeSimulateImpactViaReplay({
  required PolicyRepo policyRepo,
  required PolicyBundle bundle,
  required Flow flow,
  required ActivityLog log,
  String replaceFlowId = '',
  bool requireReplay = false,
  DateTime? now,
}) async {
  final unavailable = _screenWatchImpact(flow);
  if (unavailable != null) return unavailable;
  final settings = bundle.hasSettings() ? bundle.settings : LockinSettings();
  if (log.samples.isEmpty) {
    if (requireReplay) {
      return _replayUnavailable(flow, 'There is no usage history to replay.');
    }
    return computeSimulateImpact(
      flow: flow,
      log: log,
      settings: settings,
      now: now,
    );
  }
  try {
    final clock = now ?? DateTime.now();
    final today = DateTime(clock.year, clock.month, clock.day);
    final windowStart = today.subtract(const Duration(days: 6));
    final bundleBytes = bundle.writeToBuffer();

    final actualDayMs = List<int>.filled(7, 0);
    final projectedDayMs = List<int>.filled(7, 0);
    final dayTriggers = List<int>.filled(7, 0);
    final actualHourMs = List<int>.filled(24, 0);
    final projectedHourMs = List<int>.filled(24, 0);
    final appActual = <String, int>{};
    final appProjected = <String, int>{};
    var anyRustTransitions = false;
    var alarmsRung = 0;
    var blocksTriggered = 0;

    final samplesByDay = List.generate(7, (_) => <UsageSample>[]);
    for (final s in log.samples) {
      final startMs = s.startUnixMs.toInt();
      final fgMs = s.foregroundMs.toInt();
      if (startMs <= 0 || fgMs <= 0) continue;
      final dt = DateTime.fromMillisecondsSinceEpoch(startMs);
      final dayIdx = DateTime(
        dt.year,
        dt.month,
        dt.day,
      ).difference(windowStart).inDays;
      if (dayIdx < 0 || dayIdx >= 7) continue;
      samplesByDay[dayIdx].add(s);
      actualDayMs[dayIdx] += fgMs;
      actualHourMs[dt.hour.clamp(0, 23)] += fgMs;
      if (s.appId.isNotEmpty) {
        appActual[s.appId] = (appActual[s.appId] ?? 0) + fgMs;
        appProjected[s.appId] = (appProjected[s.appId] ?? 0) + fgMs;
      }
    }

    for (var dayIdx = 0; dayIdx < 7; dayIdx++) {
      projectedDayMs[dayIdx] = actualDayMs[dayIdx];
      final daySamples = samplesByDay[dayIdx];
      if (daySamples.isEmpty) continue;
      final day = windowStart.add(Duration(days: dayIdx));
      final req = dayReplayRequest(
        flow: flow,
        bundle: bundle,
        log: log,
        day: day,
        requestId: 'sim-v2-d$dayIdx',
        draftEpoch: 1,
        replaceFlowId: replaceFlowId,
      );
      if (req.events.isEmpty && req.hypotheticalUse.isEmpty) continue;
      final resBytes = await policyRepo.previewNow(
        bundleBytes,
        req.writeToBuffer(),
      );
      if (resBytes.isEmpty) {
        if (requireReplay) return _replayUnavailable(flow);
        continue;
      }
      final res = SimulationResult.fromBuffer(resBytes);
      if (requireReplay &&
          (res.incomplete ||
              res.usageUnknown.any((item) => item.flowId == flow.id))) {
        return _replayUnavailable(flow);
      }
      if (res.incomplete || res.transitions.isEmpty) continue;
      anyRustTransitions = true;

      // Track timestamps when our candidate flow emitted blocking/alarm effects.
      final blockedAt = <int>[];
      for (final tr in res.transitions) {
        for (final eff in tr.effects) {
          if (eff.flowId != flow.id) continue;
          dayTriggers[dayIdx] += 1;
          if (eff.hasStep() && eff.step.hasAlarm()) {
            alarmsRung += 1;
          } else {
            blocksTriggered += 1;
            blockedAt.add(eff.atUnixMs.toInt());
          }
        }
      }

      if (blockedAt.isEmpty) continue;
      blockedAt.sort();
      // Deduct foreground time of samples overlapping a candidate block effect.
      var savedDay = 0;
      for (final s in daySamples) {
        final sStart = s.startUnixMs.toInt();
        final sFg = s.foregroundMs.toInt();
        final sEnd = sStart + sFg;
        int? firstHit;
        for (final t in blockedAt) {
          if (t >= sStart && t <= sEnd) {
            firstHit = t;
            break;
          }
        }
        if (firstHit == null) continue;
        final cutMs = (sEnd - firstHit).clamp(0, sFg);
        savedDay += cutMs;
        final hour = DateTime.fromMillisecondsSinceEpoch(sStart).hour
            .clamp(0, 23);
        projectedHourMs[hour] = math.max(0, projectedHourMs[hour] - cutMs);
        if (s.appId.isNotEmpty) {
          appProjected[s.appId] = math.max(
            0,
            (appProjected[s.appId] ?? 0) - cutMs,
          );
        }
      }
      projectedDayMs[dayIdx] = math.max(0, actualDayMs[dayIdx] - savedDay);
    }

    if (!anyRustTransitions) {
      if (requireReplay) return _replayUnavailable(flow);
      return computeSimulateImpact(
        flow: flow,
        log: log,
        settings: settings,
        now: now,
      );
    }

    // Recompute hourly projected from actual - saved if needed.
    for (var h = 0; h < 24; h++) {
      if (projectedHourMs[h] == 0 && actualHourMs[h] > 0) {
        projectedHourMs[h] = actualHourMs[h];
      }
    }

    final actualTotal = actualDayMs.fold<int>(0, (a, b) => a + b);
    final projectedTotal = projectedDayMs.fold<int>(0, (a, b) => a + b);
    final window = _scheduleWindow(flow);

    final dailyBars = <DailyDiffBarDatum>[
      for (var i = 0; i < 7; i++)
        DailyDiffBarDatum(
          label:
              _shortDays[(windowStart.add(Duration(days: i)).weekday - 1) % 7],
          actualMs: actualDayMs[i],
          projectedMs: projectedDayMs[i],
          triggers: dayTriggers[i],
          isHighlighted: i == 6,
        ),
    ];

    final hourlyPoints = <HourlyDiffDatum>[
      for (var h = 0; h < 24; h++)
        HourlyDiffDatum(
          hour: h,
          actualMinutes: actualHourMs[h] / 60000.0 / 7.0,
          projectedMinutes: projectedHourMs[h] / 60000.0 / 7.0,
          inRuleWindow:
              window != null && _inWindow(h * 60 + 30, window.$1, window.$2),
        ),
    ];

    final shifts = <AppShiftDatum>[];
    for (final entry in appActual.entries) {
      final proj = appProjected[entry.key] ?? entry.value;
      if (entry.value > proj) {
        shifts.add(
          AppShiftDatum(
            label: _prettyAppName(entry.key),
            actualMs: entry.value,
            projectedMs: proj,
            icon: Icons.apps_rounded,
          ),
        );
      }
    }
    shifts.sort((a, b) => b.savedMs.compareTo(a.savedMs));

    return SimulateImpactData(
      ruleTitle: flow.title.isEmpty ? 'Draft Rule' : flow.title,
      actualTotalMs: actualTotal,
      projectedTotalMs: projectedTotal,
      newDailyAvgMs: projectedTotal ~/ 7,
      blocksTriggered: blocksTriggered,
      alarmsRung: alarmsRung,
      rhythmBadge: actualTotal > projectedTotal
          ? 'Impact −${(((actualTotal - projectedTotal) / actualTotal) * 100).round()}%'
          : null,
      dailyBars: dailyBars,
      hourlyPoints: hourlyPoints,
      appShifts: shifts.take(4).toList(),
    );
  } catch (_) {
    if (requireReplay) return _replayUnavailable(flow);
    return computeSimulateImpact(
      flow: flow,
      log: log,
      settings: settings,
      now: now,
    );
  }
}

SimulateImpactData _replayUnavailable(
  Flow flow, [
  String reason = 'Lock-In could not replay this draft against your usage.',
]) => SimulateImpactData.unavailable(
  ruleTitle: flow.title.isEmpty ? 'Draft Rule' : flow.title,
  reason: reason,
);

/// Replays a proposed [Flow] against the past 7 days of real [ActivityLog]
/// usage samples to produce a Review-style before/after [SimulateImpactData].
SimulateImpactData computeSimulateImpact({
  required Flow flow,
  required ActivityLog log,
  required LockinSettings settings,
  DateTime? now,
}) {
  final unavailable = _screenWatchImpact(flow);
  if (unavailable != null) return unavailable;
  final clock = now ?? DateTime.now();
  final today = DateTime(clock.year, clock.month, clock.day);
  final windowStart = today.subtract(const Duration(days: 6));

  final targetKeys = _affectedTargetKeys(flow);
  final dailyLimitMs = _dailyLimitMinutes(flow) * 60000;
  final window = _scheduleWindow(flow);
  final isAlarm = _flowHasAlarm(flow);

  final actualDayMs = List<int>.filled(7, 0);
  final projectedDayMs = List<int>.filled(7, 0);
  final dayTriggers = List<int>.filled(7, 0);
  final actualHourMs = List<int>.filled(24, 0);
  final projectedHourMs = List<int>.filled(24, 0);
  final appActual = <String, int>{};
  final appProjected = <String, int>{};
  final targetUsedPerDay = List<int>.filled(7, 0);

  for (final sample in log.samples) {
    final startMs = sample.startUnixMs.toInt();
    final fgMs = sample.foregroundMs.toInt();
    if (startMs <= 0 || fgMs <= 0) continue;
    final dt = DateTime.fromMillisecondsSinceEpoch(startMs);
    final dayDate = DateTime(dt.year, dt.month, dt.day);
    final dayIdx = dayDate.difference(windowStart).inDays;
    if (dayIdx < 0 || dayIdx >= 7) continue;

    final hour = dt.hour.clamp(0, 23);
    final minuteOfDay = hour * 60 + dt.minute;
    final pkg = sample.appId;

    actualDayMs[dayIdx] += fgMs;
    actualHourMs[hour] += fgMs;

    final matchesTarget =
        targetKeys.isEmpty ||
        targetKeys.any(
          (k) => pkg.toLowerCase().contains(k) || k.contains(pkg.toLowerCase()),
        );
    var keptMs = fgMs;
    if (matchesTarget) {
      if (window != null && _inWindow(minuteOfDay, window.$1, window.$2)) {
        keptMs = 0;
        dayTriggers[dayIdx] += 1;
      } else if (dailyLimitMs > 0) {
        final remaining = math.max(0, dailyLimitMs - targetUsedPerDay[dayIdx]);
        if (fgMs > remaining) {
          keptMs = remaining;
          dayTriggers[dayIdx] += 1;
        }
        targetUsedPerDay[dayIdx] += keptMs;
      }
    }

    projectedDayMs[dayIdx] += keptMs;
    projectedHourMs[hour] += keptMs;
    if (pkg.isNotEmpty) {
      appActual[pkg] = (appActual[pkg] ?? 0) + fgMs;
      appProjected[pkg] = (appProjected[pkg] ?? 0) + keptMs;
    }
  }

  final actualTotal = actualDayMs.fold<int>(0, (a, b) => a + b);
  final projectedTotal = projectedDayMs.fold<int>(0, (a, b) => a + b);
  final totalTriggers = dayTriggers.fold<int>(0, (a, b) => a + b);

  final dailyBars = <DailyDiffBarDatum>[
    for (var i = 0; i < 7; i++)
      DailyDiffBarDatum(
        label: _shortDays[(windowStart.add(Duration(days: i)).weekday - 1) % 7],
        actualMs: actualDayMs[i],
        projectedMs: projectedDayMs[i],
        triggers: dayTriggers[i],
        isHighlighted: i == 6,
      ),
  ];

  final hourlyPoints = <HourlyDiffDatum>[
    for (var h = 0; h < 24; h++)
      HourlyDiffDatum(
        hour: h,
        actualMinutes: actualHourMs[h] / 60000.0 / 7.0,
        projectedMinutes: projectedHourMs[h] / 60000.0 / 7.0,
        inRuleWindow:
            window != null && _inWindow(h * 60 + 30, window.$1, window.$2),
      ),
  ];

  final shifts = <AppShiftDatum>[];
  for (final entry in appActual.entries) {
    final proj = appProjected[entry.key] ?? entry.value;
    if (entry.value > proj) {
      shifts.add(
        AppShiftDatum(
          label: _prettyAppName(entry.key),
          actualMs: entry.value,
          projectedMs: proj,
          icon: Icons.apps_rounded,
        ),
      );
    }
  }
  shifts.sort((a, b) => b.savedMs.compareTo(a.savedMs));

  return SimulateImpactData(
    ruleTitle: flow.title.isEmpty ? 'Draft Rule' : flow.title,
    actualTotalMs: actualTotal,
    projectedTotalMs: projectedTotal,
    newDailyAvgMs: projectedTotal ~/ 7,
    blocksTriggered: isAlarm ? 0 : totalTriggers,
    alarmsRung: isAlarm ? totalTriggers : 0,
    rhythmBadge: actualTotal > projectedTotal
        ? 'Impact −${(((actualTotal - projectedTotal) / actualTotal) * 100).round()}%'
        : null,
    dailyBars: dailyBars,
    hourlyPoints: hourlyPoints,
    appShifts: shifts.take(4).toList(),
  );
}

Set<String> _affectedTargetKeys(Flow flow) {
  final keys = <String>{};
  for (final s in flow.selects) {
    if (s.key.isNotEmpty) keys.add(s.key.toLowerCase());
    if (s.label.isNotEmpty) keys.add(s.label.toLowerCase());
  }
  for (final branch in flow.punishments) {
    for (final s in branch.targets) {
      if (s.key.isNotEmpty) keys.add(s.key.toLowerCase());
      if (s.label.isNotEmpty) keys.add(s.label.toLowerCase());
    }
  }
  return keys;
}

int _dailyLimitMinutes(Flow flow) {
  int scan(Gate g) {
    if (g.hasQuota()) return g.quota.limit.toInt();
    if (g.hasAll()) {
      for (final c in g.all.gates) {
        final v = scan(c);
        if (v > 0) return v;
      }
    }
    return 0;
  }

  return flow.hasGate() ? scan(flow.gate) : 0;
}

(int, int)? _scheduleWindow(Flow flow) {
  (int, int)? scan(Gate g) {
    if (g.hasSchedule() && g.schedule.windows.isNotEmpty) {
      final w = g.schedule.windows.first;
      return (w.startMinute, w.endMinute);
    }
    if (g.hasAll()) {
      for (final c in g.all.gates) {
        final v = scan(c);
        if (v != null) return v;
      }
    }
    return null;
  }

  return flow.hasGate() ? scan(flow.gate) : null;
}

bool _inWindow(int minute, int start, int end) {
  if (start == end) return true;
  if (start < end) return minute >= start && minute < end;
  return minute >= start || minute < end;
}

bool _flowHasAlarm(Flow flow) {
  if (flow.hasRespond() && flow.respond.steps.any((s) => s.hasAlarm())) {
    return true;
  }
  return flow.punishments.any(
    (b) => b.hasRespond() && b.respond.steps.any((s) => s.hasAlarm()),
  );
}

String _prettyAppName(String packageId) {
  final parts = packageId.split('.');
  final last = parts.isNotEmpty ? parts.last : packageId;
  if (last.isEmpty) return packageId;
  return '${last[0].toUpperCase()}${last.substring(1)}';
}
