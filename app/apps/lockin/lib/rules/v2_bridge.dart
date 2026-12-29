import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'days.dart';
import 'save_flow.dart';
import 'surface_targets.dart';
import 'v2_bridge_gates.dart';
import 'v2_bridge_keywords.dart';

export 'v2_bridge_graph.dart'
    show flowFromGraph, flowGraphForBasicEdit, flowGraphFromProto;

const _appsExtension = 'lockin.builtin.apps';
const _detectExtension = 'lockin.builtin.detect';
const _instagramExtension = 'lock-in.extension.social.instagram';

bool hasMultipleKeywordLists(Flow flow) =>
    flow.selects.where((s) => s.kind == keywordSelectorKind).length > 1;

/// Returns true when a stored [Flow] should open in Advanced Flow mode.
bool isAdvancedFlow(Flow flow) {
  if (hasMultipleKeywordLists(flow)) return true;
  if (flow.punishments.isNotEmpty) return true;
  if (flow.flowLayoutJson.isNotEmpty) return true;
  if (flow.exceptions.isNotEmpty) return true;
  if (flow.hasDeviceScope()) return true;
  if (flow.hasMissingInput()) return true;
  if (flow.hasBlockAtDns() && !flow.blockAtDns) return true;
  if (flow.hasRespond() && flow.respond.steps.length > 1) return true;
  if (flow.hasGate() && _gateRequiresAdvanced(flow.gate)) {
    return true;
  }
  return false;
}

bool _gateRequiresAdvanced(Gate gate) {
  if (extractBasicCompanionsFromGate(gate).isNotEmpty &&
      _isSingleStructuredGate(gate)) {
    return false;
  }
  if (gate.hasNegate() || gate.hasProfile()) return true;
  if (gate.hasSchedule() && gate.schedule.windows.length > 1) return true;
  if (gate.hasAny()) return true;
  if (gate.hasAll()) {
    var whenCount = 0;
    for (final child in gate.all.gates) {
      if (child.hasSchedule() || child.hasQuota() || child.hasCooldown()) {
        whenCount++;
        if (child.hasSchedule() && child.schedule.windows.length > 1) {
          return true;
        }
      } else if (_gateRequiresAdvanced(child)) {
        return true;
      }
    }
    if (whenCount > 1) return true;
  }
  return false;
}

bool _isSingleStructuredGate(Gate gate) {
  if (gate.hasAll() || gate.hasAny()) {
    final fakeNodes = <FlowNode>[];
    final fakeEdges = <FlowEdge>[];
    var id = 0;
    hydrateGateTree(
      gate,
      nodes: fakeNodes,
      edges: fakeEdges,
      upstreamId: '',
      nextId: () => id++,
    );
    return fakeNodes.length == 1 &&
        fakeNodes.single.category == FlowNodeCategory.condition &&
        !fakeNodes.single.isLogicPill;
  }
  return false;
}

