import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/policy_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/main.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'fakes/repo_fakes.dart';

void main() {
  testWidgets('Night Contract shows saved confirmation after successful save', (
    tester,
  ) async {
    final repo = FakePolicyRepo();
    await _pump(tester, repo);

    await tester.tap(find.text('Night'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('night-saved-banner')), findsNothing);

    await tester.tap(find.text('Save Night Contract'));
    await tester.pumpAndSettle();

    expect(find.byKey(const Key('night-saved-banner')), findsOneWidget);
    expect(find.text('Night Contract saved.'), findsOneWidget);

    await tester.tap(find.byTooltip('Dismiss'));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('night-saved-banner')), findsNothing);
  });

  testWidgets('Night Contract shows error and no confirmation on failed save', (
    tester,
  ) async {
    final repo = _RefusingNightRepo();
    await _pump(tester, repo);

    await tester.tap(find.text('Night'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Save Night Contract'));
    await tester.pumpAndSettle();

    expect(find.byKey(const Key('night-saved-banner')), findsNothing);
    expect(find.text('Night Contract saved.'), findsNothing);
    expect(find.textContaining('disk full'), findsOneWidget);
  });

  testWidgets(
    'Night Contract clears prior saved confirmation when save fails',
    (tester) async {
      final repo = _RefusingNightRepo()..refuse = false;
      await _pump(tester, repo);

      await tester.tap(find.text('Night'));
      await tester.pumpAndSettle();

      await tester.tap(find.text('Save Night Contract'));
      await tester.pumpAndSettle();
      expect(find.text('Night Contract saved.'), findsOneWidget);

      repo.refuse = true;
      await tester.tap(find.text('Save Night Contract'));
      await tester.pumpAndSettle();

      expect(find.byKey(const Key('night-saved-banner')), findsNothing);
      expect(find.text('Night Contract saved.'), findsNothing);
      expect(find.textContaining('disk full'), findsOneWidget);
    },
  );
}

Future<void> _pump(WidgetTester tester, PolicyRepo repo) async {
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        policyRepoProvider.overrideWithValue(repo),
        networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
        deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
        linkRepoProvider.overrideWithValue(FakeLinkRepo()),
        healthRepoProvider.overrideWithValue(FakeHealthRepo()),
        enforcerProvider.overrideWithValue(_IdleNightEnforcer()),
      ],
      child: const LockinApp(),
    ),
  );
  await tester.pumpAndSettle();
}

class _IdleNightEnforcer extends Enforcer {
  @override
  Future<NightStatus> nightStatus() async => NightStatus();
}

class _RefusingNightRepo extends FakePolicyRepo {
  bool refuse = true;

  @override
  Future<EditResult> applyNight(Uint8List plan) async {
    if (refuse) return const EditResult.refused('disk full');
    return super.applyNight(plan);
  }
}
