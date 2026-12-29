import 'fakes/repo_fakes.dart';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/health/routes.dart';
import 'package:lockin/settings/extensions_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('a tamper record is a row', (tester) async {
    final fake = FakeHealthRepo()
      ..log = TamperLog(
        records: [
          TamperRecord(
            id: 'accessibility-off:1',
            atUnixMs: Int64(1700000000000),
            kind: TamperKind.TAMPER_KIND_ACCESSIBILITY_DISABLED,
            detail: 'Accessibility service is off',
          ),
        ],
      ).writeToBuffer();

    await _pump(tester, fake, '/health/log');

    expect(
      find.text('Accessibility turned off. Accessibility service is off'),
      findsOneWidget,
    );
    expect(find.text('Rule: No rule recorded'), findsOneWidget);
    expect(find.textContaining('When:'), findsOneWidget);
  });

  testWidgets('empty tamper log has no fake rows', (tester) async {
    await _pump(tester, FakeHealthRepo(), '/health/log');

    expect(find.text('No tamper records.'), findsOneWidget);
    expect(find.textContaining('Rule:'), findsNothing);
    expect(find.textContaining('When:'), findsNothing);
    expect(find.textContaining('Settings changed'), findsNothing);
    expect(find.textContaining('Accessibility turned off'), findsNothing);
    expect(find.textContaining('Browser extension missing'), findsNothing);
    expect(find.byType(LockinCard), findsNothing);
  });

  testWidgets('tapping Extensions opens the list', (tester) async {
    await _pump(tester, FakeHealthRepo(), '/health');

    final extensions = find.text('Extensions');
    expect(find.text('No browser extension paired'), findsOneWidget);
    await tester.ensureVisible(extensions);
    await tester.tap(extensions);
    for (var i = 0; i < 8; i++) {
      await tester.pump();
      if (find.text('Installed').evaluate().isNotEmpty) break;
    }

    expect(find.text('Installed'), findsOneWidget);
    expect(find.text('Permissions'), findsNothing);
  });
}

Future<void> _pump(
  WidgetTester tester,
  FakeHealthRepo fake,
  String location,
) async {
  final router = GoRouter(
    initialLocation: location,
    routes: [
      ...healthRoutes,
      GoRoute(
        path: '/settings/extensions',
        builder: (context, state) => const ExtensionsPage(),
      ),
    ],
  );
  addTearDown(router.dispose);
  final fakeNetwork = FakeNetworkRepo()
    ..runtimeBytes = NetworkRuntimeState(
      androidCapture: CaptureState.CAPTURE_STATE_ABSENT,
    ).writeToBuffer();
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        healthRepoProvider.overrideWithValue(fake),
        networkRepoProvider.overrideWithValue(fakeNetwork),
        commitmentRepoProvider.overrideWithValue(
          FakeCommitmentRepo()..current = deviceCommitment().writeToBuffer(),
        ),
      ],
      child: MaterialApp.router(
        theme: LockinTheme.dark(),
        routerConfig: router,
      ),
    ),
  );
  for (var i = 0; i < 8; i++) {
    await tester.pump();
  }
}
