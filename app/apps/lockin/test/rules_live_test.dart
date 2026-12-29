import 'fakes/repo_fakes.dart';

import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/policy_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/app_lock.dart';
import 'package:lockin/main.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  testWidgets('home shows fake flows', (tester) async {
    final repo = FakePolicyRepo()..bundle = _bundle();
    await _pump(tester, repo);

    await tester.scrollUntilVisible(
      find.text('Instagram and TikTok are blocked after 9:00 pm.'),
      200,
    );
    expect(
      find.text('Instagram and TikTok are blocked after 9:00 pm.'),
      findsOneWidget,
    );
    expect(find.text('Social'), findsOneWidget);
    expect(find.text('Night'), findsWidgets);
  });

  testWidgets('enable flips the stored flow', (tester) async {
    final repo = FakePolicyRepo()..bundle = _bundle();
    await _pump(tester, repo);

    await tester.scrollUntilVisible(find.byType(Switch), 200);
    await tester.tap(find.byType(Switch));
    await tester.pumpAndSettle();
    await tester.tap(find.textContaining('Turn Off'));
    await tester.pumpAndSettle();

    final flow = PolicyBundle.fromBuffer(repo.bundle).flows.single;
    expect(flow.id, 'social');
    expect(flow.enabled, isFalse);
    expect(flow.summary, 'Instagram and TikTok are blocked after 9:00 pm.');
    expect(flow.title, 'Social');
  });

  testWidgets('missingGrant navigates to the grant route', (tester) async {
    final repo = _GrantOnDisable()..bundle = _bundle();
    await _pump(tester, repo);

    await tester.scrollUntilVisible(find.byType(Switch), 200);
    await tester.tap(find.byType(Switch));
    await tester.pumpAndSettle();
    await tester.tap(find.textContaining('Turn Off'));
    await tester.pumpAndSettle();

    expect(find.text('Allow a rule edit.'), findsWidgets);
    expect(PolicyBundle.fromBuffer(repo.bundle).flows.single.enabled, isTrue);
  });

  testWidgets('night save calls the fake', (tester) async {
    final repo = _CountingNights();
    await _pump(tester, repo, enforcer: _NightEnforcer(active: false));

    final night = find.text('Lights out, wake, and what is allowed at night');
    await tester.ensureVisible(night);
    await tester.tap(night);
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.text('Save Night Contract'));
    await tester.tap(find.text('Save Night Contract'));
    await tester.pumpAndSettle();

    expect(repo.nightCalls, 1);
    final plan = PolicyBundle.fromBuffer(repo.bundle).nightPlans.single;
    expect(plan.id, 'night');
    expect(plan.enabled, isFalse);
    expect(plan.scheduleOnly, isTrue);
    expect(plan.sharedEnabled, isTrue);
    expect(plan.lightsOutMinute, 21 * 60);
    expect(plan.wakeMinute, 7 * 60);
    expect(plan.days, hasLength(7));
  });

  testWidgets(
    'locked shell offers only Night recovery without editing policy',
    (tester) async {
      deviceLockPromptCount = 0;
      final repo = _CountingNights();
      final enforcer = _NightEnforcer();
      appLockEnabled.value = true;
      addTearDown(() => appLockEnabled.value = false);
      await _pump(
        tester,
        repo,
        enforcer: enforcer,
        commitment: FakeCommitmentRepo(),
      );

      expect(find.text('Lock-In Is Locked'), findsOneWidget);
      expect(find.text('Shared Schedule'), findsNothing);
      expect(find.text('Save Device Settings'), findsNothing);
      expect(deviceLockPromptCount, 0);
      await tester.tap(find.text('End tonight'));
      await tester.pumpAndSettle();
      expect(enforcer.disarms, 0);
      expect(
        find.text('Night ends on this device until wake. Other rules stay on.'),
        findsOneWidget,
      );
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(enforcer.disarms, 0);
      await tester.tap(find.text('End tonight'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('End tonight'));
      await tester.pumpAndSettle();

      expect(enforcer.disarms, 1);
      expect(repo.nightCalls, 0);
      expect(find.textContaining('Ended until'), findsOneWidget);
      expect(find.text('Lock-In Is Locked'), findsOneWidget);
      expect(find.text('Shared Schedule'), findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets('the lock screen waits to ask for the password', (tester) async {
    deviceLockPromptCount = 0;
    appLockEnabled.value = true;
    addTearDown(() {
      appLockEnabled.value = false;
      deviceLockPromptCount = 0;
    });
    await _pump(
      tester,
      _CountingNights(),
      enforcer: _NightEnforcer(),
      commitment: FakeCommitmentRepo(),
    );

    expect(deviceLockPromptCount, 0);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await tester.pump();
    expect(deviceLockPromptCount, 0);
    await tester.tap(find.text('Unlock Lock-In'));
    await tester.pump();
    expect(deviceLockPromptCount, 1);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('ending tonight waits until protection passes', (tester) async {
    final enforcer = _NightEnforcer();
    final commitments = FakeCommitmentRepo()
      ..current = _protected().writeToBuffer();
    appLockEnabled.value = true;
    addTearDown(() => appLockEnabled.value = false);
    await _pump(
      tester,
      _CountingNights(),
      enforcer: enforcer,
      commitment: commitments,
    );

    await tester.tap(find.text('End tonight'));
    await tester.pumpAndSettle();
    expect(enforcer.disarms, 0);
    expect(
      find.textContaining('Device Protection has to pass'),
      findsOneWidget,
    );
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();

    expect(enforcer.disarms, 1);
    expect(find.text('Lock-In Is Locked'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });
}

Uint8List _bundle() {
  return PolicyBundle(
    flows: [
      Flow(
        id: 'social',
        title: 'Social',
        summary: 'Instagram and TikTok are blocked after 9:00 pm.',
        enabled: true,
        tags: const ['Night'],
      ),
    ],
  ).writeToBuffer();
}

Future<void> _pump(
  WidgetTester tester,
  PolicyRepo repo, {
  Enforcer? enforcer,
  CommitmentRepo? commitment,
}) {
  return tester
      .pumpWidget(
        ProviderScope(
          overrides: [
            policyRepoProvider.overrideWithValue(repo),
            networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
            deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
            linkRepoProvider.overrideWithValue(FakeLinkRepo()),
            healthRepoProvider.overrideWithValue(FakeHealthRepo()),
            if (enforcer != null) enforcerProvider.overrideWithValue(enforcer),
            if (commitment != null)
              commitmentRepoProvider.overrideWithValue(commitment),
          ],
          child: const LockinApp(),
        ),
      )
      .then((_) => tester.pumpAndSettle());
}

class _NightEnforcer extends Enforcer {
  _NightEnforcer({this.active = true});

  final bool active;
  int disarms = 0;

  @override
  Future<NightStatus> nightStatus() async => active
      ? NightStatus(
          phase: disarms == 0
              ? NightPhase.NIGHT_PHASE_LIGHTS_OUT
              : NightPhase.NIGHT_PHASE_DISARMED,
          occurrence: NightOccurrence(planId: 'night@desktop'),
          schedule: NightPlan(
            id: 'night',
            lightsOutMinute: 1320,
            wakeMinute: 420,
          ),
        )
      : NightStatus();

  @override
  Future<int> disarmNight(AlarmUnlockProof proof) async {
    disarms++;
    return 0;
  }
}

Commitment _protected() {
  final commitment = deviceCommitment()..activeLevelId = deviceLockLevelId;
  for (final level in commitment.levels) {
    if (level.id != deviceLockLevelId) continue;
    level.unlock = BarrierStack(
      paths: [UnlockPath(id: passphrasePathId, password: PasswordPath())],
    );
  }
  return commitment;
}

class _GrantOnDisable extends FakePolicyRepo {
  @override
  Future<EditResult> applyFlow(Uint8List flow, {bool remove = false}) async {
    if (!Flow.fromBuffer(flow).enabled) {
      return const EditResult.missingGrant('FLOW_EDIT');
    }
    return super.applyFlow(flow, remove: remove);
  }
}

class _CountingNights extends FakePolicyRepo {
  int nightCalls = 0;

  @override
  Future<EditResult> applyNight(Uint8List plan) async {
    nightCalls += 1;
    return super.applyNight(plan);
  }
}
