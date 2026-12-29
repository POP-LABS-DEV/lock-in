import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'cross_device_apps.dart';
import 'days.dart';
import 'present.dart';

AlarmPlan alarmFromDraft(AlarmDraft draft, {AlarmPlan? base}) {
  final plan = base?.deepCopy() ?? AlarmPlan();
  plan
    ..id = draft.id
    ..intervalMs = Int64(draft.intervalMinutes * 60 * 1000)
    ..enabled = draft.enabled
    ..ring = AlarmRing(
      // The editor owns the sound row, so an empty id is the default tone the
      // user picked and not a field the save has to carry over.
      soundId: draft.soundId,
      title: draft.title,
      body: draft.body,
      volumePercent: alarmVolumePercent(draft.volumePercent),
    );
  if (!draft.window) {
    plan.clearActiveWindow();
  } else {
    plan.activeWindow = WeeklyWindow(
      days: dayValues(draft.days),
      startMinute: draft.startMinute,
      endMinute: draft.endMinute,
    );
  }
  _writeRequire(plan, draft, base);
  _writeStop(plan, draft, base);
  _writeQuiet(plan, draft, base);
  return plan;
}

AlarmDraft alarmDraftFrom(
  AlarmPlan plan, {
  Map<String, String> profiles = const {},
  List<AlarmSignalChoice> signals = const [],
  Map<String, Uint8List> icons = const {},
}) {
  final minutes = plan.intervalMs.toInt() ~/ 60000;
  final window = plan.hasActiveWindow();
  final clauses = <AlarmClauseDraft>[
    if (plan.hasRequire() && _ownsRequire(plan.require))
      ..._requireClauses(plan.require, signals, icons: icons),
    if (plan.hasStop() && _ownsStop(plan.stop))
      ..._stopClauses(plan.stop, profiles),
    if (plan.quietWhile.any(_isApp))
      AlarmClauseDraft(
        role: AlarmRole.quietWhile,
        kind: AlarmClauseKind.appOpen,
        targets: [
          for (final selector in plan.quietWhile)
            if (_isApp(selector)) _target(selector, icons: icons),
        ],
      ),
  ];
  final activeDays = window ? _days(plan.activeWindow) : <int>{0, 1, 2, 3, 4};
  return AlarmDraft(
    id: plan.id,
    title: plan.hasRing() && plan.ring.title.isNotEmpty
        ? plan.ring.title
        : plan.id,
    body: plan.hasRing() ? plan.ring.body : '',
    intervalMinutes: minutes <= 0 ? 5 : minutes,
    window: window,
    days: activeDays,
    startMinute: window ? plan.activeWindow.startMinute : 8 * 60,
    endMinute: window ? plan.activeWindow.endMinute : 22 * 60,
    soundId: plan.hasRing() ? plan.ring.soundId : '',
    volumePercent: alarmVolumePercent(
      plan.hasRing() ? plan.ring.volumePercent : 0,
    ),
    clauses: clauses,
    enabled: plan.hasEnabled() ? plan.enabled : true,
  );
}

AlarmRow alarmRow(AlarmDraft draft, {bool usageAccess = true}) {
  final interval = draft.intervalMinutes == 1
      ? 'Every minute'
      : 'Every ${draft.intervalMinutes} minutes';
  final when = draft.window
      ? '$interval, ${minuteLabel(draft.startMinute)} to ${minuteLabel(draft.endMinute)}'
      : interval;
  return AlarmRow(
    id: draft.id,
    title: draft.title.isEmpty ? draft.id : draft.title,
    detail: '$when. ${alarmClauseLine(draft, usageAccess: usageAccess)}',
    enabled: draft.enabled,
  );
}

/// 0 and anything outside 1..100 is full. Saved steps are multiples of 10.
int alarmVolumePercent(int stored) {
  if (stored <= 0 || stored > 100) return 100;
  final tens = (stored / 10).round() * 10;
  if (tens < 10) return 10;
  if (tens > 100) return 100;
  return tens;
}