/// Converts a live [Flow] into a full-fidelity [BasicRuleModel].
BasicRuleModel basicModelFromFlow(
  Flow flow, {
  List<SocialAppPackOption> socialPacks = const [],
}) {
  final targets = <BasicTargetItem>[];
  final socialSurfaces = <String, List<SelectorRef>>{};
  if (hasMultipleKeywordLists(flow)) {
    throw UnsupportedError('Use Advanced Flow to edit separate keyword lists.');
  }
  final list = keywordLists(flow).firstOrNull;
  final visionCategories = <String>{if (flow.screenWatch) 'adult'};
  var screenWatch = flow.screenWatch;
  final everythingMode =
      flow.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED &&
      flow.hasUniverse() &&
      flow.universe.domain == UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS;

  for (final sel in flow.selects) {
    if (sel.kind == keywordSelectorKind) continue;
    if (sel.kind == 'surface' && isSocialExtension(sel.extensionId)) {
      (socialSurfaces[sel.extensionId] ??= []).add(sel);
    } else if (sel.extensionId == _detectExtension && sel.kind == 'category') {
      screenWatch = true;
      visionCategories.add(sel.key);
    } else {
      final key = hostTargetKey(sel);
      final kind = sel.kind.isNotEmpty ? sel.kind : 'app';
      final stored = sel.label.isNotEmpty ? sel.label : key;
      final label = targetDisplayName(
        kind: kind,
        id: key,
        label: stored,
        extensionId: sel.extensionId,
      );
      targets.add(
        BasicTargetItem(
          id: key,
          label: label,
          kind: kind,
          subtitle: key != label && (kind == 'host' || key.contains('.'))
              ? key
              : '',
          extensionId: sel.extensionId.isNotEmpty ? sel.extensionId : null,
        ),
      );
    }
  }
  absorbSocialSurfaces(targets, socialSurfaces, socialPacks);

  var whenKind = BasicWhenKind.always;
  var startMinute = 21 * 60;
  var endMinute = 7 * 60;
  var days = const <int>{0, 1, 2, 3, 4, 5, 6};
  var limitMinutes = 30;
  var quotaMetric = 'minutes';
  var quotaWindow = 'day';
  var rollingMinutes = 60;
  var countMedia = false;
  var perApp = false;
  final countedTargets = <BasicTargetItem>[];
  var useMinutes = 20;
  var restMinutes = 10;
  final companions = <FlowNode>[];

  if (flow.hasGate()) {
    final topGates = flow.gate.hasAll() ? flow.gate.all.gates : [flow.gate];
    for (final child in topGates) {
      if (child.hasSchedule() && child.schedule.windows.isNotEmpty) {
        whenKind = BasicWhenKind.window;
        final w = child.schedule.windows.first;
        startMinute = w.startMinute;
        endMinute = w.endMinute;
        if (w.days.isNotEmpty) {
          days = dayIndexes(w.days);
        }
      } else if (child.hasQuota()) {
        final quota = child.quota;
        final goal =
            quota.direction == QuotaDirection.QUOTA_DIRECTION_NOT_REACHED;
        whenKind = goal ? BasicWhenKind.goal : BasicWhenKind.limit;
        limitMinutes = quota.limit.toInt().clamp(1, 1440);
        quotaMetric = !goal && quota.metric == QuotaMetric.QUOTA_METRIC_OPENS
            ? 'opens'
            : 'minutes';
        quotaWindow = switch (quota.window) {
          QuotaWindow.QUOTA_WINDOW_HOUR => 'hour',
          QuotaWindow.QUOTA_WINDOW_ROLLING => 'rolling',
          _ => 'day',
        };
        if (quota.rollingMinutes > 0) {
          rollingMinutes = quota.rollingMinutes.clamp(15, 360);
        }
        countMedia = quota.countMedia && quotaMetric == 'minutes';
        perApp =
            quota.pool == QuotaPool.QUOTA_POOL_PER_TARGET &&
            quotaWindow == 'day' &&
            !countMedia;
        countedTargets
          ..clear()
          ..addAll([
            for (final sel in quota.counted)
              BasicTargetItem(
                id: hostTargetKey(sel),
                label: sel.label.isNotEmpty ? sel.label : hostTargetKey(sel),
                kind: sel.kind.isNotEmpty ? sel.kind : 'app',
                extensionId: sel.extensionId.isNotEmpty
                    ? sel.extensionId
                    : null,
              ),
          ]);
      } else if (child.hasCooldown()) {
        whenKind = BasicWhenKind.cooldown;
        useMinutes = child.cooldown.useMinutes.clamp(1, 240);
        restMinutes = child.cooldown.waitMinutes.clamp(1, 240);
      } else {
        companions.addAll(extractBasicCompanionsFromGate(child));
      }
    }
  }

  if (flow.hasDrivingConfig() &&
      !companions.any((c) => c.kind == FlowNodeKind.drivingSpeed)) {
    companions.add(_drivingNodeFromConfig(flow.drivingConfig));
  }
  if (flow.hasDownloadConfig() &&
      !companions.any((c) => c.kind == FlowNodeKind.downloadProtection)) {
    companions.add(_downloadNodeFromConfig(flow.downloadConfig));
  }

  var action = BasicActionKind.blockScreen;
  var duration = const PunishmentDuration.whileTriggered();
  var alarmConfig = const AlarmAudioConfig();
  RedirectTarget? redirectTarget;
  var pauseSeconds = 15;
  var stopMedia = false;
  var abandonAudioFocus = false;
  var disableNotifications = false;
  var notifyBuddy = flow.buddyVisible;

  final step = flow.hasRespond() && flow.respond.steps.isNotEmpty
      ? flow.respond.steps.first
      : null;
  if (step != null) {
    notifyBuddy = step.notifyBuddy || flow.buddyVisible;
    if (step.hasAlarm()) {
      action = BasicActionKind.ringAlarm;
      alarmConfig = AlarmAudioConfig(
        toneId: step.alarm.soundId.isEmpty
            ? 'morning_bell'
            : step.alarm.soundId,
        toneLabel: step.alarm.soundId.isEmpty
            ? 'Morning Bell (Default)'
            : step.alarm.soundId,
        isProtected: true,
        volumePercent: step.alarm.volumePercent > 0
            ? step.alarm.volumePercent
            : 100,
        repeatIntervalMinutes: step.alarm.intervalMs > 0
            ? (step.alarm.intervalMs.toInt() ~/ 60000).clamp(1, 60)
            : 5,
      );
    } else if (step.hasRedirect()) {
      action = BasicActionKind.redirect;
      if (step.redirect.hasTarget()) {
        final t = step.redirect.target;
        redirectTarget = RedirectTarget(
          id: t.key,
          label: t.label.isNotEmpty ? t.label : t.key,
          kind: t.kind.isNotEmpty ? t.kind : 'app',
          extensionId: t.extensionId.isNotEmpty
              ? t.extensionId
              : _appsExtension,
        );
      }
    } else if (step.hasReflect()) {
      action = BasicActionKind.mindfulPause;
      pauseSeconds = step.reflect.seconds > 0 ? step.reflect.seconds : 15;
    } else if (step.hasDelay()) {
      action = BasicActionKind.mindfulPause;
      pauseSeconds = step.delay.seconds > 0 ? step.delay.seconds : 15;
    } else if (step.hasWarn()) {
      action = BasicActionKind.warnNotify;
    } else if (step.hasStopMedia()) {
      action = switch (_legacyActionDetail(flow, step)) {
        'close' => BasicActionKind.closeApp,
        'suspend' => BasicActionKind.suspendApp,
        _ => BasicActionKind.blockScreen,
      };
      stopMedia = true;
      abandonAudioFocus = step.stopMedia.abandonFocus;
      duration = const PunishmentDuration.whileTriggered();
    } else if (step.hasBlock()) {
      action = step.block.suspendPackage
          ? BasicActionKind.suspendApp
          : (step.block.dismiss
                ? BasicActionKind.closeApp
                : BasicActionKind.blockScreen);
      stopMedia = step.block.stopMedia || step.block.abandonAudioFocus;
      abandonAudioFocus = step.block.abandonAudioFocus;
      disableNotifications = step.block.disableNotifications;
      if (step.block.lockoutRestOfDay) {
        duration = const PunishmentDuration.restOfDay();
      } else if (step.block.lockoutMinutes > 0) {
        duration = PunishmentDuration.minutes(step.block.lockoutMinutes);
      } else {
        duration = const PunishmentDuration.whileTriggered();
      }
    }
  } else if (_legacyActionDetail(flow, null) == 'close') {
    action = BasicActionKind.closeApp;
  }

  return BasicRuleModel(
    id: flow.id,
    title: flow.title,
    enabled: flow.enabled,
    targets: targets,
    everythingMode: everythingMode,
    screenWatch: screenWatch,
    visionCategories: visionCategories.isEmpty
        ? const {'adult'}
        : visionCategories,
    keywords: list?.keywords.toList() ?? const [],
    smartFilter: list?.browserEnforcement.isSmartFilter ?? false,
    keywordScanScope: editorScanScope(list?.scanScope),
    keywordScanPackages: list?.scanPackages.toList() ?? const [],
    keywordExemptPackages: list?.exemptPackages.toList() ?? const [],
    whenKind: whenKind,
    startMinute: startMinute,
    endMinute: endMinute,
    days: days,
    limitMinutes: limitMinutes,
    quotaMetric: quotaMetric,
    quotaWindow: quotaWindow,
    rollingMinutes: rollingMinutes,
    countMedia: countMedia,
    perApp: perApp,
    countedTargets: countedTargets,
    useMinutes: useMinutes,
    restMinutes: restMinutes,
    companionConditions: companions,
    action: action,
    redirectTarget: redirectTarget,
    duration: duration,
    pauseSeconds: pauseSeconds,
    stopMedia: stopMedia,
    abandonAudioFocus: abandonAudioFocus,
    disableNotifications: disableNotifications,
    alarmConfig: alarmConfig,
    intention: flow.hasIntention() ? flow.intention.instead : '',
    notifyBuddy: notifyBuddy,
    profileId: flow.profileId,
  );
}

