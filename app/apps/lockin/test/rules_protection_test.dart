import 'fakes/repo_fakes.dart';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/main.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

PolicyBundle _bundle({required bool on}) {
  final commitment = deviceCommitment()
    ..activeLevelId = on ? deviceLockLevelId : offLevelId;
  return PolicyBundle(
    commitment: commitment,
    flows: [
      Flow(id: 'reddit', title: 'Reddit', enabled: true),
      Flow(
        id: 'qs-vpn',
        title: 'VPN tile',
        enabled: on,
        tags: ['lockin.guard'],
      ),
      Flow(
        id: 'settings-guard',
        title: 'Settings',
        enabled: on,
        tags: ['lockin.guard'],
      ),
    ],
  );
}

Future<void> _pump(WidgetTester tester, PolicyBundle bundle) async {
  final policy = FakePolicyRepo()..bundle = bundle.writeToBuffer();
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        enforcerProvider.overrideWithValue(Enforcer()),
        policyRepoProvider.overrideWithValue(policy),
      ],
      child: const LockinApp(),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('guard flows are not rules and show in the strip while on', (
    tester,
  ) async {
    await _pump(tester, _bundle(on: true));

    expect(find.text('Protection on'), findsOneWidget);
    expect(find.text('Guarding VPN tile and Settings.'), findsOneWidget);
    expect(find.text('VPN tile'), findsNothing);
    await tester.scrollUntilVisible(find.text('Reddit'), 200);
    expect(find.text('Reddit'), findsOneWidget);
  });

  testWidgets('the strip offers to turn protection on while off', (
    tester,
  ) async {
    await _pump(tester, _bundle(on: false));

    expect(find.text('Protection off'), findsOneWidget);
    expect(find.text('Settings'), findsOneWidget);
    await tester.tap(find.text('Turn on'));
    await tester.pumpAndSettle();
    expect(find.text('Turn On Protection'), findsWidgets);
  });
}
