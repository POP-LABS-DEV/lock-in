import 'package:flutter/material.dart' hide Flow;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../rule_save.dart';
import 'calendar_gate.dart';
import 'context_gates.dart';
import 'days.dart';
import 'driving_gate.dart';
import 'flow_from_draft.dart';
import 'flow_gate_ops.dart';
import 'flow_response_steps.dart';
import 'flow_selectors.dart';
import 'health_connect_gate.dart';
import 'lychnikon_flow_gate.dart';
import 'wearable_gate.dart';

RuleDraft draftFromFlow(
  Flow flow, {
  List<ViceCategoryInfo> viceCategories = const [],
}) {
  final steps = flow.respond.steps;
  final pauseStep = steps.where((step) => step.hasDelay());
  final actions = steps.where((step) => !step.hasDelay()).toList();
  final action = actions.isEmpty ? 'launch' : actionOf(actions.first);
  final redirect = steps.where((step) => step.hasRedirect());
  final redirectTarget = redirect.isEmpty
      ? null
      : redirect.last.redirect.target;
  final redirectName = redirectTarget == null
      ? ''
      : (redirectTarget.label.isNotEmpty
            ? redirectTarget.label
            : redirectTarget.key);
  final redirectSurfaceKey = redirectTarget?.key ?? '';
  final redirectExtensionId = redirectTarget?.extensionId ?? '';
  // Prefer BlockAction flags; fall back to legacy StopMediaAction oneof steps.
  bool stopMedia = false;
  bool abandonAudioFocus = false;
  for (final step in steps) {
    if (step.hasBlock() &&
        (step.block.stopMedia || step.block.abandonAudioFocus)) {
      stopMedia = step.block.stopMedia || step.block.abandonAudioFocus;
      abandonAudioFocus = step.block.abandonAudioFocus;
      break;
    }
    if (step.hasStopMedia()) {
      stopMedia = true;
      abandonAudioFocus = step.stopMedia.abandonFocus;
      break;
    }
  }
  var when = 0;
  var days = <int>{0, 1, 2, 3, 4, 5, 6};
  var start = nightStartMinute;
  var end = nightEndMinute;
  var limit = dailyLimitMinutes;
  var quotaMetric = QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES;
  var quotaWindow = QuotaWindow.QUOTA_WINDOW_DAY;
  var quotaRollingMinutes = 60;
  var quotaDirection = QuotaDirection.QUOTA_DIRECTION_REACHED;
  var quotaPool = QuotaPool.QUOTA_POOL_UNSPECIFIED;
  var quotaCountMedia = false;
  var goalTargets = <RuleTarget>[];
  CooldownGate? cooldown;
  final signals = <RuleSignalClause>[];
  LychnikonGateMatch? lychnikon;
  HealthConnectGateMatch? health;
  WearableGateMatch? wearable;
  CalendarGateMatch? calendar;
  ({
    int? warnHoldS,
    int? punishHoldS,
    bool useCap,
    bool useLimit,
    bool failClosed,
  })?
  driving;
  LocationGateMatch? location;
  NetworkGateMatch? network;
  BluetoothGateMatch? bluetooth;
  if (flow.hasGate()) {
    lychnikon = extractLychnikonGate(flow.gate);
    health = extractHealthConnectGate(flow.gate);
    wearable = extractWearableGate(flow.gate);
    calendar = (lychnikon == null && health == null && wearable == null)
        ? extractCalendarGate(flow.gate)
        : null;
    driving =
        (lychnikon == null &&
            health == null &&
            wearable == null &&
            calendar == null)
        ? extractDrivingGate(flow.gate)
        : null;
    location =
        (lychnikon == null &&
            health == null &&
            wearable == null &&
            calendar == null &&
            driving == null)
        ? extractLocationGate(flow.gate)
        : null;
    network =
        (lychnikon == null &&
            health == null &&
            wearable == null &&
            calendar == null &&
            driving == null &&
            location == null)
        ? extractNetworkGate(flow.gate)
        : null;
    bluetooth =
        (lychnikon == null &&
            health == null &&
            wearable == null &&
            calendar == null &&
            driving == null &&
            location == null &&
            network == null)
        ? extractBluetoothGate(flow.gate)
        : null;
    if (lychnikon == null &&
        health == null &&
        wearable == null &&
        calendar == null &&
        driving == null &&
        location == null &&
        network == null &&
        bluetooth == null) {
      readGateSkippingSpecial(
        flow.gate,
        (gate) {
          switch (gate.whichKind()) {
            case Gate_Kind.schedule:
              when = 1;
              final windows = gate.schedule.windows;
              if (windows.isNotEmpty) {
                final window = windows.first;
                start = window.startMinute;
                end = window.endMinute;
                final parsed = dayIndexes(window.days);
                if (parsed.isNotEmpty) days = parsed;
              }
            case Gate_Kind.quota:
              when = 2;
              final q = gate.quota;
              limit = q.limit.toInt();
              quotaMetric = q.metric == QuotaMetric.QUOTA_METRIC_UNSPECIFIED
                  ? QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES
                  : q.metric;
              quotaWindow = q.window == QuotaWindow.QUOTA_WINDOW_UNSPECIFIED
                  ? QuotaWindow.QUOTA_WINDOW_DAY
                  : q.window;
              if (q.rollingMinutes > 0) quotaRollingMinutes = q.rollingMinutes;
              quotaDirection =
                  q.direction == QuotaDirection.QUOTA_DIRECTION_UNSPECIFIED
                  ? QuotaDirection.QUOTA_DIRECTION_REACHED
                  : q.direction;
              quotaPool = q.pool;
              quotaCountMedia = q.countMedia;
              goalTargets = [
                for (final select in q.counted)
                  RuleTarget(
                    name: select.label.isEmpty
                        ? hostTargetKey(select)
                        : select.label,
                    package: hostTargetKey(select),
                    detail: hostTargetKey(select),
                    icon: iconForPackage(select.key),
                    kind: select.kind.isEmpty ? 'app' : select.kind,
                    extensionId: canonicalExtensionId(
                      select.extensionId,
                      select.kind.isEmpty ? 'app' : select.kind,
                      select.key,
                    ),
                  ),
              ];
            case Gate_Kind.cooldown:
              when = 3;
              cooldown = gate.cooldown;
            case Gate_Kind.signal:
              final clause = clauseFrom(gate.signal);
              if (clause != null) signals.add(clause);
            default:
              break;
          }
        },
        onLychnikon: (found) => lychnikon ??= found,
        onHealth: (found) => health ??= found,
        onWearable: (found) => wearable ??= found,
        onCalendar: (found) => calendar ??= found,
        onLocation: (found) => location ??= found,
        onNetwork: (found) => network ??= found,
        onBluetooth: (found) => bluetooth ??= found,
      );
    }
  }
  final later = actions.length > 1 ? actions.last : null;
  final laterAction = later == null
      ? ''
      : (later.hasBlock() &&
                !later.block.dismiss &&
                (later.explanation.detail == 'suspend' ||
                    (actions.first.hasBlock() &&
                        !actions.first.block.suspendPackage &&
                        later.block.suspendPackage))
            ? 'suspend'
            : actionOf(later));
  final block = steps.where((step) => step.hasBlock());
  final lockout = block.isEmpty ? 0 : block.last.block.lockoutMinutes;
  final suspendPackage =
      actions.isNotEmpty &&
      actions.first.hasBlock() &&
      actions.first.block.suspendPackage;
  final lockoutRestOfDay = block.any((step) => step.block.lockoutRestOfDay);
  return RuleDraft(
    id: flow.id,
    title: (flow.title.isNotEmpty && flow.title == flow.summary)
        ? ''
        : flow.title,
    targets: uniqueRuleTargets([
      for (final select in flow.selects)
        if (!isKeywordSelector(select))
          RuleTarget(
            name: select.label.isEmpty ? hostTargetKey(select) : select.label,
            package: hostTargetKey(select),
            detail: hostTargetKey(select),
            icon: select.kind == 'host'
                ? Icons.language_outlined
                : select.kind == 'app_list'
                ? Icons.playlist_add_check_rounded
                : iconForPackage(select.key),
            kind: select.kind.isEmpty ? 'app' : select.kind,
            extensionId: canonicalExtensionId(
              select.extensionId,
              select.kind.isEmpty ? 'app' : select.kind,
              select.key,
            ),
          ),
    ]),
    domainExceptions: [
      for (final ex in flow.exceptions)
        if (isHostException(ex))
          RuleTarget(
            name: ex.label.isEmpty ? hostTargetKey(ex) : ex.label,
            package: hostTargetKey(ex),
            detail: hostTargetKey(ex),
            icon: Icons.language_outlined,
            kind: 'host',
            extensionId: webExtensionId,
          ),
    ],
    domainAllowlistMode:
        flow.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED &&
        flow.universe.domain ==
            UniverseDomain.UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS,
    everythingMode:
        flow.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED &&
        flow.hasUniverse() &&
        flow.universe.domain == UniverseDomain.UNIVERSE_DOMAIN_INSTALLED_APPS,
    appExclusions: [
      for (final ex in flow.exceptions)
        if (isEverythingException(ex))
          RuleTarget(
            name: ex.label.isEmpty ? ex.key : ex.label,
            package: ex.key,
            detail: ex.key,
            kind: 'app',
            extensionId: appsExtensionId,
          ),
    ],
    blockAtDns: !flow.hasBlockAtDns() || flow.blockAtDns,
    when: when,
    days: days,
    action: action,
    pause: pauseStep.isNotEmpty,
    buddy: flow.buddyVisible,
    enabled: flow.enabled,
    startMinute: start,
    endMinute: end,
    limitMinutes: limit,
    pauseSeconds: pauseStep.isEmpty
        ? pauseSeconds
        : pauseStep.first.delay.seconds,
    summary: flow.summary,
    tags: [...flow.tags],
    profileId: flow.profileId,
    redirectName: redirectName,
    redirectSurfaceKey: redirectSurfaceKey,
    redirectExtensionId: redirectExtensionId,
    socialAppExceptions: [
      for (final ex in flow.exceptions)
        if (isSocialException(ex))
          RuleTarget(
            name: ex.label.isEmpty ? ex.key : ex.label,
            package: ex.key,
            detail: ex.key,
            kind: ex.kind,
            extensionId: ex.extensionId,
          ),
    ],
    intention: flow.hasIntention() ? flow.intention.instead : '',
    lockoutMinutes: lockout,
    suspendPackage: suspendPackage,
    lockoutRestOfDay: lockoutRestOfDay,
    stopMedia: stopMedia,
    abandonAudioFocus: abandonAudioFocus,
    laterAction: laterAction,
    laterAfter: later?.fromAttempt ?? 3,
    useMinutes: cooldown?.useMinutes ?? 20,
    restMinutes: cooldown?.waitMinutes ?? 10,
    sampleIntervalMs: flow.sampleIntervalMs,
    screenWatch: flow.screenWatch,
    settleMs: flow.settleMs,
    scrollSampleMs: flow.scrollSampleMs,
    skipHashDistance: flow.skipHashDistance,
    ocrMargin: flow.ocrMargin,
    falconsLine: flow.hasFalconsLine()
        ? flow.falconsLine
        : (viceCategories.isEmpty ? null : catalogAdultCutoff(viceCategories)),
    fiveClassLine: flow.hasFiveClassLine()
        ? flow.fiveClassLine
        : (viceCategories.isEmpty ? null : null),
    visionCategories: {
      if (flow.screenWatch) 'adult',
      ...flow.selects
          .where(
            (s) =>
                s.extensionId == 'lockin.builtin.detect' &&
                s.kind == 'category',
          )
          .map((s) => s.key),
    },
    viceCutoff: viceCategories.isEmpty
        ? null
        : _viceCutoffFromFlow(flow, viceCategories),
    visionAppBlacklist: flow.exceptions
        .where(
          (s) =>
              s.extensionId == 'lockin.builtin.apps' &&
              s.kind == 'app' &&
              !isEverythingException(s),
        )
        .map((s) => s.key)
        .toList(),
    keywords: flow.selects
        .where(isKeywordSelector)
        .expand((s) => keywordParamsOf(s).keywords)
        .toList(),
    keywordScanScope:
        flow.selects
            .where(isKeywordSelector)
            .map((s) => keywordParamsOf(s).scanScope)
            .firstOrNull ??
        KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT,
    keywordScanApps: flow.selects
        .where(isKeywordSelector)
        .expand((s) => keywordParamsOf(s).scanPackages)
        .toList(),
    keywordExemptApps: flow.selects
        .where(isKeywordSelector)
        .expand((s) => keywordParamsOf(s).exemptPackages)
        .where(
          (pkg) => !flow.exceptions.any(
            (ex) => isEverythingException(ex) && ex.key == pkg,
          ),
        )
        .toList(),
    precision: switch (flow.numericPrecision) {
      NumericPrecision.NUMERIC_PRECISION_FP16 => 1,
      NumericPrecision.NUMERIC_PRECISION_FP8 => 2,
      _ => 0,
    },
    lychnikonRoutines: lychnikon?.routines ?? const {},
    lychnikonPenaltyEnabled: lychnikon?.penaltyEnabled ?? false,
    lychnikonPenaltyDays: lychnikon?.penaltyDays ?? 3,
    lychnikonFailClosed: lychnikon?.failClosed ?? false,
    healthCalorieChecks: health?.checks ?? const [],
    healthMaxDaysSinceWorkout: health?.maxDaysSinceWorkout,
    healthFailClosed: health?.failClosed ?? false,
    wearableWindowMinutes: wearable?.windowMinutes ?? 60,
    wearableMinBpm: wearable?.minBpm,
    wearableFailClosed: wearable?.failClosed ?? false,
    drivingWarnHoldS: driving?.warnHoldS,
    drivingPunishHoldS: driving?.punishHoldS,
    drivingUseCap: driving?.useCap ?? true,
    drivingUseLimit: driving?.useLimit ?? true,
    drivingFailClosed: driving?.failClosed ?? false,
    calendarGapMinutes: calendar?.gapMinutes,
    calendarUnloggedMinutes: calendar?.unloggedMinutes,
    calendarFailClosed: calendar?.failClosed ?? false,
    locationPlaceIds: location?.placeIds ?? const {},
    locationMode: location?.mode ?? LocationRuleMode.insideAny,
    locationDwellMinutes: location?.dwellMinutes ?? 30,
    locationFailClosed: location?.failClosed ?? false,
    networkIds: network?.networkIds ?? const {},
    networkIncludeUnknownWifi: network?.includeUnknownWifi ?? false,
    networkIncludeOffline: network?.includeOffline ?? false,
    networkMode: network?.mode ?? NetworkRuleMode.onAny,
    networkFailClosed: network?.failClosed ?? false,
    bluetoothDeviceIds: bluetooth?.deviceIds ?? const {},
    bluetoothMode: bluetooth?.mode ?? BluetoothRuleMode.disconnectedAll,
    bluetoothFailClosed: bluetooth?.failClosed ?? true,
    quotaMetric: quotaMetric,
    quotaWindow: quotaWindow,
    quotaRollingMinutes: quotaRollingMinutes,
    quotaDirection: quotaDirection,
    quotaPool: quotaPool,
    quotaCountMedia: quotaCountMedia,
    goalTargets: goalTargets,
    signals: signals,
  );
}

double? _viceCutoffFromFlow(Flow flow, List<ViceCategoryInfo> viceCategories) {
  final selected = {
    for (final s in flow.selects)
      if (s.extensionId == detectExtensionId && s.kind == 'category') s.key,
  };
  final fromSelected = [
    for (final cat in viceCategories)
      if (!cat.isAdult && selected.contains(cat.id)) cat.defaultCutoff,
  ];
  if (fromSelected.isNotEmpty) {
    return fromSelected.reduce((a, b) => a < b ? a : b);
  }
  return catalogViceCutoff(viceCategories);
}
