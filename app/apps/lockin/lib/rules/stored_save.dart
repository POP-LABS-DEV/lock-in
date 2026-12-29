import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../rule_save.dart';
import 'calendar_gate.dart';
import 'driving_gate.dart';
import 'health_connect_gate.dart';
import 'wearable_gate.dart';
import 'days.dart';
import 'save_flow.dart';

/// Manual save of a flow loaded from storage.
///
/// Starts from [stored]. A field the Basic form can show is patched when the
/// draft changes it. A field the form cannot show stays on the message.
Flow flowFromStored(Flow stored, RuleDraft edited) {
  final flow = stored.deepCopy();
  final loaded = draftFromFlow(stored);
  if (edited.summary != loaded.summary || edited.title != loaded.title) {
    flow
      ..title = edited.title.isEmpty ? edited.summary : edited.title
      ..summary = edited.summary;
  }
  if (edited.enabled != loaded.enabled) {
    flow.enabled = edited.enabled;
  }
  _patchListedApps(flow, edited);
  _patchOtherSelects(flow, edited);
  _patchDomainExceptions(flow, edited, loaded);
  _patchSocialExceptions(flow, edited, loaded);
  if (edited.everythingMode != loaded.everythingMode ||
      edited.domainAllowlistMode != loaded.domainAllowlistMode ||
      !_sameStrings(
        [for (final app in edited.appExclusions) app.package],
        [for (final app in loaded.appExclusions) app.package],
      )) {
    if (edited.everythingMode) {
      writeEverythingScope(flow, edited);
    } else if (edited.domainAllowlistMode) {
      flow.exceptions.removeWhere(isEverythingException);
      flow.selectMode = SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED;
      flow.universe = TargetUniverse(
        domain: UniverseDomain.UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS,
      );
    } else {
      flow.exceptions.removeWhere(isEverythingException);
      if (flow.hasUniverse() &&
          (flow.universe.domain ==
                  UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS ||
              flow.universe.domain ==
                  UniverseDomain.UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS)) {
        flow.selectMode = SelectMode.SELECT_MODE_LISTED;
        flow.clearUniverse();
      }
    }
  }
  _patchAction(flow, edited);
  _patchLater(flow, edited, loaded);
  _patchLockout(flow, edited, loaded);
  _patchGate(flow, edited, loaded);
  if (edited.removedChild >= 0) _removeChild(flow, edited.removedChild);
  if (edited.wrapNotAt >= 0) _wrapNot(flow, edited.wrapNotAt);
  if (edited.childOrder.isNotEmpty) {
    _reorderChildren(flow, edited.childOrder);
  }
  if (edited.duplicateQuota) appendQuotaSibling(flow);
  _appendAdditions(flow, edited.additions);
  _patchScalars(flow, edited, loaded);
  if (flow.screenWatch &&
      flow.selects.isEmpty &&
      flow.selectMode == SelectMode.SELECT_MODE_UNSPECIFIED) {
    flow.selectMode = SelectMode.SELECT_MODE_LISTED;
  }
  return flow;
}

/// False when the When chips cannot show this gate without dropping part of it.
bool storedWhenEditable(Flow flow) {
  if (!flow.hasGate()) return true;
  return _kind(flow.gate) != _Kind.opaque;
}

bool _isSocialAppFlow(Flow flow) {
  return flow.selects.any(
        (s) => s.extensionId.startsWith('lock-in.extension.social.'),
      ) ||
      flow.exceptions.any(
        (e) => e.extensionId.startsWith('lock-in.extension.social.'),
      );
}

/// An action the Launch and Close tiles must not present as the current choice.
///
/// Null when the first step is already an editable phone action (launch, close,
/// notify, a social-app hide/redirect step, or a legacy stop-media-only step).
String? storedHeldAction(Flow flow) {
  if (flow.respond.steps.isEmpty) return 'held';
  final step = flow.respond.steps.first;
  if (step.hasWarn()) return null;
  if (step.hasReflect()) return 'reflect';
  if (step.hasDelay()) return 'delay';
  if (step.hasHideSurface()) return _isSocialAppFlow(flow) ? null : 'hide';
  if (step.hasRedirect()) return _isSocialAppFlow(flow) ? null : 'redirect';
  if (step.hasDisplayFilter()) return 'suspend';
  if (step.hasBlock()) return null;
  // Legacy StopMediaAction cleared the block oneof; unlock so save can repair.
  if (step.hasStopMedia()) return null;
  return 'held';
}

/// The later-step chips can show this ladder: one launch or close, plus an
/// optional second launch or close.
bool storedLaterEditable(Flow flow) {
  final steps = flow.respond.steps;
  if (steps.isEmpty || steps.length > 2) return false;
  if (!_phoneBlock(steps.first)) return false;
  if (steps.length == 1) return true;
  return _phoneBlock(steps[1]);
}