/// Converts a [BasicRuleModel] back into a saveable [Flow] protobuf.
Flow flowFromBasicModel(
  BasicRuleModel model, {
  Flow? base,
  List<SocialAppPackOption> socialPacks = const [],
}) {
  final flow = base != null ? base.deepCopy() : Flow();
  final baseSelects = base?.selects.toList() ?? const <SelectorRef>[];
  final preserveDomainAllowlist =
      base != null &&
      base.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED &&
      base.hasUniverse() &&
      base.universe.domain ==
          UniverseDomain.UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS;

  flow.id = model.id.isNotEmpty
      ? model.id
      : 'rule-${DateTime.now().millisecondsSinceEpoch}';
  flow.title = model.title.trim();
  flow.summary = model.plainEnglishSummary;
  flow.enabled = model.enabled;
  flow.profileId = model.profileId;
  flow.buddyVisible = model.notifyBuddy;
  if (model.everythingMode) {
    flow.selectMode = SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED;
    flow.universe = TargetUniverse(
      domain: UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS,
    );
  } else if (preserveDomainAllowlist) {
    flow.selectMode = SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED;
    flow.universe = base.universe.deepCopy();
  } else {
    flow.selectMode = SelectMode.SELECT_MODE_LISTED;
    if (flow.hasUniverse() &&
        flow.universe.domain == UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS) {
      flow.clearUniverse();
    }
  }
  flow.punishments.clear();
  flow.clearDrivingConfig();
  flow.clearDownloadConfig();

  flow.selects.clear();
  for (final target in model.targets) {
    final surfaceExtension = surfaceExtensionFor(target, socialPacks);
    if (target.inAppBlocking &&
        target.selectedSurfaces.isNotEmpty &&
        surfaceExtension != null) {
      for (final surface in target.selectedSurfaces) {
        final identity = surfaceIdentity(
          surface,
          socialPackForTarget(socialPacks, extensionId: surfaceExtension),
        );
        final existing = baseSelects
            .where(
              (selector) =>
                  selector.extensionId == surfaceExtension &&
                  selector.kind == 'surface' &&
                  (selector.key == identity.key ||
                      selector.key == surface ||
                      selector.label == surface ||
                      selector.label == identity.label),
            )
            .firstOrNull;
        flow.selects.add(
          surfaceSelector(
            extensionId: surfaceExtension,
            raw: surface,
            packs: socialPacks,
            existing: existing,
          ),
        );
      }
    } else {
      final existing = baseSelects
          .where(
            (s) =>
                !isKeywordSelector(s) &&
                hostTargetKey(s) == target.id &&
                (target.kind.isEmpty || s.kind == target.kind),
          )
          .firstOrNull;
      flow.selects.add(
        selectorFromTarget(
          RuleTarget(
            name: targetDisplayName(
              kind: target.kind,
              id: target.id,
              label: target.label,
              extensionId: target.extensionId,
            ),
            package: target.id,
            detail: target.id,
            kind: target.kind.isNotEmpty ? target.kind : 'app',
            extensionId: target.extensionId ?? existing?.extensionId ?? '',
          ),
          base: existing,
        ),
      );
    }
  }

  if (model.screenWatch) {
    flow.screenWatch = true;
    for (final cat in model.visionCategories) {
      if (cat == 'adult') continue;
      flow.selects.add(
        SelectorRef(
          extensionId: _detectExtension,
          kind: 'category',
          key: cat,
          label: cat,
        ),
      );
    }
  } else {
    flow.screenWatch = false;
  }

  if (model.keywords.isNotEmpty) {
    flow.selects.add(
      editorKeywordSelector(
        words: model.keywords,
        smartFilter: model.smartFilter,
        scanScope: model.keywordScanScope,
        scanPackages: model.keywordScanPackages,
        exemptPackages: model.keywordExemptPackages,
      ),
    );
  }

  final gates = <Gate>[];
  switch (model.whenKind) {
    case BasicWhenKind.always:
      break;
    case BasicWhenKind.window:
      gates.add(
        Gate(
          schedule: ScheduleGate(
            windows: [
              WeeklyWindow(
                days: dayValues(model.days),
                startMinute: model.startMinute,
                endMinute: model.endMinute,
              ),
            ],
          ),
        ),
      );
    case BasicWhenKind.limit:
    case BasicWhenKind.goal:
      gates.add(Gate(quota: _quotaGateFromModel(model)));
    case BasicWhenKind.cooldown:
      gates.add(
        Gate(
          cooldown: CooldownGate(
            useMinutes: model.useMinutes,
            waitMinutes: model.restMinutes,
          ),
        ),
      );
  }

  for (final comp in model.companionConditions) {
    if (comp.kind == FlowNodeKind.drivingSpeed) {
      flow.drivingConfig = drivingConfigFromNode(comp);
    } else if (comp.kind == FlowNodeKind.downloadProtection) {
      flow.downloadConfig = downloadConfigFromNode(comp);
    }
    final compiled = gateFromConditionNode(
      comp,
      selectorOf: (t) => selectorForBasicTarget(t, baseSelects: baseSelects),
    );
    if (compiled != null) gates.add(compiled);
  }
  flow.flowLayoutJson = '';

  if (base != null && base.hasGate()) {
    gates.addAll(_unrecognizedGateChildren(base.gate));
  }

  if (gates.isEmpty) {
    flow.clearGate();
  } else if (gates.length == 1) {
    flow.gate = gates.single;
  } else {
    flow.gate = Gate(all: GateList(gates: gates));
  }

  final step = _responseStepFromBasic(model);
  flow.respond = ResponseLadder(steps: [step]);
  cleanLegacyExplanation(flow, base);

  if (model.intention.trim().isNotEmpty) {
    flow.intention = Intention(instead: model.intention.trim());
  } else {
    flow.clearIntention();
  }
  return flow;
}

