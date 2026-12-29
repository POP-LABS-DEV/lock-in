import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/legacy.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../data/edit_result.dart';
import '../data/policy_repo.dart';
import '../rules/decode.dart';
import 'buddy_channel.dart';
import 'ledger.dart';
import 'pass_engine.dart';

final buddyLedgerProvider = ChangeNotifierProvider<BuddyLedger>(
  (ref) => BuddyLedger.night(),
);

/// The enabled night plan, or null when night is off.
NightPlan? enabledNightPlan(PolicyBundle bundle, {String? deviceId}) {
  for (final plan in bundle.nightPlans) {
    if (plan.id.isEmpty) continue;
    if (!plan.hasDeviceSetup()) {
      if (deviceId == null && !plan.scheduleOnly && plan.enabled) return plan;
      continue;
    }
    final setup = plan.deviceSetup;
    if (setup.deviceId != deviceId || !setup.enabled) continue;
    final schedule = bundle.nightPlans
        .where((row) => row.id == setup.scheduleId && !row.hasDeviceSetup())
        .firstOrNull;
    if (schedule == null ||
        !(schedule.scheduleOnly ? schedule.sharedEnabled : schedule.enabled)) {
      continue;
    }
    final effective = plan.deepCopy()
      ..enabled = true
      ..windDownMinutes = schedule.windDownMinutes
      ..days.clear()
      ..days.addAll(schedule.days);
    if (!setup.overrideSchedule) {
      effective
        ..lightsOutMinute = schedule.lightsOutMinute
        ..wakeMinute = schedule.wakeMinute;
    }
    if (!effective.hasPasses() && schedule.hasPasses()) {
      effective.passes = schedule.passes.deepCopy();
    }
    return effective;
  }
  return null;
}

/// Writes [stack] into the night plan Rust reads for `buddy_needed`.
Future<EditResult> persistNightUnlock(
  PolicyRepo repo,
  BarrierStack stack, {
  String planId = '',
}) async {
  final bundle = decodeBundle(await repo.readBundle());
  NightPlan? plan;
  if (planId.isNotEmpty) {
    for (final item in bundle.nightPlans) {
      if (item.id == planId) {
        plan = item;
        break;
      }
    }
  }
  plan ??= enabledNightPlan(bundle);
  if (plan == null) return const EditResult.ok();
  if (!plan.hasPasses()) {
    final scheduleId = plan.deviceSetup.scheduleId;
    final inherited = bundle.nightPlans
        .where((row) => row.id == scheduleId)
        .firstOrNull;
    plan.passes = inherited?.hasPasses() == true
        ? inherited!.passes.deepCopy()
        : PassBudget();
  }
  plan.passes.unlock = stack.deepCopy();
  return repo.applyNight(plan.writeToBuffer());
}

/// Live buddy ledger. The plan and barrier come from the saved bytes. Pass
/// eligibility, budget, and leases come from the native pass engine.
Future<BuddyLedger> liveNightLedger({
  required Enforcer enforcer,
  required Partnership partnership,
  required String deviceId,
}) async {
  PolicyBundle bundle;
  NightRuntime runtime;
  try {
    bundle = await enforcer.readBundle();
    runtime = await enforcer.readNightRuntime();
  } catch (_) {
    bundle = PolicyBundle();
    runtime = NightRuntime();
  }
  return ledgerFromNightPlan(
    enabledNightPlan(bundle, deviceId: deviceId) ??
        NightPlan(id: 'night', enabled: false),
    partnership: partnership,
    deviceId: deviceId,
    runtime: runtime,
    onGrant: (grant) {
      unawaited(enforcer.recordGrant(grant));
    },
    passEngine: EnforcerPassEngine(enforcer),
  );
}

final liveBuddySessionProvider = StateProvider<BuddyChannel?>((ref) => null);

final buddySessionProvider = Provider<BuddyChannel?>(
  (ref) => ref.watch(liveBuddySessionProvider),
);

/// True in the app you open. Widget tests leave it off and keep the in-memory buddy.
final buddyLiveProvider = Provider<bool>((ref) => false);
