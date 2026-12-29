part of 'ledger.dart';

/// Live ledger for one saved night plan.
BuddyLedger ledgerFromNightPlan(
  NightPlan plan, {
  required Partnership partnership,
  String deviceId = 'this-phone',
  NightRuntime? runtime,
  void Function(Grant grant)? onGrant,
  PassEngine? passEngine,
}) {
  final budget = plan.hasPasses() ? plan.passes : PassBudget();
  final enabled = plan.enabled;

  final ledger = BuddyLedger(
    stack: enabled && budget.hasUnlock()
        ? budget.unlock.deepCopy()
        : BarrierStack(),
    partnership: partnership,
    passesPerNight: enabled ? budget.passesPerNight : 0,
    minutesPerPass: budget.minutesPerPass,
    planId: plan.id.isEmpty ? 'night' : plan.id,
    deviceId: deviceId,
    onGrant: onGrant,
    passEngine: passEngine,
  );

  if (enabled && runtime != null) {
    for (final grant in runtime.grants) {
      if (_isNightPass(grant) &&
          grant.scope.nightPass.nightPlanId == ledger.planId) {
        ledger.grants.add(grant.deepCopy());
      }
    }
  }
  return ledger;
}

/// The night the pass count belongs to changed.
/// Note: With native pass engine migration, night rollover & budget tracking
/// are authoritative in Rust (`night_runtime.rs`).
void rollNight(BuddyLedger ledger, int nowMs) {}

void writeNightFile(BuddyLedger ledger) {}

void applyNightSave(BuddyLedger ledger, NightPlan plan) {
  ledger.planId = plan.id.isEmpty ? 'night' : plan.id;
  final budget = plan.hasPasses() ? plan.passes : PassBudget();
  ledger.minutesPerPass = budget.minutesPerPass;
  if (!plan.enabled) {
    ledger.passesPerNight = 0;
    ledger.stack = BarrierStack();
    ledger.grants.removeWhere(
      (grant) =>
          _isNightPass(grant) &&
          grant.scope.nightPass.nightPlanId == ledger.planId,
    );
    return;
  }
  ledger.passesPerNight = budget.passesPerNight;
  ledger.stack = budget.hasUnlock() ? budget.unlock.deepCopy() : BarrierStack();
}

bool _isNightPass(Grant grant) {
  return grant.hasScope() &&
      grant.scope.whichKind() == GrantScope_Kind.nightPass;
}