/// The stay-blocked chips have a launch or close step they can write.
bool storedLockoutEditable(Flow flow) {
  for (final step in flow.respond.steps) {
    if (_lockoutBlock(step)) return true;
  }
  return false;
}

/// Signal rows the fact section cannot edit without dropping a key or a type.
Set<String> storedLockedSignals(Flow flow) {
  if (!flow.hasGate()) return const {};
  final locked = <String>{};
  void walk(Gate gate) {
    if (extractLychnikonGate(gate) != null ||
        extractHealthConnectGate(gate) != null ||
        extractWearableGate(gate) != null ||
        extractCalendarGate(gate) != null ||
        extractDrivingGate(gate) != null) {
      return;
    }
    switch (gate.whichKind()) {
      case Gate_Kind.signal:
        final signal = gate.signal;
        if (signal.key.isNotEmpty || !_signalRepresentable(signal)) {
          locked.add('${signal.extensionId}\n${signal.signalId}');
        }
      case Gate_Kind.all:
        for (final child in gate.all.gates) {
          walk(child);
        }
      case Gate_Kind.any:
        for (final child in gate.any.gates) {
          walk(child);
        }
      case Gate_Kind.negate:
        walk(gate.negate);
      default:
        break;
    }
  }

  walk(flow.gate);
  return locked;
}

enum _Kind { always, schedule, quota, cooldown, opaque }

_Kind _kind(Gate gate) {
  if (extractLychnikonGate(gate) != null ||
      extractHealthConnectGate(gate) != null ||
      extractWearableGate(gate) != null ||
      extractCalendarGate(gate) != null ||
      extractDrivingGate(gate) != null) {
    return _Kind.always;
  }
  switch (gate.whichKind()) {
    case Gate_Kind.schedule:
      return gate.schedule.windows.length <= 1 ? _Kind.schedule : _Kind.opaque;
    case Gate_Kind.quota:
      return _Kind.quota;
    case Gate_Kind.cooldown:
      return _Kind.cooldown;
    case Gate_Kind.signal:
      return _signalRepresentable(gate.signal) ? _Kind.always : _Kind.opaque;
    case Gate_Kind.all:
      return _allKind(gate);
    default:
      return _Kind.opaque;
  }
}

_Kind _allKind(Gate gate) {
  var kind = _Kind.always;
  for (final child in gate.all.gates) {
    if (extractLychnikonGate(child) != null ||
        extractHealthConnectGate(child) != null ||
        extractWearableGate(child) != null ||
        extractCalendarGate(child) != null ||
        extractDrivingGate(child) != null) {
      continue;
    }
    if (child.whichKind() == Gate_Kind.signal) {
      if (!_signalRepresentable(child.signal)) return _Kind.opaque;
      continue;
    }
    if (child.whichKind() != Gate_Kind.schedule &&
        child.whichKind() != Gate_Kind.quota &&
        child.whichKind() != Gate_Kind.cooldown) {
      return _Kind.opaque;
    }
    final childKind = _kind(child);
    if (childKind == _Kind.opaque || kind != _Kind.always) return _Kind.opaque;
    kind = childKind;
  }
  return kind;
}

void _patchAction(Flow flow, RuleDraft edited) {
  if (flow.respond.steps.isEmpty) return;
  final step = flow.respond.steps.first;
  if (step.hasReflect() || step.hasDelay() || step.hasDisplayFilter()) return;
  final social = _isSocialAppFlow(flow);
  if ((step.hasHideSurface() || step.hasRedirect()) && !social) {
    return;
  }
  final editable =
      step.hasBlock() ||
      step.hasWarn() ||
      step.hasStopMedia() ||
      (social && (step.hasHideSurface() || step.hasRedirect()));
  if (!editable) return;
  final stored = step.hasHideSurface()
      ? 'hide'
      : step.hasRedirect()
      ? 'redirect'
      : step.hasWarn()
      ? 'notify'
      : step.hasBlock() &&
            (step.block.dismiss || step.explanation.detail == 'close')
      ? 'close'
      : 'launch';
  if (edited.action == 'hide' && social) {
    if (stored != 'hide') step.hideSurface = HideSurfaceAction();
    if (step.hasExplanation()) step.explanation.detail = edited.action;
    return;
  }
  if (edited.action == 'redirect' && social) {
    final socialTarget = edited.targets
        .where((t) => t.extensionId.startsWith('lock-in.extension.social.'))
        .firstOrNull;
    final extId = edited.redirectExtensionId.isNotEmpty
        ? edited.redirectExtensionId
        : (socialTarget?.extensionId ?? '');
    final key = edited.redirectSurfaceKey.isNotEmpty
        ? edited.redirectSurfaceKey
        : 'direct';
    final label = edited.redirectName.isNotEmpty ? edited.redirectName : key;
    step.redirect = RedirectAction(
      target: SelectorRef(
        extensionId: extId,
        kind: 'surface',
        key: key,
        label: label,
      ),
    );
    if (step.hasExplanation()) step.explanation.detail = edited.action;
    return;
  }
  if (edited.action == 'notify') {
    if (stored == 'notify') return;
    step.warn = WarnAction();
    if (step.hasExplanation()) step.explanation.detail = edited.action;
    return;
  }
  if (edited.action != 'launch' && edited.action != 'close') return;
  if (edited.action == stored && step.hasBlock()) {
    _writeBlockMedia(step.block, edited);
    return;
  }
  step.block = _phoneBlockAction(edited, dismiss: edited.action == 'close');
  if (step.hasExplanation()) {
    step.explanation.detail = edited.action;
  }
}