String? alarmRefusal(AlarmDraft draft) {
  if (draft.title.isEmpty) {
    return 'This alarm was not saved. Give it a name.';
  }
  if (draft.intervalMinutes < 1) {
    return 'This alarm was not saved. The interval has to be at least one minute.';
  }
  if (draft.window && draft.days.isEmpty) {
    return 'This alarm was not saved. Pick at least one day for the window.';
  }
  for (final clause in draft.clauses) {
    final line = _clauseRefusal(clause);
    if (line != null) return line;
  }
  return null;
}

Map<String, String> alarmProfileTitles(PolicyBundle bundle) {
  final allowed = profileFilters(bundle);
  return {
    for (final profile in bundle.profiles)
      if (allowed.containsKey(profile.id))
        profile.id: profile.title.isEmpty ? 'Untitled profile' : profile.title,
  };
}

List<AlarmSignalChoice> alarmSignals(PolicyBundle bundle) {
  final choices = <AlarmSignalChoice>[];
  for (final installed in bundle.extensions) {
    if (!installed.enabled || !installed.hasManifest()) continue;
    for (final spec in installed.manifest.signals) {
      if (spec.keyed || spec.type != ValueType.VALUE_TYPE_BOOL) continue;
      if (spec.id.isEmpty) continue;
      choices.add(
        AlarmSignalChoice(
          extensionId: installed.manifest.id,
          id: spec.id,
          label: spec.displayName.isEmpty ? spec.id : spec.displayName,
        ),
      );
    }
  }
  return choices;
}

void _writeRequire(AlarmPlan plan, AlarmDraft draft, AlarmPlan? base) {
  final edited = <Gate>[
    for (final clause in draft.clauses)
      if (clause.role == AlarmRole.ringWhen &&
          clause.kind == AlarmClauseKind.signalDone &&
          !_isPrayerSignal(clause.signalExtensionId, clause.signalId))
        _signalGate(clause)
      else if (clause.role == AlarmRole.ringWhen &&
          clause.kind == AlarmClauseKind.quotaReached)
        _quotaGate(clause),
  ];
  final kept = base != null && base.hasRequire() && !_ownsRequire(base.require)
      ? base.require.deepCopy()
      : null;
  final gates = [...edited, ?kept];
  if (gates.isEmpty) {
    plan.clearRequire();
  } else {
    plan.require = _one(gates);
  }
}

void _writeStop(AlarmPlan plan, AlarmDraft draft, AlarmPlan? base) {
  final edited = <Gate>[
    for (final clause in draft.clauses)
      if (clause.role == AlarmRole.quietWhile &&
          clause.kind == AlarmClauseKind.window)
        _scheduleGate(clause)
      else if (clause.role == AlarmRole.quietWhile &&
          clause.kind == AlarmClauseKind.profile &&
          clause.profileId.isNotEmpty)
        Gate(profile: ProfileGate(profileId: clause.profileId)),
  ];
  final kept = base != null && base.hasStop() && !_ownsStop(base.stop)
      ? base.stop.deepCopy()
      : null;
  final gates = [...edited, ?kept];
  if (gates.isEmpty) {
    plan.clearStop();
  } else {
    plan.stop = _one(gates);
  }
}

void _writeQuiet(AlarmPlan plan, AlarmDraft draft, AlarmPlan? base) {
  final selectors = <SelectorRef>[
    for (final clause in draft.clauses)
      if (clause.role == AlarmRole.quietWhile &&
          clause.kind == AlarmClauseKind.appOpen)
        for (final target in clause.targets)
          if (_targetKey(target).isNotEmpty)
            SelectorRef(
              extensionId: target.extensionId.isEmpty
                  ? 'lockin.builtin.apps'
                  : target.extensionId,
              kind: 'app',
              key: _targetKey(target),
              label: target.name,
            ),
    if (base != null)
      for (final selector in base.quietWhile)
        if (!_isApp(selector)) selector.deepCopy(),
  ];
  plan.quietWhile
    ..clear()
    ..addAll(selectors);
}

Gate _one(List<Gate> gates) {
  if (gates.length == 1) return gates.first;
  return Gate(all: GateList(gates: gates));
}