QuotaGate _quotaGateFromModel(BasicRuleModel model) {
  final goal = model.whenKind == BasicWhenKind.goal;
  final minutes = goal || model.quotaMetric != 'opens';
  final win = switch (model.quotaWindow) {
    'hour' => QuotaWindow.QUOTA_WINDOW_HOUR,
    'rolling' => QuotaWindow.QUOTA_WINDOW_ROLLING,
    _ => QuotaWindow.QUOTA_WINDOW_DAY,
  };
  final media = model.countMedia && minutes;
  final day = win == QuotaWindow.QUOTA_WINDOW_DAY;
  return QuotaGate(
    metric: minutes
        ? QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES
        : QuotaMetric.QUOTA_METRIC_OPENS,
    window: win,
    rollingMinutes: win == QuotaWindow.QUOTA_WINDOW_ROLLING
        ? model.rollingMinutes.clamp(15, 360)
        : 0,
    limit: Int64(model.limitMinutes.clamp(1, 1440)),
    direction: goal
        ? QuotaDirection.QUOTA_DIRECTION_NOT_REACHED
        : QuotaDirection.QUOTA_DIRECTION_REACHED,
    countMedia: media,
    pool: !media && day && model.perApp
        ? QuotaPool.QUOTA_POOL_PER_TARGET
        : QuotaPool.QUOTA_POOL_UNSPECIFIED,
    counted: goal
        ? [
            for (final target in model.countedTargets)
              selectorForBasicTarget(target),
          ]
        : const [],
  );
}

