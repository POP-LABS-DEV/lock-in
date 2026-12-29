import 'dart:typed_data';

import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../rule_save.dart';
import 'days.dart';
import 'save_flow.dart';

/// Buddy, then a wait and a typed line, for a night that has no unlock yet.
BarrierStack defaultNightUnlock() {
  return BarrierStack(
    offlineAfterMinutes: 15,
    paths: [UnlockPath(id: 'buddy', buddy: BuddyPath(minApprovals: 1))],
    offline: BarrierStack(
      paths: [
        UnlockPath(id: 'offline-wait', wait: WaitPath(minutes: 60)),
        UnlockPath(
          id: 'offline-type',
          typedText: TypedTextPath(custom: 'I still want this open.'),
        ),
      ],
    ),
  );
}

NightPlan nightFromDraft(NightDraft draft, {NightPlan? base}) {
  final plan = base?.deepCopy() ?? NightPlan();
  final keptUnlock = plan.hasPasses() && plan.passes.hasUnlock()
      ? plan.passes.unlock.deepCopy()
      : null;
  plan
    ..id = draft.id.isEmpty ? 'night' : draft.id
    ..enabled = draft.enabled
    ..lightsOutMinute = draft.lightsOut
    ..wakeMinute = draft.wake
    ..windDownMinutes = draft.windDown
    ..passes = PassBudget(
      passesPerNight: draft.passes,
      minutesPerPass: draft.passMinutes,
      unlock: keptUnlock ?? defaultNightUnlock(),
      budgetMinutes: draft.budgetMinutes,
      deadMinutes: draft.deadMinutes,
    );
  if (draft.profileId.isNotEmpty) plan.profileId = draft.profileId;
  plan.days
    ..clear()
    ..addAll(dayValues(draft.days));
  plan.allowed
    ..clear()
    ..addAll([
      for (final app in draft.allowed)
        SelectorRef(
          extensionId: appsExtensionId,
          kind: 'app',
          key: app.package.isEmpty ? app.name : app.package,
          label: app.name,
        ),
    ]);
  plan.ramp
    ..clear()
    ..addAll(_ramp());
  plan.clearRelease();
  return plan;
}

String? nightRefusal(NightDraft draft) {
  if (draft.days.isEmpty) {
    return 'Night was not saved. Pick at least one day.';
  }
  if (draft.lightsOut == draft.wake) {
    return 'Night was not saved. Lights out and wake are the same time.';
  }
  if (draft.windDown < 0 || draft.windDown > 180) {
    return 'Night was not saved. Wind down is 0 to 180 minutes.';
  }
  if (draft.windDown >= _daytimeGap(draft.lightsOut, draft.wake)) {
    return 'Night was not saved. Wind down reaches the previous wake.';
  }
  if (draft.passes < 0 || draft.passes > 15) {
    return 'Night was not saved. Passes are 0 to 15.';
  }
  if (draft.passMinutes < 5 || draft.passMinutes > 30) {
    return 'Night was not saved. Pass length is 5 to 30 minutes.';
  }
  final budget = draft.budgetMinutes;
  if (budget != 0 && (budget < 5 || budget > 180)) {
    return 'Night was not saved. The pass budget is off, or 5 to 180 minutes.';
  }
  if (budget > 0 && budget < draft.passMinutes) {
    return 'Night was not saved. The pass budget is shorter than a pass.';
  }
  if (draft.deadMinutes < 0 || draft.deadMinutes > 60) {
    return 'Night was not saved. Dead time is 0 to 60 minutes.';
  }
  return null;
}

/// Daytime from wake to the next lights-out. `(lightsOut - wake) mod 1440`.
int _daytimeGap(int lightsOut, int wake) {
  final gap = (lightsOut - wake) % 1440;
  return gap < 0 ? gap + 1440 : gap;
}

NightDraft nightDraftFrom(
  NightPlan plan,
  PolicyBundle bundle, {
  Map<String, Uint8List> icons = const {},
}) {
  final days = dayIndexes(plan.days);
  final rules = <String>[
    for (final flow in bundle.flows)
      if (plan.profileId.isNotEmpty && flow.profileId == plan.profileId)
        flow.summary.isEmpty ? flow.title : flow.summary,
  ];
  final passes = plan.hasPasses() ? plan.passes.passesPerNight : 0;
  final passMinutes = plan.hasPasses() && plan.passes.minutesPerPass > 0
      ? plan.passes.minutesPerPass
      : 10;
  final budgetMinutes = plan.hasPasses() ? plan.passes.budgetMinutes : 0;
  final deadMinutes = plan.hasPasses() ? plan.passes.deadMinutes : 0;
  return NightDraft(
    id: plan.id.isEmpty ? 'night' : plan.id,
    enabled: plan.enabled,
    days: days.isEmpty ? const {0, 1, 2, 3, 4, 5, 6} : days,
    lightsOut: plan.lightsOutMinute,
    wake: plan.wakeMinute,
    windDown: plan.windDownMinutes,
    allowed: [
      for (final select in plan.allowed)
        AllowedApp(
          name: select.label.isEmpty ? select.key : select.label,
          package: select.key,
          reason: select.key,
          icon: iconForPackage(select.key),
          image: icons[select.key],
        ),
    ],
    passes: passes,
    passMinutes: passMinutes,
    budgetMinutes: budgetMinutes,
    deadMinutes: deadMinutes,
    rules: rules.where((rule) => rule.isNotEmpty).toList(),
    profileId: plan.profileId,
  );
}

/// One step: the block at lights-out. Wind-down is a warning only, so nothing eases
/// the user in before the block and the screen keeps its colour until lights-out.
List<RampStep> _ramp() => [
  RampStep(minutesBeforeLightsOut: 0, response: _blockStep()),
];

ResponseStep _blockStep() => ResponseStep(block: BlockAction());
