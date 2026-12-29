import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/policy_repo.dart';
import 'decode.dart';
import 'preview_now.dart';
import 'preview_view.dart';
import 'save_flow.dart';
import 'stored_save.dart';

const _appsExtensionId = 'lockin.builtin.apps';
const _webExtensionId = 'lockin.builtin.web';
const _minuteMs = 60000;

/// One day of desktop focus is tens of thousands of samples. Replaying each
/// one makes the preview fold the whole day on every event, so Advanced
/// Simulate sits there and the daemon stays busy. A short day stays exact.
const _replaySampleCap = 2500;

typedef PreviewRunOutput = ({
  String requestId,
  int epoch,
  RulePreviewView view,
  String? line,
  ActivityLog? activityLog,
});

/// Runs a [PreviewRequest] (Now, What-if, or Day Replay) without mutating store.
Future<PreviewRunOutput> runPreviewRequest({
  required PolicyRepo policyRepo,
  required RuleDraft draft,
  required Flow? storedBase,
  required PreviewRequest request,
  required String requestId,
  required int epoch,
  ActivityLog? cachedLog,
}) async {
  final bundleBytes = await policyRepo.readBundle();
  final bundle = decodeBundle(bundleBytes);
  final flow = storedBase == null
      ? flowFromDraft(draft)
      : flowFromStored(storedBase, draft);
  final replaceId = storedBase?.id ?? '';
  Future<SimulationResult> sim(SimulationRequest req) async =>
      SimulationResult.fromBuffer(
        await policyRepo.previewNow(bundleBytes, req.writeToBuffer()),
      );
  PreviewRunOutput out(RulePreviewView v, String? l, [ActivityLog? log]) =>
      (requestId: requestId, epoch: epoch, view: v, line: l, activityLog: log);

  switch (request) {
    case PreviewNowRequest(:final appId):
      final res = await sim(
        nowRequest(
          flow: flow,
          bundle: bundle,
          requestId: requestId,
          draftEpoch: epoch,
          replaceFlowId: replaceId,
          appId: appId.isEmpty ? null : appId,
        ),
      );
      return out(
        buildNowPreviewView(res, draft: draft, appId: appId),
        previewWords(res),
      );
    case final PreviewWhatIfRequest r:
      final req = scenarioRequest(
        flow: flow,
        requestId: requestId,
        draftEpoch: epoch,
        replaceFlowId: replaceId,
        appId: r.appId,
        minutes: r.minutes,
        alreadyUsedMinutes: r.alreadyUsedMinutes,
      );
      final res = await sim(req);
      final view = buildWhatIfPreviewView(
        res,
        draft: draft,
        appId: r.appId,
        minutes: r.minutes,
        alreadyUsedMinutes: r.alreadyUsedMinutes,
      );
      return out(view, scenarioWords(res, observed: req.hasInitialUsage()));
    case PreviewReplayRequest(:final day):
      final log =
          cachedLog ?? ActivityLog.fromBuffer(await policyRepo.readActivity());
      SimulationRequest buildDay(Flow f, String id, String rep) =>
          dayReplayRequest(
            flow: f,
            bundle: bundle,
            log: log,
            day: day,
            requestId: id,
            draftEpoch: epoch,
            replaceFlowId: rep,
          );
      final draftRes = await sim(buildDay(flow, requestId, replaceId));
      final savedRes = storedBase == null
          ? null
          : await sim(buildDay(storedBase, '$requestId-saved', storedBase.id));
      final samples = dayReplaySamples(
        flow: flow,
        bundle: bundle,
        log: log,
        day: day,
      );
      final view = buildDayReplayPreviewView(
        draftRes,
        draft: draft,
        day: day,
        daySamples: samples,
        savedResult: savedRes,
      );
      return out(view, view.headline, log);
  }
}