void _patchLater(Flow flow, RuleDraft edited, RuleDraft loaded) {
  if (!storedLaterEditable(flow)) return;
  if (edited.laterAction == loaded.laterAction &&
      edited.laterAfter == loaded.laterAfter &&
      edited.stopMedia == loaded.stopMedia &&
      edited.abandonAudioFocus == loaded.abandonAudioFocus &&
      edited.suspendPackage == loaded.suspendPackage &&
      edited.lockoutRestOfDay == loaded.lockoutRestOfDay) {
    return;
  }
  final steps = flow.respond.steps;
  final next =
      edited.laterAction == 'launch' ||
          edited.laterAction == 'close' ||
          edited.laterAction == 'suspend'
      ? edited.laterAction
      : '';
  // Only "Stay with the first" removes the later step. A second launch is
  // still a later step when the first step is already launch.
  if (next.isEmpty) {
    if (steps.length > 1) steps.removeAt(1);
    return;
  }
  final from = edited.laterAfter < 2 ? 2 : edited.laterAfter;
  if (steps.length == 1) {
    steps.add(
      _laterStep(
        next,
        from,
        edited.lockoutMinutes,
        suspendPackage: next == 'suspend' || edited.suspendPackage,
        lockoutRestOfDay: edited.lockoutRestOfDay,
        stopMedia: edited.stopMedia,
        abandonAudioFocus: edited.abandonAudioFocus,
      ),
    );
    return;
  }
  final step = steps[1];
  step.fromAttempt = from;
  if (edited.laterAction == loaded.laterAction &&
      edited.suspendPackage == loaded.suspendPackage &&
      edited.lockoutRestOfDay == loaded.lockoutRestOfDay &&
      edited.lockoutMinutes == loaded.lockoutMinutes &&
      edited.stopMedia == loaded.stopMedia &&
      edited.abandonAudioFocus == loaded.abandonAudioFocus) {
    return;
  }
  step.block = BlockAction(
    dismiss: next == 'close',
    lockoutMinutes: edited.lockoutMinutes,
    suspendPackage: next == 'suspend' || edited.suspendPackage,
    lockoutRestOfDay: edited.lockoutRestOfDay,
    stopMedia: edited.stopMedia,
    abandonAudioFocus: edited.abandonAudioFocus,
  );
  if (step.hasExplanation()) {
    step.explanation.detail = next;
  } else {
    step.explanation = Explanation(detail: next);
  }
}

void _patchLockout(Flow flow, RuleDraft edited, RuleDraft loaded) {
  if (!storedLockoutEditable(flow)) return;
  if (edited.lockoutMinutes == loaded.lockoutMinutes &&
      edited.suspendPackage == loaded.suspendPackage &&
      edited.lockoutRestOfDay == loaded.lockoutRestOfDay) {
    return;
  }
  for (final step in flow.respond.steps) {
    if (!_lockoutBlock(step)) continue;
    step.block.lockoutMinutes = edited.lockoutMinutes;
    step.block.suspendPackage =
        _phoneActionName(step) == 'suspend' || edited.suspendPackage;
    step.block.lockoutRestOfDay = edited.lockoutRestOfDay;
  }
}