/// Converts a [BasicTargetItem] with preserved `kind` & `extensionId` into a [SelectorRef].
SelectorRef selectorForBasicTarget(
  BasicTargetItem target, {
  List<SelectorRef> baseSelects = const [],
}) {
  final existing = baseSelects
      .where(
        (s) =>
            !isKeywordSelector(s) &&
            hostTargetKey(s) == target.id &&
            (target.kind.isEmpty || s.kind == target.kind),
      )
      .firstOrNull;
  final id = target.id;
  final label = target.label.isNotEmpty ? target.label : id;
  final inferredHost =
      existing == null &&
      target.kind.isEmpty &&
      id.contains('.') &&
      !id.startsWith('com.') &&
      !id.startsWith('org.') &&
      !id.startsWith('net.') &&
      !id.startsWith('dev.') &&
      !id.startsWith('app.') &&
      !id.startsWith('io.');
  final kind = target.kind.isNotEmpty
      ? target.kind
      : (existing?.kind.isNotEmpty == true
            ? existing!.kind
            : (inferredHost ? 'host' : 'app'));
  return selectorFromTarget(
    RuleTarget(
      name: label,
      package: id,
      detail: id,
      kind: kind,
      extensionId: target.extensionId ?? existing?.extensionId ?? '',
    ),
    base: existing,
  );
}

