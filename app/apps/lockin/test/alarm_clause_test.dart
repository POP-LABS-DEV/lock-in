import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/save_alarm.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  const profiles = {'work': 'Work', 'blank': ''};

  test('a window and a profile stop round-trip as quiet clauses', () {
    final saved = AlarmPlan(
      id: 'morning',
      intervalMs: Int64(5 * 60 * 1000),
      ring: AlarmRing(title: 'Morning'),
      activeWindow: WeeklyWindow(startMinute: 7 * 60, endMinute: 8 * 60),
      stop: Gate(
        all: GateList(
          gates: [
            Gate(
              schedule: ScheduleGate(
                windows: [WeeklyWindow(startMinute: 8 * 60, endMinute: 9 * 60)],
              ),
            ),
            Gate(profile: ProfileGate(profileId: 'work')),
          ],
        ),
      ),
    );

    final draft = alarmDraftFrom(saved, profiles: {'work': 'Work'});
    expect(draft.window, isTrue);
    expect(draft.clauses, hasLength(2));
    expect(draft.clauses[0].kind, AlarmClauseKind.window);
    expect(draft.clauses[0].role, AlarmRole.quietWhile);
    expect(draft.clauses[1].profileId, 'work');
    expect(draft.clauses[1].profileLabel, 'Work');

    final again = alarmFromDraft(draft, base: saved);
    expect(again.hasActiveWindow(), isTrue);
    expect(again.activeWindow.startMinute, 7 * 60);
    expect(again.stop.whichKind(), Gate_Kind.all);
    expect(again.stop.all.gates.map((gate) => gate.whichKind()), [
      Gate_Kind.schedule,
      Gate_Kind.profile,
    ]);
    expect(again.stop.all.gates[1].profile.profileId, 'work');
    expect(again.stop.all.gates[1].profile.profileId, isNot('Work'));
    expect(alarmRow(draft).detail, contains('Stops while Work is on.'));
    expect(alarmRow(draft).detail, isNot(contains('work')));
  });

  test('an empty profile title stays untitled and still saves the id', () {
    final saved = AlarmPlan(
      id: 'focus',
      intervalMs: Int64(60000),
      ring: AlarmRing(title: 'Focus'),
      stop: Gate(profile: ProfileGate(profileId: 'blank')),
    );
    final draft = alarmDraftFrom(saved, profiles: profiles);
    expect(draft.clauses.single.profileId, 'blank');
    expect(draft.clauses.single.profileLabel, 'Untitled profile');
    expect(alarmRow(draft).detail, contains('Untitled profile'));
    expect(alarmRow(draft).detail, isNot(contains('blank')));

    final again = alarmFromDraft(draft, base: saved);
    expect(again.stop.profile.profileId, 'blank');
  });

  test('external companion signal require round-trips cleanly', () {
    const habit = AlarmDraft(
      id: 'habit',
      title: 'Habit',
      clauses: [
        AlarmClauseDraft(
          role: AlarmRole.ringWhen,
          kind: AlarmClauseKind.signalDone,
          signalExtensionId: 'com.example.habits',
          signalId: 'morning_done',
          signalLabel: 'Morning habit',
        ),
      ],
    );
    final savedHabit = alarmFromDraft(habit);
    expect(savedHabit.hasRequire(), isTrue);
    expect(
      alarmDraftFrom(savedHabit).clauses.single.signalExtensionId,
      'com.example.habits',
    );

    const draft = AlarmDraft(
      id: 'ready',
      title: 'Ready',
      clauses: [
        AlarmClauseDraft(
          role: AlarmRole.ringWhen,
          kind: AlarmClauseKind.signalDone,
          signalExtensionId: 'example.signal',
          signalId: 'ready',
          signalLabel: 'Ready',
        ),
      ],
    );
    final plan = alarmFromDraft(draft);
    expect(plan.require.whichKind(), Gate_Kind.signal);
    expect(plan.require.signal.extensionId, 'example.signal');
    expect(plan.require.signal.signalId, 'ready');
    expect(plan.require.signal.comparison.op, ComparisonOp.COMPARISON_OP_EQ);
    expect(plan.require.signal.comparison.operand.boolValue, isTrue);
    expect(plan.require.signal.whenMissing, isFalse);
    expect(
      alarmRow(draft).detail,
      'Every 5 minutes. Rings until Ready is done.',
    );

    final loaded = alarmDraftFrom(plan);
    final again = alarmFromDraft(loaded, base: plan);
    expect(again.require.signal.comparison.operand.boolValue, isTrue);
    expect(again.require.signal.whenMissing, isFalse);
  });

  test('a quota and a quiet app round-trip, and usage off is the row', () {
    const draft = AlarmDraft(
      id: 'youtube',
      title: 'YouTube',
      clauses: [
        AlarmClauseDraft(
          role: AlarmRole.ringWhen,
          kind: AlarmClauseKind.quotaReached,
          minutes: 30,
          targets: [RuleTarget(name: 'YouTube', package: 'com.youtube')],
        ),
        AlarmClauseDraft(
          role: AlarmRole.quietWhile,
          kind: AlarmClauseKind.appOpen,
          targets: [
            RuleTarget(name: 'YouTube', package: 'com.youtube'),
            RuleTarget(name: 'Chrome', package: 'com.chrome'),
          ],
        ),
      ],
    );
    final plan = alarmFromDraft(draft);
    expect(
      plan.require.quota.metric,
      QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
    );
    expect(
      plan.require.quota.direction,
      QuotaDirection.QUOTA_DIRECTION_REACHED,
    );
    expect(plan.require.quota.window, QuotaWindow.QUOTA_WINDOW_DAY);
    expect(plan.require.quota.limit.toInt(), 30);
    expect(plan.require.quota.counted.single.key, 'com.youtube');
    expect(plan.quietWhile, hasLength(2));
    expect(plan.quietWhile.first.extensionId, 'lockin.builtin.apps');
    expect(plan.quietWhile.first.kind, 'app');
    expect(plan.quietWhile.map((selector) => selector.key), [
      'com.youtube',
      'com.chrome',
    ]);
    expect(
      alarmRow(draft, usageAccess: false).detail,
      contains('Usage access is off.'),
    );
    expect(
      alarmRow(draft).detail,
      contains('Rings until 30 minutes of YouTube today.'),
    );
    expect(
      alarmRow(draft).detail,
      contains('Stays quiet while YouTube and Chrome are open.'),
    );
  });

  test('two ring conditions become one all gate', () {
    const draft = AlarmDraft(
      id: 'both',
      title: 'Both',
      clauses: [
        AlarmClauseDraft(
          role: AlarmRole.ringWhen,
          kind: AlarmClauseKind.signalDone,
          signalExtensionId: 'example.signal',
          signalId: 'ready',
          signalLabel: 'Ready',
        ),
        AlarmClauseDraft(
          role: AlarmRole.ringWhen,
          kind: AlarmClauseKind.quotaReached,
          metric: AlarmQuotaMetric.opens,
          minutes: 1,
          targets: [RuleTarget(name: 'Anki', package: 'com.ichi2.anki')],
        ),
      ],
    );
    final plan = alarmFromDraft(draft);
    expect(plan.require.whichKind(), Gate_Kind.all);
    expect(plan.require.all.gates[0].whichKind(), Gate_Kind.signal);
    expect(
      plan.require.all.gates[1].quota.metric,
      QuotaMetric.QUOTA_METRIC_OPENS,
    );
  });

  test('a cooldown, a negate, and a keyed signal are copied through', () {
    final cooldown = AlarmPlan(
      id: 'cool',
      intervalMs: Int64(60000),
      ring: AlarmRing(title: 'Cool'),
      stop: Gate(cooldown: CooldownGate(useMinutes: 20, waitMinutes: 5)),
    );
    final fromCool = alarmDraftFrom(cooldown);
    expect(fromCool.clauses, isEmpty);
    final coolAgain = alarmFromDraft(fromCool, base: cooldown);
    expect(coolAgain.stop.whichKind(), Gate_Kind.cooldown);
    expect(coolAgain.stop.cooldown.useMinutes, 20);

    final keyed = AlarmPlan(
      id: 'keyed',
      intervalMs: Int64(60000),
      ring: AlarmRing(title: 'Keyed'),
      require: Gate(
        signal: SignalGate(
          extensionId: 'lockin.builtin.place',
          signalId: 'inside_place',
          key: 'home',
          whenMissing: true,
        ),
      ),
    );
    final fromKeyed = alarmDraftFrom(keyed);
    expect(fromKeyed.clauses, isEmpty);
    final keyedAgain = alarmFromDraft(fromKeyed, base: keyed);
    expect(keyedAgain.require.signal.key, 'home');
    expect(keyedAgain.require.signal.whenMissing, isTrue);

    final negated = AlarmPlan(
      id: 'neg',
      intervalMs: Int64(60000),
      ring: AlarmRing(title: 'Neg'),
      stop: Gate(
        negate: Gate(profile: ProfileGate(profileId: 'work')),
      ),
    );
    final negAgain = alarmFromDraft(alarmDraftFrom(negated), base: negated);
    expect(negAgain.stop.whichKind(), Gate_Kind.negate);
    expect(negAgain.stop.negate.profile.profileId, 'work');
  });

  test('removing an edited stop clears it and leaves an unedited require', () {
    final saved = AlarmPlan(
      id: 'mixed',
      intervalMs: Int64(60000),
      ring: AlarmRing(title: 'Mixed'),
      stop: Gate(
        schedule: ScheduleGate(
          windows: [WeeklyWindow(startMinute: 8 * 60, endMinute: 9 * 60)],
        ),
      ),
      require: Gate(cooldown: CooldownGate(useMinutes: 10, waitMinutes: 2)),
    );
    final draft = alarmDraftFrom(saved);
    expect(draft.clauses.single.kind, AlarmClauseKind.window);
    final cleared = alarmFromDraft(
      AlarmDraft(id: draft.id, title: draft.title, intervalMinutes: 1),
      base: saved,
    );
    expect(cleared.hasStop(), isFalse);
    expect(cleared.require.whichKind(), Gate_Kind.cooldown);
  });

  test('volume round-trips and an unset ring stays full', () {
    const draft = AlarmDraft(id: 'loud', title: 'Loud', volumePercent: 40);
    final plan = alarmFromDraft(draft);
    expect(plan.ring.volumePercent, 40);
    expect(alarmDraftFrom(plan).volumePercent, 40);

    final old = AlarmPlan(
      id: 'old',
      intervalMs: Int64(60000),
      ring: AlarmRing(title: 'Old'),
    );
    expect(alarmDraftFrom(old).volumePercent, 100);
    expect(alarmVolumePercent(0), 100);
    expect(alarmVolumePercent(14), 10);
    expect(alarmVolumePercent(15), 20);
  });
}