/// Up to the last 7 distinct local days (midnight, newest first) with samples.
List<DateTime> availableReplayDays(ActivityLog log, {DateTime? now}) {
  if (log.samples.isEmpty) return const [];
  final cutoff = now == null ? null : DateTime(now.year, now.month, now.day);
  final seen = <DateTime>{};
  for (final sample in log.samples) {
    final dt = DateTime.fromMillisecondsSinceEpoch(sample.startUnixMs.toInt());
    final day = DateTime(dt.year, dt.month, dt.day);
    if (cutoff == null || !day.isAfter(cutoff)) seen.add(day);
  }
  final sorted = seen.toList()..sort((a, b) => b.compareTo(a));
  return sorted.length > 7 ? sorted.sublist(0, 7) : sorted;
}

/// Start and end Unix-ms bounds `[dayStartMs, dayEndMs)` for [day].
(int startMs, int endMs) dayReplayBounds(DateTime day, PolicyBundle bundle) {
  final m = bundle.hasSettings() ? bundle.settings.dayStartsMinute : 0;
  final h = (m ~/ 60).clamp(0, 23), min = (m % 60).clamp(0, 59);
  final s = DateTime(day.year, day.month, day.day, h, min);
  final e = DateTime(day.year, day.month, day.day + 1, h, min);
  return (s.millisecondsSinceEpoch, e.millisecondsSinceEpoch);
}

/// Samples from [log] within [day]'s replay window matching [flow], sorted and coalesced.
List<UsageSample> dayReplaySamples({
  required Flow flow,
  required PolicyBundle bundle,
  required ActivityLog log,
  required DateTime day,
}) {
  final (startMs, endMs) = dayReplayBounds(day, bundle);
  final appLists = {for (final l in mergeAppLists(bundle)) l.id: l};
  final catalog = <String, List<String>>{
    if (bundle.hasAppCatalog())
      for (final entry in bundle.appCatalog.entries)
        if (entry.appId.isNotEmpty) entry.appId: entry.categoryIds,
  };
  final matched = [
    for (final s in log.samples)
      if (s.startUnixMs.toInt() >= startMs &&
          s.startUnixMs.toInt() < endMs &&
          _sampleMatchesFlow(s, flow, appLists, catalog))
        s,
  ]..sort((a, b) => a.startUnixMs.compareTo(b.startUnixMs));
  return _fitReplaySamples(_coalesceSamples(matched));
}

/// Collapses a long day into at most [_replaySampleCap] rows, widening the
/// bucket until it fits. The first sample in a bucket keeps its start time.
List<UsageSample> _fitReplaySamples(List<UsageSample> sorted) {
  var span = _minuteMs;
  var current = sorted;
  while (current.length > _replaySampleCap && span <= 15 * _minuteMs) {
    current = _bucketSamples(current, span);
    span *= 5;
  }
  return current;
}

List<UsageSample> _bucketSamples(List<UsageSample> sorted, int spanMs) {
  final out = <UsageSample>[];
  final index = <String, int>{};
  for (final sample in sorted) {
    final start = sample.startUnixMs.toInt();
    final bucket = start ~/ spanMs;
    final key = '$bucket\u0000${sample.appId}\u0000${sample.host}';
    final at = index[key];
    if (at == null) {
      index[key] = out.length;
      out.add(sample.deepCopy());
      continue;
    }
    final have = out[at];
    final haveStart = have.startUnixMs.toInt();
    final haveEnd = haveStart + have.foregroundMs.toInt();
    final nextEnd = start + sample.foregroundMs.toInt();
    final end = haveEnd > nextEnd ? haveEnd : nextEnd;
    if (start < haveStart) {
      have.startUnixMs = sample.startUnixMs;
      have.foregroundMs = Int64(end - start);
    } else {
      have.foregroundMs = Int64(end - haveStart);
    }
    have.opens += sample.opens;
  }
  return out;
}