void _patchScalars(Flow flow, RuleDraft edited, RuleDraft loaded) {
  if (edited.intention != loaded.intention) {
    if (edited.intention.trim().isEmpty) {
      flow.clearIntention();
    } else {
      flow.intention = Intention(instead: edited.intention.trim());
    }
  }
  if (edited.buddy != loaded.buddy) flow.buddyVisible = edited.buddy;
  if (edited.profileId != loaded.profileId) flow.profileId = edited.profileId;
  if (edited.blockAtDns != loaded.blockAtDns) {
    flow.blockAtDns = edited.blockAtDns;
  }
  if (edited.screenWatch != loaded.screenWatch) {
    flow.screenWatch = edited.screenWatch;
  }
  if (edited.screenWatch) {
    if (edited.sampleIntervalMs != loaded.sampleIntervalMs) {
      flow.sampleIntervalMs = edited.sampleIntervalMs;
    }
    if (edited.falconsLine != loaded.falconsLine) {
      if (edited.falconsLine != null) {
        flow.falconsLine = edited.falconsLine!;
      } else {
        flow.clearFalconsLine();
      }
    }
    if (edited.fiveClassLine != loaded.fiveClassLine) {
      if (edited.fiveClassLine != null) {
        flow.fiveClassLine = edited.fiveClassLine!;
      } else {
        flow.clearFiveClassLine();
      }
    }
    flow.selects.removeWhere(
      (s) => s.extensionId == 'lockin.builtin.detect' && s.kind == 'category',
    );
    for (final catId in edited.visionCategories) {
      if (catId != 'adult') {
        flow.selects.add(
          SelectorRef(
            extensionId: 'lockin.builtin.detect',
            kind: 'category',
            key: catId,
            label: catId,
          ),
        );
      }
    }
    for (final app in edited.visionAppBlacklist) {
      if (!flow.exceptions.any(
        (s) =>
            s.extensionId == 'lockin.builtin.apps' &&
            s.kind == 'app' &&
            s.key == app,
      )) {
        flow.exceptions.add(
          SelectorRef(
            extensionId: 'lockin.builtin.apps',
            kind: 'app',
            key: app,
            label: app,
          ),
        );
      }
    }
  }

  // Keyword blocking selector — independent of screenWatch so keyword-only
  // rules always persist edits instead of being skipped or stripped.
  final keywordChanged =
      !_sameStrings(edited.keywords, loaded.keywords) ||
      edited.keywordScanScope != loaded.keywordScanScope ||
      !_sameStrings(edited.keywordScanApps, loaded.keywordScanApps) ||
      !_sameStrings(edited.keywordExemptApps, loaded.keywordExemptApps) ||
      edited.keywords.isNotEmpty != flow.selects.any(isKeywordSelector);
  if (keywordChanged) {
    // The legacy draft cannot represent distinct keyword lists or choose a
    // browser response. Editing its words must not change the saved mode.
    final lists = flow.selects.where(isKeywordSelector).toList();
    if (lists.length > 1) {
      throw UnsupportedError(
        'Use Advanced Flow to edit separate keyword lists.',
      );
    }
    final previous = lists.map(keywordParamsOf).firstOrNull;
    flow.selects.removeWhere(isKeywordSelector);
    if (edited.keywords.isNotEmpty) {
      flow.selects.add(
        keywordSelectorRef(
          KeywordSelectorParams(
            keywords: edited.keywords,
            scanScope: edited.keywordScanScope,
            scanPackages: edited.keywordScanApps,
            exemptPackages: edited.keywordExemptApps,
            browserEnforcement: previous?.browserEnforcement,
          ),
        ),
      );
    }
  }
}

ResponseStep _laterStep(
  String action,
  int fromAttempt,
  int lockoutMinutes, {
  bool suspendPackage = false,
  bool lockoutRestOfDay = false,
  bool stopMedia = false,
  bool abandonAudioFocus = false,
}) {
  return ResponseStep(
    fromAttempt: fromAttempt,
    explanation: Explanation(detail: action),
    block: BlockAction(
      dismiss: action == 'close',
      lockoutMinutes: lockoutMinutes,
      suspendPackage: suspendPackage,
      lockoutRestOfDay: lockoutRestOfDay,
      stopMedia: stopMedia,
      abandonAudioFocus: abandonAudioFocus,
    ),
  );
}

BlockAction _phoneBlockAction(RuleDraft edited, {required bool dismiss}) {
  return BlockAction(
    dismiss: dismiss,
    lockoutMinutes: edited.lockoutMinutes,
    suspendPackage: edited.suspendPackage,
    lockoutRestOfDay: edited.lockoutRestOfDay,
    stopMedia: edited.stopMedia,
    abandonAudioFocus: edited.abandonAudioFocus,
  );
}

void _writeBlockMedia(BlockAction block, RuleDraft edited) {
  block.stopMedia = edited.stopMedia;
  block.abandonAudioFocus = edited.abandonAudioFocus;
}

bool _phoneBlock(ResponseStep step) => step.hasBlock();

String? _phoneActionName(ResponseStep step) {
  if (!step.hasBlock()) return null;
  if (step.block.dismiss || step.explanation.detail == 'close') return 'close';
  if (step.explanation.detail == 'suspend') return 'suspend';
  return 'launch';
}

bool _lockoutBlock(ResponseStep step) {
  final name = _phoneActionName(step);
  return name == 'launch' || name == 'suspend' || name == 'close';
}