ResponseStep _responseStepFromBasic(BasicRuleModel model) {
  final step = ResponseStep(fromAttempt: 1, notifyBuddy: model.notifyBuddy);
  switch (model.action) {
    case BasicActionKind.ringAlarm:
      step.alarm = AlarmAction(
        soundId: model.alarmConfig.toneId,
        volumePercent: model.alarmConfig.volumePercent,
        intervalMs: Int64(model.alarmConfig.repeatIntervalMinutes * 60000),
      );
    case BasicActionKind.redirect:
      final dest = model.redirectTarget;
      step.redirect = RedirectAction(
        target: dest != null
            ? SelectorRef(
                extensionId: dest.extensionId,
                kind: dest.kind,
                key: dest.id,
                label: dest.label,
              )
            : SelectorRef(
                extensionId: _instagramExtension,
                kind: 'surface',
                key: 'dms',
                label: 'Direct Messages',
              ),
      );
    case BasicActionKind.mindfulPause:
      step.reflect = ReflectAction(seconds: model.pauseSeconds);
    case BasicActionKind.warnNotify:
      step.warn = WarnAction();
    case BasicActionKind.blockScreen:
    case BasicActionKind.closeApp:
    case BasicActionKind.suspendApp:
      final block = BlockAction(
        dismiss: model.action == BasicActionKind.closeApp,
        suspendPackage: model.action == BasicActionKind.suspendApp,
        stopMedia: model.stopMedia,
        abandonAudioFocus: model.abandonAudioFocus,
        disableNotifications: model.disableNotifications,
      );
      if (model.duration.kind == PunishmentDurationKind.restOfDay) {
        block.lockoutRestOfDay = true;
      } else if (model.duration.kind == PunishmentDurationKind.minutes) {
        block.lockoutMinutes = model.duration.value;
      }
      step.block = block;
  }
  return step;
}

DrivingRuleConfig drivingConfigFromNode(FlowNode node) {
  return DrivingRuleConfig(
    speedCapKmh: (node.params['speedCapKmh'] as int?) ?? 120,
    graceKmh: (node.params['graceKmh'] as int?) ?? 10,
    usePostedLimits: (node.params['useLimit'] as bool?) ?? true,
    holdSeconds: (node.params['punishHoldS'] as int?) ?? 15,
  );
}

DownloadRuleConfig downloadConfigFromNode(FlowNode node) {
  final watchRisky = (node.params['riskyPresent'] as bool?) ?? true;
  return DownloadRuleConfig(
    watchImages: watchRisky,
    watchVideo: watchRisky,
    watchArchives: watchRisky,
    detectNsfwImages: watchRisky,
    threatLibrary: watchRisky,
    graceSeconds: (node.params['graceSeconds'] as int?) ?? 0,
  );
}

FlowNode _drivingNodeFromConfig(DrivingRuleConfig cfg) {
  final hold = cfg.holdSeconds > 0 ? cfg.holdSeconds : 15;
  return FlowNode(
    id: 'comp_driving',
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.drivingSpeed,
    title: 'Driving Speed',
    summary:
        'Over ${cfg.usePostedLimits ? 'road limit' : 'speed cap'} · ${hold}s',
    extensionId: 'lock-in.extension.driving',
    extensionLabel: 'Driving',
    params: {
      'useCap': cfg.speedCapKmh > 0,
      'useLimit': cfg.usePostedLimits,
      'punishHoldS': hold,
      'speedCapKmh': cfg.speedCapKmh,
      'graceKmh': cfg.graceKmh,
    },
  );
}

