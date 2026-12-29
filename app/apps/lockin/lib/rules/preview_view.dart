import 'dart:math' as math;

import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'preview_now.dart';

/// Converts a `SIMULATION_MODE_NOW` [SimulationResult] into [RulePreviewView].
RulePreviewView buildNowPreviewView(
  SimulationResult result, {
  required RuleDraft draft,
  String? appId,
}) {
  final label = _targetLabel(draft, appId);
  final verdict = _verdictFromResult(result);
  final headline = switch (verdict) {
    PreviewVerdict.unknownUsage => 'Usage is unknown for $label',
    PreviewVerdict.incomplete => 'Preview incomplete',
    PreviewVerdict.held => 'Held for $label',
    PreviewVerdict.blocks => _nowActionHeadline(result, label),
    PreviewVerdict.allows => 'Allows $label now',
  };
  return _buildView(result, draft, label, verdict, headline);
}

/// Converts a What-if scenario [SimulationResult] into [RulePreviewView].
RulePreviewView buildWhatIfPreviewView(
  SimulationResult result, {
  required RuleDraft draft,
  required String appId,
  required int minutes,
  int? alreadyUsedMinutes,
}) {
  final label = _targetLabel(draft, appId);
  final crossed = result.lowered.any(
    (p) =>
        p.cut == UsageCut.USAGE_CUT_QUOTA ||
        p.cut == UsageCut.USAGE_CUT_COOLDOWN,
  );
  final verdict = _verdictFromResult(result, crossed: crossed);
  final headline = switch (verdict) {
    PreviewVerdict.unknownUsage => 'Usage is unknown for $label',
    PreviewVerdict.incomplete => 'Simulation incomplete',
    PreviewVerdict.held => 'Held during $minutes min of $label',
    PreviewVerdict.blocks =>
      crossed
          ? 'Crosses limit during $minutes min of $label'
          : 'Would block $label during $minutes min',
    PreviewVerdict.allows => 'Allows $minutes min of $label',
  };
  final provenance = alreadyUsedMinutes == null
      ? 'Simulated $minutes min of use (usage assumed).'
      : 'Simulated $minutes min after $alreadyUsedMinutes min observed today.';
  final computed = _whatIfSpans(result, label);
  final spans = computed.isNotEmpty
      ? computed
      : _syntheticWhatIfSpans(
          draft: draft,
          label: label,
          verdict: verdict,
          crossed: crossed,
          minutes: minutes,
          alreadyUsedMinutes: alreadyUsedMinutes,
        );
  return _buildView(result, draft, label, verdict, headline, spans, provenance);
}

/// Converts a real-day replay [SimulationResult] and optional [savedResult]
/// into [RulePreviewView], including 24-hour spans, provenance, and [PreviewDiff].
RulePreviewView buildDayReplayPreviewView(
  SimulationResult draftResult, {
  required RuleDraft draft,
  required DateTime day,
  List<UsageSample> daySamples = const [],
  SimulationResult? savedResult,
}) {
  final dayLabel = _formatDayLabel(day);
  final provenance =
      'Replayed from your $dayLabel activity starting from zero usage at start of day. '
      'Prior-day lockouts and attempt counters are not carried over.';
  final stats = _replayStats(draftResult, draft, daySamples);
  final saved = savedResult == null
      ? null
      : _replayStats(savedResult, draft, daySamples);
  final diff = saved == null
      ? null
      : PreviewDiff(
          draftBlocks: stats.blocks,
          draftBlockedMinutes: stats.blockedMinutes,
          savedBlocks: saved.blocks,
          savedBlockedMinutes: saved.blockedMinutes,
        );
  final (verdict, headline) = _replayVerdict(
    draftResult,
    dayLabel,
    stats.blocks,
    stats.blockedMinutes,
    daySamples.isEmpty,
  );
  return _buildView(
    draftResult,
    draft,
    _targetLabel(draft, null),
    verdict,
    headline,
    stats.spans,
    provenance,
    diff,
  );
}

(PreviewVerdict, String) _replayVerdict(
  SimulationResult res,
  String day,
  int blocks,
  int mins,
  bool empty,
) {
  if (res.usageUnknown.isNotEmpty) {
    return (PreviewVerdict.unknownUsage, 'Usage is unknown for $day');
  }
  if (res.incomplete) {
    return (PreviewVerdict.incomplete, 'Replay incomplete for $day');
  }
  if (blocks > 0) {
    final d = mins > 0 ? '$blocks× ($mins min)' : '$blocks×';
    return (PreviewVerdict.blocks, 'Would have blocked $d on $day');
  }
  if (_isHeld(res)) return (PreviewVerdict.held, 'Held on $day');
  final msg = empty
      ? 'No matching activity on $day'
      : 'Would have allowed all activity on $day';
  return (PreviewVerdict.allows, msg);
}