void _patchGate(Flow flow, RuleDraft edited, RuleDraft loaded) {
  if (!storedWhenEditable(flow)) {
    _patchShownSchedule(flow, edited, loaded);
    _patchQuota(flow, edited, loaded);
    _touchSignals(flow, edited);
    return;
  }
  if (edited.when != loaded.when) {
    _install(flow, _whenFromDraft(edited), edited);
    return;
  }
  switch (edited.when) {
    case 1:
      _patchShownSchedule(flow, edited, loaded);
    case 2:
      _patchQuota(flow, edited, loaded);
    case 3:
      _patchCooldown(flow, edited, loaded);
    default:
      break;
  }
  if (_sameClauses(edited.signals, loaded.signals) &&
      _sameLychnikon(edited, loaded) &&
      sameHealthConnect(edited, loaded) &&
      sameWearable(edited, loaded) &&
      sameCalendar(edited, loaded)) {
    return;
  }
  if (_signalsPlain(flow)) {
    _install(flow, _whenCopy(flow), edited);
    return;
  }
  _touchSignals(flow, edited);
}

bool _sameLychnikon(RuleDraft left, RuleDraft right) {
  return left.lychnikonPenaltyEnabled == right.lychnikonPenaltyEnabled &&
      left.lychnikonPenaltyDays == right.lychnikonPenaltyDays &&
      left.lychnikonFailClosed == right.lychnikonFailClosed &&
      left.lychnikonRoutines.length == right.lychnikonRoutines.length &&
      left.lychnikonRoutines.containsAll(right.lychnikonRoutines);
}

void _removeChild(Flow flow, int index) {
  removeGateChild(flow, index);
}

void _reorderChildren(Flow flow, List<int> order) {
  reorderGateChildren(flow, order);
}

void _wrapNot(Flow flow, int index) {
  wrapGateNot(flow, index);
}

void _appendAdditions(Flow flow, List<GateAddition> additions) {
  appendGateAdditions(flow, additions);
}

void _patchQuota(Flow flow, RuleDraft edited, RuleDraft loaded) {
  if (edited.limitMinutes == loaded.limitMinutes || !flow.hasGate()) return;
  final quota = _liveQuota(flow.gate);
  if (quota == null) return;
  quota.limit = Int64(edited.limitMinutes);
}

void _patchCooldown(Flow flow, RuleDraft edited, RuleDraft loaded) {
  if (!flow.hasGate()) return;
  final cooldown = _liveCooldown(flow.gate);
  if (cooldown == null) return;
  if (edited.useMinutes != loaded.useMinutes) {
    cooldown.useMinutes = edited.useMinutes;
  }
  if (edited.restMinutes != loaded.restMinutes) {
    cooldown.waitMinutes = edited.restMinutes;
  }
}

QuotaGate? _liveQuota(Gate gate) {
  switch (gate.whichKind()) {
    case Gate_Kind.quota:
      return gate.quota;
    case Gate_Kind.all:
      for (final child in gate.all.gates) {
        if (child.whichKind() == Gate_Kind.quota) return child.quota;
      }
      return null;
    default:
      return null;
  }
}

CooldownGate? _liveCooldown(Gate gate) {
  switch (gate.whichKind()) {
    case Gate_Kind.cooldown:
      return gate.cooldown;
    case Gate_Kind.all:
      for (final child in gate.all.gates) {
        if (child.whichKind() == Gate_Kind.cooldown) return child.cooldown;
      }
      return null;
    default:
      return null;
  }
}

Gate? _whenCopy(Flow flow) {
  if (!flow.hasGate()) return null;
  return _copyWhen(flow.gate);
}

Gate? _copyWhen(Gate gate) {
  switch (gate.whichKind()) {
    case Gate_Kind.schedule:
    case Gate_Kind.quota:
    case Gate_Kind.cooldown:
      return gate.deepCopy();
    case Gate_Kind.all:
      for (final child in gate.all.gates) {
        switch (child.whichKind()) {
          case Gate_Kind.schedule:
          case Gate_Kind.quota:
          case Gate_Kind.cooldown:
            return child.deepCopy();
          default:
            break;
        }
      }
      return null;
    default:
      return null;
  }
}

Gate? _whenFromDraft(RuleDraft draft) {
  switch (draft.when) {
    case 0:
      return null;
    case 2:
      return Gate(
        quota: QuotaGate(
          metric: QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
          window: QuotaWindow.QUOTA_WINDOW_DAY,
          limit: Int64(draft.limitMinutes),
          direction: QuotaDirection.QUOTA_DIRECTION_REACHED,
        ),
      );
    case 3:
      return Gate(
        cooldown: CooldownGate(
          useMinutes: draft.useMinutes,
          waitMinutes: draft.restMinutes,
        ),
      );
    default:
      return Gate(
        schedule: ScheduleGate(
          windows: [
            WeeklyWindow(
              days: dayValues(draft.days),
              startMinute: draft.startMinute,
              endMinute: draft.endMinute,
            ),
          ],
        ),
      );
  }
}