List<UsageSample> _coalesceSamples(List<UsageSample> sorted) {
  if (sorted.length < 2) return sorted;
  final out = <UsageSample>[sorted.first.deepCopy()];
  for (var i = 1; i < sorted.length; i++) {
    final next = sorted[i];
    final prev = out.last;
    final prevEnd = prev.startUnixMs.toInt() + prev.foregroundMs.toInt();
    final gapMs = (next.startUnixMs.toInt() - prevEnd).abs();
    if (next.appId.isNotEmpty &&
        next.appId == prev.appId &&
        next.host == prev.host &&
        next.opens == 0 &&
        gapMs <= 5000) {
      prev.foregroundMs = Int64(
        prev.foregroundMs.toInt() + next.foregroundMs.toInt(),
      );
      continue;
    }
    out.add(next.deepCopy());
  }
  return out;
}

/// Builds a `SIMULATION_MODE_SCENARIO` request replaying [day]'s activity.
SimulationRequest dayReplayRequest({
  required Flow flow,
  required PolicyBundle bundle,
  required ActivityLog log,
  required DateTime day,
  required String requestId,
  required int draftEpoch,
  required String replaceFlowId,
}) {
  final samples = dayReplaySamples(
    flow: flow,
    bundle: bundle,
    log: log,
    day: day,
  );
  final dayStarts = bundle.hasSettings() ? bundle.settings.dayStartsMinute : 0;
  final walkMinutes = _flowUsesMinutesQuotaOrCooldown(flow);
  final observations = <UsageObservation>[];
  final events = <Event>[];
  final hypotheticalUse = <HypotheticalUse>[];

  final appLists = {for (final l in mergeAppLists(bundle)) l.id: l};
  final catalog = <String, List<String>>{
    if (bundle.hasAppCatalog())
      for (final entry in bundle.appCatalog.entries)
        if (entry.appId.isNotEmpty) entry.appId: entry.categoryIds,
  };
  for (var i = 0; i < samples.length; i++) {
    final s = samples[i], fgMs = s.foregroundMs.toInt();
    if (walkMinutes && fgMs >= _minuteMs && s.appId.isNotEmpty) {
      final mins = (fgMs / _minuteMs).ceil();
      hypotheticalUse.add(
        HypotheticalUse(
          appId: s.appId,
          startUnixMs: s.startUnixMs,
          minutes: mins,
        ),
      );
    } else {
      observations.add(
        UsageObservation(
          appId: s.appId,
          startUnixMs: s.startUnixMs,
          foregroundMs: s.foregroundMs,
        ),
      );
      events.add(_replayEvent(s, i, bundle.revision, flow, appLists, catalog));
    }
  }

  return SimulationRequest(
    requestId: requestId,
    mode: SimulationMode.SIMULATION_MODE_SCENARIO,
    draftEpoch: Int64(draftEpoch),
    candidateFlow: flow,
    replaceFlowId: replaceFlowId,
    initialUsage: UsageFork(
      utcOffsetMinutes: day.timeZoneOffset.inMinutes,
      dayStartsMinute: dayStarts,
    ),
    observations: observations,
    events: events,
    hypotheticalUse: hypotheticalUse,
  );
}

Event _replayEvent(
  UsageSample s,
  int i,
  Int64 rev,
  Flow flow,
  Map<String, AppListDefinition> appLists,
  Map<String, List<String>> catalog,
) => Event(
  atUnixMs: s.startUnixMs,
  eventId: 'replay-$i',
  policyRevision: rev,
  hit: SelectorHit(
    appId: s.appId,
    source: HitSource.HIT_SOURCE_FOREGROUND,
    selectors: _hitSelectorsForSample(s, flow, appLists, catalog),
  ),
);

