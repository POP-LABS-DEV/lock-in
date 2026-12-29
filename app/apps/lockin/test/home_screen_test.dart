import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/main.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

import 'fakes/fake_commitment_repo.dart';

void main() {
  testWidgets('home is the rules screen', (tester) async {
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

    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    expect(find.text('Protection off'), findsOneWidget);
    expect(find.text('Device Protection'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('VPN Upstreams'),
      300,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('VPN Upstreams'), findsOneWidget);
  });
}
