import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';

/// A Now request for the flow Save would write. Nothing here is stored.
SimulationRequest nowRequest({
  required Flow flow,
  required PolicyBundle bundle,
  required String requestId,
  required int draftEpoch,
  required String replaceFlowId,
  int? nowUnixMs,
  String? appId,
}) {
  final now = nowUnixMs ?? DateTime.now().millisecondsSinceEpoch;
  final package = appId ?? (flow.selects.isEmpty ? '' : flow.selects.first.key);
  return SimulationRequest(
    requestId: requestId,
    mode: SimulationMode.SIMULATION_MODE_NOW,
    draftEpoch: Int64(draftEpoch),
    candidateFlow: flow,
    replaceFlowId: replaceFlowId,
    events: [
      Event(
        atUnixMs: Int64(now),
        eventId: 'now',
        policyRevision: bundle.revision,
        hit: SelectorHit(
          appId: package,
          source: HitSource.HIT_SOURCE_FOREGROUND,
          selectors: flow.selects,
        ),
      ),
    ],
  );
}

/// False when the result belongs to an older request or draft epoch.
bool previewIsCurrent(SimulationResult result, String requestId, int epoch) {
  return result.requestId == requestId && result.draftEpoch == Int64(epoch);
}

const _minuteMs = 60000;

/// "Use app X for N minutes" on the draft. Empty [alreadyUsedMinutes] omits
/// `initial_usage`. A number there is a known zero plus one observation in
/// the current usage day. Open, a fact change, a pass, and a disconnected
/// provider are not on this request.
SimulationRequest scenarioRequest({
  required Flow flow,
  required String requestId,
  required int draftEpoch,
  required String replaceFlowId,
  required String appId,
  required int minutes,
  int? alreadyUsedMinutes,
  int? nowUnixMs,
}) {
  final now = nowUnixMs ?? DateTime.now().millisecondsSinceEpoch;
  final used = alreadyUsedMinutes;
  return SimulationRequest(
    requestId: requestId,
    mode: SimulationMode.SIMULATION_MODE_SCENARIO,
    draftEpoch: Int64(draftEpoch),
    candidateFlow: flow,
    replaceFlowId: replaceFlowId,
    initialUsage: used == null ? null : UsageFork(),
    observations: used == null
        ? null
        : [
            UsageObservation(
              appId: appId,
              startUnixMs: Int64(_observationStart(now, used)),
              foregroundMs: Int64(used * _minuteMs),
            ),
          ],
    hypotheticalUse: [
      HypotheticalUse(appId: appId, startUnixMs: Int64(now), minutes: minutes),
    ],
  );
}

int _observationStart(int nowUnixMs, int usedMinutes) {
  final local = DateTime.fromMillisecondsSinceEpoch(nowUnixMs);
  final dayStart = DateTime(
    local.year,
    local.month,
    local.day,
  ).millisecondsSinceEpoch;
  final endingAtNow = nowUnixMs - usedMinutes * _minuteMs;
  if (endingAtNow >= dayStart) return endingAtNow;
  return dayStart;
}

/// Replay of the draft. `checkpoint_complete` stays false. There is no
/// checkpoint to fork, and this does not zero a runtime the caller did not send.
SimulationRequest replayRequest({
  required Flow flow,
  required String requestId,
  required int draftEpoch,
  required String replaceFlowId,
}) {
  return SimulationRequest(
    requestId: requestId,
    mode: SimulationMode.SIMULATION_MODE_REPLAY,
    draftEpoch: Int64(draftEpoch),
    candidateFlow: flow,
    replaceFlowId: replaceFlowId,
    checkpointComplete: false,
  );
}

String effectWord(ResponseStep step) {
  if (step.hasBlock()) return 'Will Block';
  if (step.hasWarn()) return 'Will Warn';
  if (step.hasReflect()) {
    final s = step.reflect.seconds;
    return s > 0 ? 'Will Reflect ${s}s' : 'Will Reflect';
  }
  if (step.hasDelay()) {
    final s = step.delay.seconds;
    return s > 0 ? 'Will Delay ${s}s' : 'Will Delay';
  }
  if (step.hasWhyPrompt()) return 'Will Prompt';
  if (step.hasRedirect()) return 'Will Redirect';
  if (step.hasHideSurface()) return 'Will Hide';
  if (step.hasDisplayFilter()) return 'Will Filter';
  if (step.hasPing()) return 'Will Ping';
  return 'Will Act';
}

