import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin/settings/legal_page.dart';
import 'package:lockin/settings/routes.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

void main() {
  testWidgets('Settings routes open Data & Relay Security and Legal screens', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(800, 2400));
    addTearDown(() => tester.binding.setSurfaceSize(null));

    final router = GoRouter(
      initialLocation: '/settings',
      routes: settingsRoutes,
    );
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          deviceRepoProvider.overrideWithValue(
            FakeDeviceRepo()..current = DeviceState().writeToBuffer(),
          ),
          commitmentRepoProvider.overrideWithValue(
            FakeCommitmentRepo()..current = Commitment().writeToBuffer(),
          ),
          policyRepoProvider.overrideWithValue(
            FakePolicyRepo()..bundle = PolicyBundle().writeToBuffer(),
          ),
          settingsClockProvider.overrideWithValue(() => 0),
        ],
        child: MaterialApp.router(
          theme: LockinTheme.dark(),
          routerConfig: router,
        ),
      ),
    );
    await tester.pump();
    await tester.pump();

    expect(find.text('PRIVACY & LEGAL'), findsOneWidget);
    expect(find.text('Data & Relay Security'), findsOneWidget);
    expect(find.text('Privacy Policy & Legal'), findsOneWidget);

    await tester.tap(find.text('Data & Relay Security'));
    await tester.pumpAndSettle();
    expect(find.text('End-to-End Encrypted'), findsOneWidget);
    expect(find.text('HOW THE RELAY WORKS'), findsOneWidget);

    await tester.scrollUntilVisible(
      find.text('Privacy Policy, Terms & Licenses'),
      400,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.tap(find.text('Privacy Policy, Terms & Licenses'));
    await tester.pumpAndSettle();
    expect(find.text('Privacy & Legal'), findsOneWidget);
    expect(find.text('1. Overview & No-Account Identity'), findsOneWidget);

    await tester.tap(find.text('Terms'));
    await tester.pump();
    expect(find.text('1. Purpose of Lock-In'), findsOneWidget);
  });

  test('LegalPage.tabFromQuery maps query values safely', () {
    expect(LegalPage.tabFromQuery(null), LegalTab.privacy);
    expect(LegalPage.tabFromQuery('privacy'), LegalTab.privacy);
    expect(LegalPage.tabFromQuery('terms'), LegalTab.terms);
    expect(LegalPage.tabFromQuery('TERMS'), LegalTab.terms);
    expect(LegalPage.tabFromQuery('licenses'), LegalTab.licenses);
    expect(LegalPage.tabFromQuery('unknown'), LegalTab.privacy);
  });
}