bool _sampleMatchesFlow(
  UsageSample s,
  Flow f,
  Map<String, AppListDefinition> appLists,
  Map<String, List<String>> catalog,
) {
  if (f.exceptions.any(
    (r) => _selectorMatchesSample(s, r, appLists, catalog),
  )) {
    return false;
  }
  if (f.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED) {
    return f.selects.isEmpty ||
        !f.selects.any((r) => _selectorMatchesSample(s, r, appLists, catalog));
  }
  if (f.selects.isEmpty && f.punishments.every((b) => b.targets.isEmpty)) {
    return true;
  }
  if (f.selects.any((x) => !_isAppOrHost(x))) return true;
  return f.selects.any(
        (r) => _selectorMatchesSample(s, r, appLists, catalog),
      ) ||
      f.punishments.any(
        (b) => b.targets.any(
          (r) => _selectorMatchesSample(s, r, appLists, catalog),
        ),
      ) ||
      _quotaCounted(f)
          .any((r) => _selectorMatchesSample(s, r, appLists, catalog));
}

bool _isAppOrHost(SelectorRef r) =>
    r.kind == 'app' ||
    r.kind == 'host' ||
    r.kind == 'app_list' ||
    r.kind.isEmpty;

bool _selectorMatchesSample(
  UsageSample s,
  SelectorRef r,
  Map<String, AppListDefinition> appLists,
  Map<String, List<String>> catalog,
) {
  if (r.kind == 'app' || r.kind.isEmpty) {
    return s.appId.isNotEmpty && s.appId == r.key;
  }
  if (r.kind == 'app_list') {
    if (s.appId.isEmpty) return false;
    final list = appLists[r.key];
    if (list == null) return true;
    if (list.excludedAppIds.contains(s.appId)) return false;
    if (list.appIds.contains(s.appId)) return true;
    final cats = catalog[s.appId] ?? const <String>[];
    return matchedCategory(list, s.appId, cats) != null;
  }
  if (r.kind != 'host' || s.host.isEmpty) return false;
  final h = s.host.toLowerCase(), p = r.key.split('/').first.toLowerCase();
  return p.isNotEmpty && (h == p || h.endsWith('.$p'));
}

List<SelectorRef> _hitSelectorsForSample(
  UsageSample s,
  Flow flow,
  Map<String, AppListDefinition> appLists,
  Map<String, List<String>> catalog,
) {
  final matched = [
    for (final r in flow.selects)
      if (_selectorMatchesSample(s, r, appLists, catalog) || !_isAppOrHost(r))
        r,
  ];
  if (matched.isNotEmpty) return matched;
  return [
    if (s.appId.isNotEmpty)
      SelectorRef(extensionId: _appsExtensionId, kind: 'app', key: s.appId),
    if (s.host.isNotEmpty)
      SelectorRef(extensionId: _webExtensionId, kind: 'host', key: s.host),
  ];
}

Iterable<SelectorRef> _quotaCounted(Flow flow) sync* {
  for (final g in _allGates(flow)) {
    if (g.whichKind() == Gate_Kind.quota) yield* g.quota.counted;
  }
}

bool _flowUsesMinutesQuotaOrCooldown(Flow flow) => _allGates(flow).any(
  (g) =>
      g.whichKind() == Gate_Kind.cooldown ||
      (g.whichKind() == Gate_Kind.quota &&
          g.quota.metric != QuotaMetric.QUOTA_METRIC_OPENS),
);

Iterable<Gate> _allGates(Flow flow) sync* {
  Iterable<Gate> walk(Gate g) sync* {
    yield g;
    final kids = switch (g.whichKind()) {
      Gate_Kind.all => g.all.gates,
      Gate_Kind.any => g.any.gates,
      Gate_Kind.negate => [g.negate],
      _ => const <Gate>[],
    };
    for (final c in kids) {
      yield* walk(c);
    }
  }

  if (flow.hasGate()) yield* walk(flow.gate);
  for (final s in flow.respond.steps) {
    if (s.hasGate()) yield* walk(s.gate);
  }
  for (final b in flow.punishments) {
    if (b.hasTriggerGate()) yield* walk(b.triggerGate);
    if (b.hasClearGate()) yield* walk(b.clearGate);
    if (b.hasRespond()) {
      for (final s in b.respond.steps) {
        if (s.hasGate()) yield* walk(s.gate);
      }
    }
  }
}
