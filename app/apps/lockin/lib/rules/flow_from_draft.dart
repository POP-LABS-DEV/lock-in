import 'package:fixnum/fixnum.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../rule_save.dart';
import 'calendar_gate.dart';
import 'context_gates.dart';
import 'days.dart';
import 'driving_gate.dart';
import 'flow_gate_ops.dart';
import 'flow_response_steps.dart';
import 'flow_selectors.dart';
import 'health_connect_gate.dart';
import 'lychnikon_flow_gate.dart';
import 'wearable_gate.dart';

const blockingDefaultsFlowId = 'blocking-defaults';

Flow flowFromDraft(RuleDraft draft, {Flow? base}) {
  final flow = base?.deepCopy() ?? Flow();
  final id = draft.id.isEmpty ? mintRuleId() : draft.id;
  flow
    ..id = id
    ..title = draft.title.isEmpty ? draft.summary : draft.title
    ..summary = draft.summary
    ..enabled = draft.enabled
    ..buddyVisible = draft.buddy
    ..explanation = Explanation(
      headline: draft.summary,
      detail: draft.action,
      next: draft.intention,
    );
  if (draft.intention.trim().isEmpty) {
    flow.clearIntention();
  } else {
    flow.intention = Intention(instead: draft.intention.trim());
  }
  if (draft.profileId.isEmpty) {
    flow.profileId = '';
  } else {
    flow.profileId = draft.profileId;
  }
  flow.tags
    ..clear()
    ..addAll(draft.tags);
  flow.selects
    ..clear()
    ..addAll([
      for (final target in uniqueRuleTargets(draft.targets))
        selectorFromTarget(target),
    ]);
  flow.exceptions.removeWhere(isHostException);
  for (final ex in draft.domainExceptions) {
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
  flow.exceptions.removeWhere(isSocialException);
  for (final ex in draft.socialAppExceptions) {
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
  flow
    ..sampleIntervalMs = draft.sampleIntervalMs
    ..screenWatch = draft.screenWatch
    ..settleMs = draft.settleMs
    ..scrollSampleMs = draft.scrollSampleMs
    ..skipHashDistance = draft.skipHashDistance
    ..ocrMargin = draft.ocrMargin
    ..blockAtDns = draft.blockAtDns;
  if (draft.screenWatch) {
    if (draft.falconsLine != null) flow.falconsLine = draft.falconsLine!;
    if (draft.fiveClassLine != null) flow.fiveClassLine = draft.fiveClassLine!;
    for (final catId in draft.visionCategories) {
      if (catId != 'adult') {
        if (!flow.selects.any(
          (s) =>
              s.extensionId == 'lockin.builtin.detect' &&
              s.kind == 'category' &&
              s.key == catId,
        )) {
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
    }
    for (final app in draft.visionAppBlacklist) {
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

  // Keyword blocking selector
  if (draft.keywords.isNotEmpty) {
    flow.selects.add(
      keywordSelectorRef(
        KeywordSelectorParams(
          keywords: draft.keywords,
          scanScope: draft.keywordScanScope,
          scanPackages: draft.keywordScanApps,
          exemptPackages: draft.keywordExemptApps,
        ),
      ),
    );
  }

  final gate = _combinedGate(draft);
  if (gate == null) {
    flow.clearGate();
  } else {
    flow.gate = gate;
  }
  if (draft.removedChild >= 0) removeGateChild(flow, draft.removedChild);
  if (draft.wrapNotAt >= 0) wrapGateNot(flow, draft.wrapNotAt);
  if (draft.childOrder.isNotEmpty) {
    reorderGateChildren(flow, draft.childOrder);
  }
  if (draft.duplicateQuota) appendQuotaSibling(flow);
  flow.respond = ResponseLadder(steps: responseSteps(draft));
  if (draft.everythingMode) {
    writeEverythingScope(flow, draft);
  } else if (draft.domainAllowlistMode) {
    flow.selectMode = SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED;
    flow.universe = TargetUniverse(
      domain: UniverseDomain.UNIVERSE_DOMAIN_SUPPORTED_WEB_ORIGINS,
    );
    flow.exceptions.removeWhere(isEverythingException);
  } else if (draft.screenWatch && flow.selects.isEmpty) {
    flow.selectMode = SelectMode.SELECT_MODE_LISTED;
    flow.exceptions.removeWhere(isEverythingException);
  } else {
    flow.exceptions.removeWhere(isEverythingException);
  }
  return flow;
}

Flow defaultsFlow({
  required bool pause,
  required bool buddy,
  required bool stopMedia,
  int seconds = pauseSeconds,
  String action = 'launch',
  Flow? base,
}) {
  return flowFromDraft(
    RuleDraft(
      id: blockingDefaultsFlowId,
      summary: 'New rules start with these settings.',
      tags: const ['defaults'],
      pause: pause,
      buddy: buddy,
      stopMedia: stopMedia,
      pauseSeconds: seconds,
      action: action,
      when: 0,
      enabled: true,
    ),
    base: base,
  );
}

/// The conditions a draft adds, as one gate. An empty draft has none. A single
/// addition is the condition; several are ANDed into an ALL group.
Gate? _additionsGate(List<GateAddition> additions) {
  if (additions.isEmpty) return null;
  final gates = <Gate>[
    for (final addition in additions) ?gateFromAddition(addition),
  ];
  if (gates.isEmpty) return null;
  if (gates.length == 1) return gates.single;
  return Gate(all: GateList(gates: gates));
}

Gate? _combinedGate(RuleDraft draft) {
  final built = _additionsGate(draft.additions);
  if (built != null) return built;
  final window = _windowGate(draft);
  final lychnikon = lychnikonGateFromDraft(draft);
  final health = healthConnectGateFromDraft(draft);
  final wearable = wearableGateFromDraft(draft);
  final calendar = calendarGateFromDraft(draft);
  final driving = drivingGateFromDraft(draft);
  final location = locationGateFromDraft(draft);
  final network = networkGateFromDraft(draft);
  final bluetooth = bluetoothGateFromDraft(draft);
  final parts = <Gate>[
    ?window,
    ?lychnikon,
    ?health,
    ?wearable,
    ?calendar,
    ?driving,
    ?location,
    ?network,
    ?bluetooth,
    for (final clause in draft.signals) signalGate(clause),
  ];
  if (parts.isEmpty) return null;
  if (parts.length == 1) return parts.single;
  return Gate(all: GateList(gates: parts));
}

Gate? _windowGate(RuleDraft draft) {
  switch (draft.when) {
    case 0:
      return null;
    case 2:
      final win = draft.quotaWindow == QuotaWindow.QUOTA_WINDOW_UNSPECIFIED
          ? QuotaWindow.QUOTA_WINDOW_DAY
          : draft.quotaWindow;
      final isDay = win == QuotaWindow.QUOTA_WINDOW_DAY;
      final countMedia =
          draft.quotaCountMedia &&
          draft.quotaMetric != QuotaMetric.QUOTA_METRIC_OPENS;
      final pool = (isDay && !countMedia)
          ? draft.quotaPool
          : QuotaPool.QUOTA_POOL_UNSPECIFIED;
      return Gate(
        quota: QuotaGate(
          metric: draft.quotaMetric == QuotaMetric.QUOTA_METRIC_UNSPECIFIED
              ? QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES
              : draft.quotaMetric,
          window: win,
          rollingMinutes: win == QuotaWindow.QUOTA_WINDOW_ROLLING
              ? draft.quotaRollingMinutes.clamp(15, 360)
              : 0,
          limit: Int64(draft.limitMinutes),
          direction:
              draft.quotaDirection == QuotaDirection.QUOTA_DIRECTION_UNSPECIFIED
              ? QuotaDirection.QUOTA_DIRECTION_REACHED
              : draft.quotaDirection,
          countMedia: countMedia,
          pool: pool,
          counted:
              draft.quotaDirection == QuotaDirection.QUOTA_DIRECTION_NOT_REACHED
              ? [for (final t in draft.goalTargets) selectorFromTarget(t)]
              : const [],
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

void readGateSkippingSpecial(
  Gate gate,
  void Function(Gate gate) visit, {
  required void Function(LychnikonGateMatch found) onLychnikon,
  required void Function(HealthConnectGateMatch found) onHealth,
  required void Function(WearableGateMatch found) onWearable,
  required void Function(CalendarGateMatch found) onCalendar,
  required void Function(LocationGateMatch found) onLocation,
  required void Function(NetworkGateMatch found) onNetwork,
  required void Function(BluetoothGateMatch found) onBluetooth,
}) {
  final foundLychnikon = extractLychnikonGate(gate);
  if (foundLychnikon != null) {
    onLychnikon(foundLychnikon);
    return;
  }
  final foundHealth = extractHealthConnectGate(gate);
  if (foundHealth != null) {
    onHealth(foundHealth);
    return;
  }
  final foundWearable = extractWearableGate(gate);
  if (foundWearable != null) {
    onWearable(foundWearable);
    return;
  }
  final foundCalendar = extractCalendarGate(gate);
  if (foundCalendar != null) {
    onCalendar(foundCalendar);
    return;
  }
  final foundLocation = extractLocationGate(gate);
  if (foundLocation != null) {
    onLocation(foundLocation);
    return;
  }
  final foundNetwork = extractNetworkGate(gate);
  if (foundNetwork != null) {
    onNetwork(foundNetwork);
    return;
  }
  final foundBluetooth = extractBluetoothGate(gate);
  if (foundBluetooth != null) {
    onBluetooth(foundBluetooth);
    return;
  }
  switch (gate.whichKind()) {
    case Gate_Kind.all:
      for (final child in gate.all.gates) {
        readGateSkippingSpecial(
          child,
          visit,
          onLychnikon: onLychnikon,
          onHealth: onHealth,
          onWearable: onWearable,
          onCalendar: onCalendar,
          onLocation: onLocation,
          onNetwork: onNetwork,
          onBluetooth: onBluetooth,
        );
      }
    case Gate_Kind.any:
      for (final child in gate.any.gates) {
        readGateSkippingSpecial(
          child,
          visit,
          onLychnikon: onLychnikon,
          onHealth: onHealth,
          onWearable: onWearable,
          onCalendar: onCalendar,
          onLocation: onLocation,
          onNetwork: onNetwork,
          onBluetooth: onBluetooth,
        );
      }
    default:
      visit(gate);
  }
}