FlowNode _downloadNodeFromConfig(DownloadRuleConfig cfg) {
  final risky = cfg.detectNsfwImages || cfg.threatLibrary || cfg.watchVideo;
  return FlowNode(
    id: 'comp_downloads',
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.downloadProtection,
    title: 'Download Protection',
    summary: risky ? 'Flagged/risky file' : 'Unreviewed downloads',
    extensionId: v2DownloadExtension,
    extensionLabel: 'Downloads',
    params: {
      'riskyPresent': risky,
      'unreviewedMin': 1,
      'graceSeconds': cfg.graceSeconds,
    },
  );
}

const _recognizedSignalExtensions = <String>{
  'lock-in.extension.chrisalexanderpop.lychnikon',
  'lock-in.extension.calendar',
  'lock-in.extension.health_connect',
  'lock-in.extension.wearable',
  'lock-in.extension.driving',
  'lock-in.extension.download_protection',
  'lockin.builtin.context',
};

/// Returns gate children that Rules v2 Basic mode doesn't decompose into editor
/// nodes (e.g. built-in browser extension guard signals) so saving preserves them.
List<Gate> _unrecognizedGateChildren(Gate gate) {
  final kept = <Gate>[];
  void visit(Gate g) {
    if (g.hasAll()) {
      for (final c in g.all.gates) {
        visit(c);
      }
      return;
    }
    if (g.hasAny()) {
      for (final c in g.any.gates) {
        visit(c);
      }
      return;
    }
    if (g.hasNegate()) {
      visit(g.negate);
      return;
    }
    if (g.hasSchedule() || g.hasQuota() || g.hasCooldown()) return;
    if (g.hasSignal() &&
        _recognizedSignalExtensions.contains(g.signal.extensionId)) {
      return;
    }
    kept.add(g.deepCopy());
  }

  visit(gate);
  return kept;
}

const _legacyActionDetails = <String>{
  'close',
  'launch',
  'suspend',
  'notify',
  'hide',
  'redirect',
  'block',
};

String _legacyActionDetail(Flow? flow, ResponseStep? step) {
  final stepDetail = step != null && step.hasExplanation()
      ? step.explanation.detail.trim().toLowerCase()
      : '';
  if (stepDetail.isNotEmpty) return stepDetail;
  if (flow != null && flow.hasExplanation()) {
    return flow.explanation.detail.trim().toLowerCase();
  }
  return '';
}

void cleanLegacyExplanation(Flow flow, Flow? base) {
  if (!flow.hasExplanation()) return;
  final exp = flow.explanation;
  if (_legacyActionDetails.contains(exp.detail.trim().toLowerCase())) {
    exp.detail = '';
  }
  if (base != null && base.summary.isNotEmpty && exp.headline == base.summary) {
    exp.headline = flow.summary;
  }
  if (exp.headline.isEmpty && exp.detail.isEmpty && exp.next.isEmpty) {
    flow.clearExplanation();
  }
}

FlowNodeKind flowKindFromStep(ResponseStep? step, {Flow? flow}) {
  if (step == null) {
    return _legacyActionDetail(flow, null) == 'close'
        ? FlowNodeKind.closeApp
        : FlowNodeKind.blockScreen;
  }
  if (step.hasAlarm()) return FlowNodeKind.ringAlarm;
  if (step.hasRedirect()) return FlowNodeKind.redirect;
  if (step.hasReflect()) return FlowNodeKind.mindfulPause;
  if (step.hasDelay()) return FlowNodeKind.timedDelay;
  if (step.hasWhyPrompt()) return FlowNodeKind.whyPrompt;
  if (step.hasHideSurface()) return FlowNodeKind.hideSurface;
  if (step.hasDisplayFilter()) return FlowNodeKind.displayFilter;
  if (step.hasPing()) return FlowNodeKind.periodicPing;
  if (step.hasWarn()) return FlowNodeKind.notifyBuddy;
  if (step.hasStopMedia()) {
    return switch (_legacyActionDetail(flow, step)) {
      'close' => FlowNodeKind.closeApp,
      'suspend' => FlowNodeKind.suspendApp,
      _ => FlowNodeKind.blockScreen,
    };
  }
  if (step.hasBlock()) {
    if (step.block.suspendPackage) return FlowNodeKind.suspendApp;
    if (step.block.dismiss) return FlowNodeKind.closeApp;
  }
  return FlowNodeKind.blockScreen;
}