RulePreviewView _buildView(
  SimulationResult result,
  RuleDraft draft,
  String fallback,
  PreviewVerdict verdict,
  String headline, [
  List<PreviewUsageSpan> spans = const [],
  String? provenance,
  PreviewDiff? diff,
]) => RulePreviewView(
  verdict: verdict,
  headline: headline,
  nextBoundary: extractWakeUp(result),
  effects: extractEffects(result),
  diagnostics: extractDiagnostics(result),
  events: _buildEvents(result, draft, fallback),
  spans: spans,
  provenance: provenance,
  diff: diff,
  quotaLimitMinutes: _draftQuotaLimit(draft),
  scheduleWindows: _draftScheduleWindows(draft),
);

int? _draftQuotaLimit(RuleDraft draft) {
  if (draft.when == 2 && draft.quotaMetric != QuotaMetric.QUOTA_METRIC_OPENS) {
    return draft.limitMinutes > 0 ? draft.limitMinutes : null;
  }
  for (final a in draft.additions) {
    if (a.kind == GateAddKind.quota && a.limitMinutes > 0) {
      return a.limitMinutes;
    }
  }
  return null;
}

List<(int startMinute, int endMinute)> _draftScheduleWindows(RuleDraft draft) =>
    <(int, int)>[
      if (draft.when == 1) (draft.startMinute, draft.endMinute),
      for (final a in draft.additions)
        if (a.kind == GateAddKind.schedule) (a.startMinute, a.endMinute),
    ];

List<PreviewUsageSpan> _syntheticWhatIfSpans({
  required RuleDraft draft,
  required String label,
  required PreviewVerdict verdict,
  required bool crossed,
  required int minutes,
  int? alreadyUsedMinutes,
}) {
  if (minutes <= 0 ||
      verdict == PreviewVerdict.incomplete ||
      verdict == PreviewVerdict.unknownUsage) {
    return const [];
  }
  final now = DateTime.now();
  final dayStart = DateTime(now.year, now.month, now.day);
  final dayEnd = dayStart.add(const Duration(hours: 23, minutes: 58));
  final prior = alreadyUsedMinutes ?? 0;
  final minOff = prior > 0 ? math.min(prior + 5, 1438 - minutes) : 0;
  final minStart = dayStart.add(Duration(minutes: math.max(0, minOff)));
  final maxStart = dayEnd.subtract(Duration(minutes: minutes));
  var start = now.isBefore(minStart) ? minStart : now;
  if (start.isAfter(maxStart)) start = maxStart;
  if (start.isBefore(dayStart)) start = dayStart;

  PreviewUsageSpan mk(DateTime at, Duration len, [bool blocked = false]) =>
      PreviewUsageSpan(
        start: at,
        length: len,
        appLabel: label,
        blocked: blocked,
      );

  final spans = <PreviewUsageSpan>[];
  if (prior > 0) {
    final end = start.subtract(const Duration(minutes: 5));
    final raw = end.subtract(Duration(minutes: prior));
    final from = raw.isBefore(dayStart) ? dayStart : raw;
    final len = end.difference(from);
    if (len > Duration.zero) spans.add(mk(from, len));
  }
  if (verdict != PreviewVerdict.blocks) {
    return [...spans, mk(start, Duration(minutes: minutes))];
  }
  final quota = _draftQuotaLimit(draft);
  if (!crossed || quota == null) {
    return [...spans, mk(start, Duration(minutes: minutes), true)];
  }
  final rem = (quota - prior).clamp(0, minutes);
  if (rem > 0) spans.add(mk(start, Duration(minutes: rem)));
  if (minutes - rem > 0) {
    spans.add(
      mk(
        start.add(Duration(minutes: rem)),
        Duration(minutes: minutes - rem),
        true,
      ),
    );
  }
  return spans;
}

bool _isHeld(SimulationResult r) => r.transitions.any(
  (t) => t.status == TransitionStatus.TRANSITION_STATUS_HELD,
);

PreviewVerdict _verdictFromResult(SimulationResult r, {bool crossed = false}) {
  if (r.usageUnknown.isNotEmpty) return PreviewVerdict.unknownUsage;
  if (r.incomplete) return PreviewVerdict.incomplete;
  if (crossed || _blockTimes(r).isNotEmpty) return PreviewVerdict.blocks;
  if (r.transitions.isEmpty) return PreviewVerdict.incomplete;
  if (_isHeld(r)) return PreviewVerdict.held;
  return r.transitions.first.status ==
          TransitionStatus.TRANSITION_STATUS_APPLIED
      ? PreviewVerdict.allows
      : PreviewVerdict.incomplete;
}