void _install(Flow flow, Gate? when, RuleDraft draft) {
  final lychnikon = lychnikonGateFromDraft(draft);
  final health = healthConnectGateFromDraft(draft);
  final wearable = wearableGateFromDraft(draft);
  final calendar = calendarGateFromDraft(draft);
  final driving = drivingGateFromDraft(draft);
  final parts = <Gate>[
    ?when,
    ?lychnikon,
    ?health,
    ?wearable,
    ?calendar,
    ?driving,
    for (final clause in draft.signals) _clauseGate(clause),
  ];
  if (parts.isEmpty) {
    flow.clearGate();
    return;
  }
  if (parts.length == 1) {
    flow.gate = parts.single;
    return;
  }
  flow.gate = Gate(all: GateList(gates: parts));
}

bool _signalsPlain(Flow flow) {
  if (!flow.hasGate()) return true;
  var plain = true;
  void walk(Gate gate) {
    if (extractLychnikonGate(gate) != null ||
        extractHealthConnectGate(gate) != null ||
        extractWearableGate(gate) != null ||
        extractCalendarGate(gate) != null ||
        extractDrivingGate(gate) != null) {
      return;
    }
    switch (gate.whichKind()) {
      case Gate_Kind.signal:
        if (!_signalRepresentable(gate.signal)) plain = false;
      case Gate_Kind.all:
        for (final child in gate.all.gates) {
          walk(child);
        }
      case Gate_Kind.any:
        for (final child in gate.any.gates) {
          walk(child);
        }
      case Gate_Kind.negate:
        walk(gate.negate);
      default:
        break;
    }
  }

  walk(flow.gate);
  return plain;
}

void _touchSignals(Flow flow, RuleDraft edited) {
  if (!flow.hasGate()) return;
  final byId = {
    for (final clause in edited.signals)
      '${clause.extensionId}\n${clause.signalId}': clause,
  };
  _eachGate(flow.gate, (gate) {
    if (gate.whichKind() != Gate_Kind.signal) return;
    final signal = gate.signal;
    if (!_signalRepresentable(signal)) return;
    final clause = byId['${signal.extensionId}\n${signal.signalId}'];
    if (clause == null || _sameSignal(signal, clause)) return;
    signal.comparison = _comparison(clause);
    signal.whenMissing = clause.whenMissing;
  });
}

void _eachGate(Gate gate, void Function(Gate gate) visit) {
  visit(gate);
  switch (gate.whichKind()) {
    case Gate_Kind.all:
      for (final child in gate.all.gates) {
        _eachGate(child, visit);
      }
    case Gate_Kind.any:
      for (final child in gate.any.gates) {
        _eachGate(child, visit);
      }
    case Gate_Kind.negate:
      _eachGate(gate.negate, visit);
    default:
      break;
  }
}

bool _signalRepresentable(SignalGate gate) {
  if (gate.key.isNotEmpty) return false;
  if (!gate.hasComparison() || !gate.comparison.hasOperand()) return false;
  final kind = gate.comparison.operand.whichKind();
  return kind != Value_Kind.notSet;
}

bool _sameSignal(SignalGate gate, RuleSignalClause clause) {
  if (gate.whenMissing != clause.whenMissing) return false;
  if (!gate.hasComparison() || !gate.comparison.hasOperand()) return false;
  final comparison = gate.comparison;
  if (comparison.op != _protoOp(clause.op)) return false;
  final value = _valueOf(clause);
  final operand = comparison.operand;
  if (value.whichKind() != operand.whichKind()) return false;
  switch (value.whichKind()) {
    case Value_Kind.boolValue:
      return operand.boolValue == clause.boolValue;
    case Value_Kind.intValue:
      return operand.intValue.toInt() == clause.intValue;
    case Value_Kind.doubleValue:
      return operand.doubleValue == clause.doubleValue;
    case Value_Kind.stringValue:
      return operand.stringValue == clause.stringValue;
    default:
      return false;
  }
}

bool _sameClauses(List<RuleSignalClause> left, List<RuleSignalClause> right) {
  if (left.length != right.length) return false;
  for (var i = 0; i < left.length; i++) {
    final a = left[i];
    final b = right[i];
    if (a.extensionId != b.extensionId ||
        a.signalId != b.signalId ||
        a.key != b.key ||
        a.valueType != b.valueType ||
        a.number != b.number ||
        a.op != b.op ||
        a.boolValue != b.boolValue ||
        a.intValue != b.intValue ||
        a.stringValue != b.stringValue ||
        a.doubleValue != b.doubleValue ||
        a.whenMissing != b.whenMissing) {
      return false;
    }
  }
  return true;
}