List<String> extractEffects(SimulationResult result) {
  final out = <String>[];
  for (final t in result.transitions) {
    for (final effect in t.effects) {
      if (effect.hasStep()) {
        final word = effectWord(effect.step);
        if (!out.contains(word)) out.add(word);
      }
    }
  }
  return out;
}

String? extractWakeUp(SimulationResult result) {
  for (final t in result.transitions) {
    for (final wake in t.wakeUps) {
      if (wake.atUnixMs > 0) {
        final local = DateTime.fromMillisecondsSinceEpoch(
          wake.atUnixMs.toInt(),
        );
        final hour = local.hour.toString().padLeft(2, '0');
        final min = local.minute.toString().padLeft(2, '0');
        if (wake.reason.isNotEmpty && wake.reason != 'next') {
          return 'Next boundary at $hour:$min (${wake.reason})';
        }
        return 'Next boundary at $hour:$min';
      }
      if (wake.reason.isNotEmpty) {
        return 'Next boundary: ${wake.reason}';
      }
    }
  }
  return null;
}

String _diagnosticWord(Diagnostic d) {
  if (d.detail.isNotEmpty) {
    if (d.code.isNotEmpty &&
        d.code != 'unavailable' &&
        !d.detail.contains(d.code)) {
      return '${d.code}: ${d.detail}';
    }
    return d.detail;
  }
  return d.code;
}

List<String> extractDiagnostics(SimulationResult result) {
  final out = <String>[];
  for (final d in result.diagnostics) {
    final word = _diagnosticWord(d);
    if (word.isNotEmpty && !out.contains(word)) out.add(word);
  }
  for (final t in result.transitions) {
    for (final d in t.trace) {
      final word = _diagnosticWord(d);
      if (word.isNotEmpty && !out.contains(word)) out.add(word);
    }
  }
  return out;
}

/// Incomplete replay stays incomplete. A stored attempt count is shown as
/// stored. Zero is not substituted for a count the runtime already has.
String replayWords(SimulationResult result) {
  final counts = <int>[];
  for (final step in result.transitions) {
    if (step.runtimeWire.isEmpty) continue;
    final runtime = RuntimeState.fromBuffer(step.runtimeWire);
    for (final attempt in runtime.attempts) {
      if (attempt.count != 0) counts.add(attempt.count);
    }
  }
  final kept = counts.isEmpty ? '' : ' Attempts ${counts.join(', ')}.';
  if (result.incomplete || result.transitions.isEmpty) {
    final diags = extractDiagnostics(result);
    final diagPart = diags.isEmpty ? '' : ' ${diags.join(', ')}.';
    return 'The replay is incomplete.$kept$diagPart';
  }
  return '${previewWords(result)}$kept';
}

/// Simulation status for a scenario result. Unknown usage stays unknown.
/// A quota cut is only a limit crossed in the simulation.
String scenarioWords(SimulationResult result, {bool? observed}) {
  if (result.usageUnknown.isNotEmpty) {
    return 'Usage is unknown.';
  }
  final usageLabel = observed == null
      ? ''
      : (observed ? ' Usage observed.' : ' Usage assumed.');
  final crossed = result.lowered.any(
    (point) => point.cut == UsageCut.USAGE_CUT_QUOTA,
  );
  if (crossed) {
    return 'The limit is crossed in the simulation.$usageLabel';
  }
  return '${previewWords(result)}$usageLabel';
}

/// Applied, held, rejected, or incomplete, enriched with effects, wake-ups,
/// and diagnostics.
String previewWords(SimulationResult result) {
  final effects = extractEffects(result);
  final wakeUp = extractWakeUp(result);
  final diagnostics = extractDiagnostics(result);

  final String base;
  if (result.incomplete || result.transitions.isEmpty) {
    base = 'Incomplete.';
  } else {
    final status = result.transitions.first.status;
    if (status == TransitionStatus.TRANSITION_STATUS_APPLIED) {
      base = 'Applied.';
    } else if (status == TransitionStatus.TRANSITION_STATUS_HELD) {
      base = 'Held.';
    } else if (status == TransitionStatus.TRANSITION_STATUS_REJECTED_STALE ||
        status == TransitionStatus.TRANSITION_STATUS_REJECTED_TIME) {
      base = 'Rejected.';
    } else {
      base = 'Incomplete.';
    }
  }

  final parts = <String>[base];
  if (effects.isNotEmpty) {
    parts.add('${effects.join(', ')}.');
  }
  if (wakeUp != null) {
    parts.add('$wakeUp.');
  }
  if (diagnostics.isNotEmpty) {
    parts.add('${diagnostics.join(', ')}.');
  }
  return parts.join(' ');
}