Gate _signalGate(AlarmClauseDraft clause) {
  return Gate(
    signal: SignalGate(
      extensionId: clause.signalExtensionId,
      signalId: clause.signalId,
      comparison: Comparison(
        op: ComparisonOp.COMPARISON_OP_EQ,
        operand: Value(boolValue: true),
      ),
      whenMissing: false,
    ),
  );
}

Gate _quotaGate(AlarmClauseDraft clause) {
  return Gate(
    quota: QuotaGate(
      metric: clause.metric == AlarmQuotaMetric.opens
          ? QuotaMetric.QUOTA_METRIC_OPENS
          : QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
      window: QuotaWindow.QUOTA_WINDOW_DAY,
      limit: Int64(clause.minutes),
      direction: QuotaDirection.QUOTA_DIRECTION_REACHED,
      counted: [
        for (final target in clause.targets)
          if (_targetKey(target).isNotEmpty)
            SelectorRef(
              extensionId: target.extensionId.isEmpty
                  ? 'lockin.builtin.apps'
                  : target.extensionId,
              kind: 'app',
              key: _targetKey(target),
              label: target.name,
            ),
      ],
    ),
  );
}

Gate _scheduleGate(AlarmClauseDraft clause) {
  return Gate(
    schedule: ScheduleGate(
      windows: [
        WeeklyWindow(
          days: dayValues(clause.days),
          startMinute: clause.startMinute,
          endMinute: clause.endMinute,
        ),
      ],
    ),
  );
}

bool _ownsStop(Gate gate) {
  switch (gate.whichKind()) {
    case Gate_Kind.schedule:
      return gate.schedule.windows.length == 1;
    case Gate_Kind.profile:
      return true;
    case Gate_Kind.all:
      final children = gate.all.gates;
      return children.isNotEmpty && children.every(_ownsStop);
    default:
      return false;
  }
}

bool _ownsRequire(Gate gate) {
  if (_isSignalClause(gate) || _isQuotaClause(gate)) return true;
  if (gate.whichKind() != Gate_Kind.all) return false;
  final children = gate.all.gates;
  return children.isNotEmpty && children.every(_ownsRequire);
}

bool _isPrayerSignal(String extensionId, String signalId) {
  return extensionId == 'lockin.builtin.prayer' && signalId == 'morning_done';
}

bool _isSignalClause(Gate gate) {
  if (gate.whichKind() != Gate_Kind.signal) return false;
  final signal = gate.signal;
  if (signal.key.isNotEmpty || signal.whenMissing) return false;
  if (!signal.hasComparison()) return true;
  final comparison = signal.comparison;
  if (comparison.op != ComparisonOp.COMPARISON_OP_EQ ||
      !comparison.hasOperand()) {
    return false;
  }
  final operand = comparison.operand;
  return operand.whichKind() == Value_Kind.boolValue && operand.boolValue;
}

bool _isQuotaClause(Gate gate) {
  if (gate.whichKind() != Gate_Kind.quota) return false;
  final quota = gate.quota;
  final metric = quota.metric;
  if (metric != QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES &&
      metric != QuotaMetric.QUOTA_METRIC_OPENS) {
    return false;
  }
  if (quota.window != QuotaWindow.QUOTA_WINDOW_DAY) return false;
  if (quota.direction != QuotaDirection.QUOTA_DIRECTION_REACHED) return false;
  if (quota.countMedia || quota.rollingMinutes != 0) return false;
  return true;
}

List<AlarmClauseDraft> _requireClauses(
  Gate gate,
  List<AlarmSignalChoice> signals, {
  Map<String, Uint8List> icons = const {},
}) {
  if (gate.whichKind() == Gate_Kind.all) {
    return [
      for (final child in gate.all.gates)
        ..._requireClauses(child, signals, icons: icons),
    ];
  }
  if (_isSignalClause(gate)) {
    final signal = gate.signal;
    if (_isPrayerSignal(signal.extensionId, signal.signalId)) {
      return const [];
    }
    return [
      AlarmClauseDraft(
        role: AlarmRole.ringWhen,
        kind: AlarmClauseKind.signalDone,
        signalExtensionId: signal.extensionId,
        signalId: signal.signalId,
        signalLabel: _signalLabel(signal, signals),
      ),
    ];
  }
  if (_isQuotaClause(gate)) {
    final quota = gate.quota;
    return [
      AlarmClauseDraft(
        role: AlarmRole.ringWhen,
        kind: AlarmClauseKind.quotaReached,
        minutes: quota.limit.toInt(),
        metric: quota.metric == QuotaMetric.QUOTA_METRIC_OPENS
            ? AlarmQuotaMetric.opens
            : AlarmQuotaMetric.minutes,
        targets: [
          for (final selector in quota.counted) _target(selector, icons: icons),
        ],
      ),
    ];
  }
  return const [];
}