Gate _clauseGate(RuleSignalClause clause) {
  return Gate(
    signal: SignalGate(
      extensionId: clause.extensionId,
      signalId: clause.signalId,
      key: clause.key,
      comparison: _comparison(clause),
      whenMissing: clause.whenMissing,
    ),
  );
}

Comparison _comparison(RuleSignalClause clause) {
  return Comparison(op: _protoOp(clause.op), operand: _valueOf(clause));
}

Value _valueOf(RuleSignalClause clause) {
  final type = clause.valueType;
  if (type == RuleSignalValueType.stringValue) {
    return Value(stringValue: clause.stringValue);
  }
  if (type == RuleSignalValueType.doubleValue) {
    return Value(doubleValue: clause.doubleValue);
  }
  if (type == RuleSignalValueType.intValue) {
    return Value(intValue: Int64(clause.intValue));
  }
  if (type == RuleSignalValueType.boolValue) {
    return Value(boolValue: clause.boolValue);
  }
  if (clause.number) {
    return Value(intValue: Int64(clause.intValue));
  }
  return Value(boolValue: clause.boolValue);
}

ComparisonOp _protoOp(RuleSignalOp op) {
  return switch (op) {
    RuleSignalOp.eq => ComparisonOp.COMPARISON_OP_EQ,
    RuleSignalOp.ne => ComparisonOp.COMPARISON_OP_NE,
    RuleSignalOp.lt => ComparisonOp.COMPARISON_OP_LT,
    RuleSignalOp.le => ComparisonOp.COMPARISON_OP_LE,
    RuleSignalOp.gt => ComparisonOp.COMPARISON_OP_GT,
    RuleSignalOp.ge => ComparisonOp.COMPARISON_OP_GE,
    RuleSignalOp.contains => ComparisonOp.COMPARISON_OP_CONTAINS,
  };
}

void _patchListedApps(Flow flow, RuleDraft edited) {
  final next = _draftAppKeys(edited);
  final current = [
    for (final select in flow.selects)
      if (_listedAppSelect(select)) select.key,
  ];
  if (_sameStrings(next, current)) return;

  final kept = <SelectorRef>[
    for (final select in flow.selects)
      if (!_listedAppSelect(select)) select.deepCopy(),
  ];
  final byKey = <String, SelectorRef>{
    for (final select in flow.selects)
      if (_listedAppSelect(select)) select.key: select,
  };
  final apps = <SelectorRef>[];
  for (final target in edited.targets) {
    if (!_listedAppTarget(target)) continue;
    final key = target.package.isEmpty ? target.name : target.package;
    final existing = byKey[key];
    if (existing != null) {
      apps.add(existing.deepCopy());
    } else {
      apps.add(
        SelectorRef(
          extensionId: target.extensionId.isNotEmpty
              ? target.extensionId
              : appsExtensionId,
          kind: 'app',
          key: key,
          label: target.name,
        ),
      );
    }
  }
  flow.selects
    ..clear()
    ..addAll([...apps, ...kept]);
}

bool _isManagedOutsideTargets(SelectorRef select) {
  return isKeywordSelector(select) ||
      (select.extensionId == 'lockin.builtin.detect' &&
          select.kind == 'category');
}

void _patchOtherSelects(Flow flow, RuleDraft edited) {
  final next = [
    for (final target in edited.targets)
      if (!_listedAppTarget(target)) target,
  ];
  final current = [
    for (final select in flow.selects)
      if (!_listedAppSelect(select) && !_isManagedOutsideTargets(select))
        select,
  ];
  if (_sameTargets(next, current)) return;

  final rebuilt = <SelectorRef>[];
  for (final target in next) {
    final existing = _matchSelect(current, target);
    rebuilt.add(selectorFromTarget(target, base: existing));
  }
  final apps = [
    for (final select in flow.selects)
      if (_listedAppSelect(select)) select.deepCopy(),
  ];
  final keptManaged = [
    for (final select in flow.selects)
      if (_isManagedOutsideTargets(select)) select.deepCopy(),
  ];
  flow.selects
    ..clear()
    ..addAll([...apps, ...rebuilt, ...keptManaged]);
}

void _patchDomainExceptions(Flow flow, RuleDraft edited, RuleDraft loaded) {
  if (_sameStrings(
    [for (final e in edited.domainExceptions) _targetKey(e)],
    [for (final e in loaded.domainExceptions) _targetKey(e)],
  )) {
    return;
  }
  flow.exceptions.removeWhere(isHostException);
  for (final ex in edited.domainExceptions) {
    final selector = selectorFromTarget(
      RuleTarget(
        name: ex.name,
        package: ex.package,
        detail: ex.detail,
        kind: 'host',
        extensionId: webExtensionId,
      ),
    );
    if (!flow.exceptions.any(
      (existing) =>
          existing.extensionId == selector.extensionId &&
          existing.kind == selector.kind &&
          existing.key == selector.key &&
          existing.params['path'] == selector.params['path'],
    )) {
      flow.exceptions.add(selector);
    }
  }
}