String _nowActionHeadline(SimulationResult result, String label) {
  for (final t in result.transitions) {
    for (final e in t.effects) {
      if (!e.hasStep()) continue;
      final s = e.step;
      if (s.hasBlock()) return 'Would block $label now';
      if (s.hasWarn()) return 'Would warn on $label now';
      if (s.hasReflect()) return 'Would reflect on $label now';
      if (s.hasDelay()) return 'Would delay $label now';
      if (s.hasWhyPrompt()) return 'Would prompt on $label now';
      if (s.hasRedirect()) return 'Would redirect $label now';
    }
  }
  return 'Would act on $label now';
}

String _targetLabel(RuleDraft draft, String? appId) {
  if (appId != null && appId.isNotEmpty) {
    for (final t in draft.targets) {
      if ((t.package == appId || t.id == appId) && t.name.isNotEmpty) {
        return t.name;
      }
    }
    return appId;
  }
  return (draft.targets.isNotEmpty && draft.targets.first.name.isNotEmpty)
      ? draft.targets.first.name
      : 'this app';
}

List<PreviewEvent> _buildEvents(
  SimulationResult result,
  RuleDraft draft,
  String fallback,
) {
  final appByAt = <int, String>{};
  for (final p in result.lowered) {
    final id = p.event.hasHit()
        ? p.event.hit.appId
        : p.event.clock.foreground.appId;
    if (id.isNotEmpty) appByAt[p.atUnixMs.toInt()] = id;
  }
  final out = <PreviewEvent>[];
  for (final t in result.transitions) {
    final atMs = t.atUnixMs.toInt();
    final fx = [
      for (final e in t.effects)
        if (e.hasStep()) effectWord(e.step),
    ];
    final v = t.status == TransitionStatus.TRANSITION_STATUS_HELD
        ? PreviewVerdict.held
        : (fx.isNotEmpty ? PreviewVerdict.blocks : PreviewVerdict.allows);
    final appId = appByAt[atMs];
    out.add(
      PreviewEvent(
        at: DateTime.fromMillisecondsSinceEpoch(atMs),
        appLabel: appId == null ? fallback : _targetLabel(draft, appId),
        effect: fx.isNotEmpty
            ? fx.join(', ')
            : (v == PreviewVerdict.held ? 'Held' : 'Allowed'),
        verdict: v,
      ),
    );
  }
  return out..sort((a, b) => a.at.compareTo(b.at));
}

List<PreviewUsageSpan> _whatIfSpans(SimulationResult result, String label) {
  if (result.lowered.length < 2) return const [];
  final s = result.lowered.first.atUnixMs.toInt();
  final e = result.lowered.last.atUnixMs.toInt();
  if (e <= s) return const [];
  final split = _blockTimes(result).where((t) => t > 0).firstOrNull;
  return _splitSpan(s, e, label, split).$1;
}

({int blocks, int blockedMinutes, List<PreviewUsageSpan> spans}) _replayStats(
  SimulationResult result,
  RuleDraft draft,
  List<UsageSample> samples,
) {
  final times = _blockTimes(result);
  final spans = <PreviewUsageSpan>[];
  var blockedMs = 0;
  for (final s in samples) {
    final start = s.startUnixMs.toInt(), fg = s.foregroundMs.toInt();
    if (fg <= 0) continue;
    final end = start + fg;
    final split = times.where((at) => at >= start && at < end).firstOrNull;
    final (partSpans, partBlocked) = _splitSpan(
      start,
      end,
      _targetLabel(draft, s.appId),
      split,
    );
    spans.addAll(partSpans);
    blockedMs += partBlocked;
  }
  return (
    blocks: times.length,
    blockedMinutes: (blockedMs / 60000).round(),
    spans: spans,
  );
}

(List<PreviewUsageSpan>, int) _splitSpan(int s, int e, String l, int? cut) {
  if (cut == null || cut >= e) return ([_span(s, e - s, l)], 0);
  if (cut <= s) return ([_span(s, e - s, l, true)], e - s);
  return ([_span(s, cut - s, l), _span(cut, e - cut, l, true)], e - cut);
}

PreviewUsageSpan _span(int startMs, int lenMs, String label, [bool b = false]) {
  return PreviewUsageSpan(
    start: DateTime.fromMillisecondsSinceEpoch(startMs),
    length: Duration(milliseconds: lenMs),
    appLabel: label,
    blocked: b,
  );
}

List<int> _blockTimes(SimulationResult result) => [
  for (final t in result.transitions)
    if (t.effects.any((e) => e.hasStep())) t.atUnixMs.toInt(),
]..sort();

String _formatDayLabel(DateTime day) {
  const w = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  const m = [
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
  return '${w[day.weekday - 1]}, ${m[day.month - 1]} ${day.day}';
}
