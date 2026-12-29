import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/main.dart';
import 'package:lockin/onboarding/onboarding.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

import 'fakes/fake_commitment_repo.dart';

void main() {
  testWidgets('first run shows setup and every step can be passed', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(800, 1800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    final onboarding = Onboarding(step: 0);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          enforcerProvider.overrideWithValue(Enforcer()),
          commitmentRepoProvider.overrideWithValue(
            FakeCommitmentRepo()..current = deviceCommitment().writeToBuffer(),
          ),
          onboardingProvider.overrideWith((ref) => onboarding),
        ],
        child: const LockinApp(),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Create rule'), findsNothing);
    expect(find.text('0 OF 4 DONE'), findsOneWidget);
    await tester.tap(find.text('Start setup'));
    await tester.pumpAndSettle();

    expect(find.text('Step 1 of 4'), findsOneWidget);
    expect(find.text('Turn on notifications'), findsOneWidget);
    await tester.tap(find.text('Do this later'));
    await tester.pumpAndSettle();

    expect(find.text('Step 2 of 4'), findsOneWidget);
    await tester.tap(find.text('Skip'));
    await tester.pumpAndSettle();

    expect(find.text('Step 3 of 4'), findsOneWidget);
    expect(find.text('Optional'), findsWidgets);
    await tester.tap(find.text('Skip for now'));
    await tester.pumpAndSettle();

    expect(find.text('Turn On Protection'), findsOneWidget);
    await tester.tap(find.text('Not now'));
    await tester.pumpAndSettle();

    expect(onboarding.done, isTrue);
    expect(find.text('Create rule'), findsOneWidget);
  });

  testWidgets('a finished setup opens on the rules', (tester) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          enforcerProvider.overrideWithValue(Enforcer()),
          commitmentRepoProvider.overrideWithValue(
            FakeCommitmentRepo()..current = deviceCommitment().writeToBuffer(),
          ),
        ],
        child: const LockinApp(),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Create rule'), findsOneWidget);
  });
}