void _patchSocialExceptions(Flow flow, RuleDraft edited, RuleDraft loaded) {
  List<String> keys(List<RuleTarget> list) => [
    for (final e in list)
      '${e.extensionId}|${e.kind}|${_targetKey(e).toLowerCase()}',
  ];
  if (_sameStrings(
    keys(edited.socialAppExceptions),
    keys(loaded.socialAppExceptions),
  )) {
    return;
  }
  flow.exceptions.removeWhere(isSocialException);
  for (final ex in edited.socialAppExceptions) {
    final selector = selectorFromTarget(ex);
    if (!flow.exceptions.any(
      (existing) =>
          existing.extensionId == selector.extensionId &&
          existing.kind == selector.kind &&
          existing.key.toLowerCase() == selector.key.toLowerCase(),
    )) {
      flow.exceptions.add(selector);
    }
  }
}

SelectorRef? _matchSelect(List<SelectorRef> current, RuleTarget target) {
  final kind = target.kind.isEmpty ? 'app' : target.kind;
  final key = _targetKey(target);
  for (final select in current) {
    if (select.extensionId == target.extensionId &&
        select.kind == kind &&
        hostTargetKey(select) == key) {
      return select;
    }
  }
  for (final select in current) {
    if (select.extensionId == target.extensionId && select.kind == kind) {
      return select;
    }
  }
  return null;
}

bool _sameTargets(List<RuleTarget> targets, List<SelectorRef> selects) {
  if (targets.length != selects.length) return false;
  for (var i = 0; i < targets.length; i++) {
    final target = targets[i];
    final select = selects[i];
    final kind = target.kind.isEmpty ? 'app' : target.kind;
    final storedKind = select.kind.isEmpty ? 'app' : select.kind;
    if (_targetKey(target) != hostTargetKey(select) ||
        kind != storedKind ||
        target.extensionId != select.extensionId) {
      return false;
    }
  }
  return true;
}

String _targetKey(RuleTarget target) =>
    target.package.isEmpty ? target.name : target.package;

void _patchShownSchedule(Flow flow, RuleDraft edited, RuleDraft loaded) {
  if (!flow.hasGate()) return;
  final window = _shownWindow(flow.gate);
  if (window == null) return;
  final timeChanged =
      edited.startMinute != loaded.startMinute ||
      edited.endMinute != loaded.endMinute;
  final daysChanged = !_sameDays(edited.days, loaded.days);
  if (!timeChanged && !daysChanged) return;
  if (timeChanged) {
    window.startMinute = edited.startMinute;
    window.endMinute = edited.endMinute;
  }
  // An empty stored list is shown as every day. That display is not an edit.
  if (daysChanged && !(window.days.isEmpty && _everyDay(edited.days))) {
    window.days
      ..clear()
      ..addAll(dayValues(edited.days));
  }
}

WeeklyWindow? _shownWindow(Gate gate) {
  switch (gate.whichKind()) {
    case Gate_Kind.all:
      for (final child in gate.all.gates) {
        final found = _shownWindow(child);
        if (found != null) return found;
      }
      return null;
    case Gate_Kind.any:
      for (final child in gate.any.gates) {
        final found = _shownWindow(child);
        if (found != null) return found;
      }
      return null;
    case Gate_Kind.schedule:
      if (gate.schedule.windows.isEmpty) return null;
      return gate.schedule.windows.first;
    default:
      return null;
  }
}

List<String> _draftAppKeys(RuleDraft draft) => [
  for (final target in draft.targets)
    if (_listedAppTarget(target))
      target.package.isEmpty ? target.name : target.package,
];

bool _listedAppTarget(RuleTarget target) {
  final id = target.extensionId;
  if (id.isNotEmpty && id != appsExtensionId) return false;
  final kind = target.kind.isEmpty ? 'app' : target.kind;
  return kind == 'app';
}

bool _listedAppSelect(SelectorRef select) {
  final id = select.extensionId;
  if (id.isNotEmpty && id != appsExtensionId) return false;
  final kind = select.kind.isEmpty ? 'app' : select.kind;
  return kind == 'app';
}

bool _sameStrings(List<String> left, List<String> right) {
  if (left.length != right.length) return false;
  for (var i = 0; i < left.length; i++) {
    if (left[i] != right[i]) return false;
  }
  return true;
}

bool _sameDays(Set<int> left, Set<int> right) =>
    left.length == right.length && left.containsAll(right);

bool _everyDay(Set<int> days) =>
    days.length == 7 && days.containsAll(const {0, 1, 2, 3, 4, 5, 6});
