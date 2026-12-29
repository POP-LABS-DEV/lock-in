import 'fakes/repo_fakes.dart';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/link/routes.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('a pending link offers only the allowed installed browser', (
    tester,
  ) async {
    final links = FakeLinkRepo()
      ..current = PendingLink(
        url: 'https://example.com/a',
        allowedAppIds: ['org.mozilla.firefox', 'com.android.chrome'],
        privateChoice: LinkPrivateChoice.LINK_PRIVATE_CHOICE_ON,
      ).writeToBuffer();
    final device = FakeDeviceRepo()
      ..apps = InstalledApps(
        apps: [
          InstalledApp(packageName: 'org.mozilla.firefox', label: 'Firefox'),
          InstalledApp(packageName: 'com.brave.browser', label: 'Brave'),
        ],
      ).writeToBuffer();

    final router = GoRouter(
      routes: [
        GoRoute(path: '/', builder: (_, _) => const SizedBox.shrink()),
        ...linkRoutes,
      ],
    );
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          linkRepoProvider.overrideWithValue(links),
          deviceRepoProvider.overrideWithValue(device),
        ],
        child: MaterialApp.router(
          theme: LockinTheme.dark(),
          routerConfig: router,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Firefox'), findsOneWidget);
    expect(find.text('Chrome'), findsNothing);
    expect(find.text('Brave'), findsNothing);

    await tester.tap(find.text('Open'));
    await tester.pump();

    final opened = links.opened.single;
    expect(opened.appId, 'org.mozilla.firefox');
    expect(opened.url, 'https://example.com/a');
    expect(opened.privateTab, isTrue);
  });
}