List<AlarmClauseDraft> _stopClauses(Gate gate, Map<String, String> profiles) {
  if (gate.whichKind() == Gate_Kind.all) {
    return [
      for (final child in gate.all.gates) ..._stopClauses(child, profiles),
    ];
  }
  if (gate.whichKind() == Gate_Kind.schedule &&
      gate.schedule.windows.isNotEmpty) {
    final window = gate.schedule.windows.first;
    return [
      AlarmClauseDraft(
        role: AlarmRole.quietWhile,
        kind: AlarmClauseKind.window,
        days: _days(window),
        startMinute: window.startMinute,
        endMinute: window.endMinute,
      ),
    ];
  }
  if (gate.whichKind() == Gate_Kind.profile) {
    final id = gate.profile.profileId;
    return [
      AlarmClauseDraft(
        role: AlarmRole.quietWhile,
        kind: AlarmClauseKind.profile,
        profileId: id,
        profileLabel: _profileTitle(id, profiles),
      ),
    ];
  }
  return const [];
}

String _signalLabel(SignalGate signal, List<AlarmSignalChoice> signals) {
  for (final choice in signals) {
    if (choice.extensionId == signal.extensionId &&
        choice.id == signal.signalId &&
        choice.label.isNotEmpty) {
      return choice.label;
    }
  }
  return 'that signal';
}

String _profileTitle(String id, Map<String, String> profiles) {
  final title = profiles[id];
  if (title == null || title.isEmpty) return 'Untitled profile';
  return title;
}

bool _isApp(SelectorRef selector) {
  return selector.kind == 'app' && selector.key.isNotEmpty;
}

RuleTarget _target(
  SelectorRef selector, {
  Map<String, Uint8List> icons = const {},
}) {
  return RuleTarget(
    name: selector.label.isEmpty ? selector.key : selector.label,
    package: selector.key,
    kind: selector.kind.isEmpty ? 'app' : selector.kind,
    extensionId: selector.extensionId.isEmpty
        ? 'lockin.builtin.apps'
        : selector.extensionId,
    icon: PopularTargets.iconFor(selector.key),
    image: lookupAppIcon(icons, selector.key),
  );
}

String _targetKey(RuleTarget target) {
  return target.package.isEmpty ? target.name : target.package;
}

Set<int> _days(WeeklyWindow window) {
  final parsed = dayIndexes(window.days);
  if (parsed.isEmpty) return {0, 1, 2, 3, 4, 5, 6};
  return parsed;
}

String? _clauseRefusal(AlarmClauseDraft clause) {
  if (clause.kind == AlarmClauseKind.window &&
      clause.role == AlarmRole.quietWhile &&
      clause.days.isEmpty) {
    return 'This alarm was not saved. Pick at least one day for the quiet window.';
  }
  if (clause.kind == AlarmClauseKind.profile && clause.profileId.isEmpty) {
    return 'This alarm was not saved. Pick the profile that stops it.';
  }
  if (clause.kind == AlarmClauseKind.signalDone && clause.signalId.isEmpty) {
    return 'This alarm was not saved. Pick the signal it waits for.';
  }
  if (clause.kind == AlarmClauseKind.quotaReached &&
      clause.targets.every((target) => _targetKey(target).isEmpty)) {
    return 'This alarm was not saved. Pick the app it waits for.';
  }
  if (clause.kind == AlarmClauseKind.appOpen &&
      clause.targets.every((target) => _targetKey(target).isEmpty)) {
    return 'This alarm was not saved. Pick an app that keeps it quiet.';
  }
  return null;
}
