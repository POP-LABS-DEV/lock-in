import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/enforcer_provider.dart';
import 'package:lockin/rules_page.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

void main() {
  testWidgets(
    'wide Linux Rules home shows shortcuts including VPN and routes taps',
    (tester) async {
      debugLinuxDesktopOverride = true;
      addTearDown(() => debugLinuxDesktopOverride = null);
      tester.view.physicalSize = const Size(1280, 900);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      final visited = <String>[];
      final router = GoRouter(
        routes: [
          GoRoute(path: '/', builder: (_, _) => const RulesPage()),
          for (final route in [
            '/network',
            '/rules/night',
            '/rules/profiles',
            '/rules/review',
            '/settings/device',
            '/settings/browsers',
            '/settings/devices',
          ])
            GoRoute(
              path: route,
              builder: (_, _) {
                visited.add(route);
                return Scaffold(body: Text('route:$route'));
              },
            ),
        ],
      );

      final policy = FakePolicyRepo()
        ..bundle = PolicyBundle(
          commitment: deviceCommitment()..activeLevelId = deviceLockLevelId,
        ).writeToBuffer();

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            enforcerProvider.overrideWithValue(Enforcer()),
            policyRepoProvider.overrideWithValue(policy),
            deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
            networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
            linkRepoProvider.overrideWithValue(FakeLinkRepo()),
            healthRepoProvider.overrideWithValue(FakeHealthRepo()),
          ],
          child: MaterialApp.router(routerConfig: router),
        ),
      );
      await tester.pumpAndSettle();

      // Quick Linux shortcuts including VPN are visible instead of empty slots.
      expect(find.text('VPN'), findsOneWidget);
      expect(find.text('VPN upstreams and site blocks'), findsOneWidget);
      expect(find.text('Night'), findsOneWidget);
      expect(find.text('Profiles'), findsOneWidget);
      expect(find.text('Review'), findsOneWidget);
      expect(find.text('Browsers'), findsOneWidget);
      expect(find.text('Devices'), findsOneWidget);

      // Tapping VPN opens /network directly.
      await tester.tap(find.text('VPN'));
      await tester.pumpAndSettle();
      expect(visited.last, '/network');

      router.pop();
      await tester.pumpAndSettle();

      // Protection card still opens /settings/device.
      await tester.tap(find.text('Protection on'));
      await tester.pumpAndSettle();
      expect(visited.last, '/settings/device');

      router.pop();
      await tester.pumpAndSettle();

      // Review shortcut opens /rules/review.
      await tester.tap(find.text('Review'));
      await tester.pumpAndSettle();
      expect(visited.last, '/rules/review');

      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pump(const Duration(seconds: 6));
    },
  );

  testWidgets('polished Rules home cards preserve all tap targets', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    var protectionTapped = 0;
    var reviewTapped = 0;
    var blocksTapped = 0;
    var vpnTapped = 0;

    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: RulesHomeScreen(
          protection: ProtectionStrip(
            on: true,
            title: 'Protection on',
            detail: 'Guarding Settings and VPN.',
            onTap: () => protectionTapped += 1,
          ),
          usageSummary: UsageSnapshotCard(
            data: const UsageSnapshotData(
              todayMs: 5 * 3600000 + 54 * 60000,
              weekMs: 28 * 3600000,
              blocksToday: 3,
              dailySeries: [100, 200, 300],
            ),
            onTap: () => reviewTapped += 1,
          ),
          activeBlocks: ActiveBlocksCard(
            groups: const [
              ActiveBlockGroupView(
                flowId: 'evening',
                title: 'Evening Prayers',
                cause: 'Missed',
                entries: [
                  ActiveBlockEntry(
                    id: 'd1',
                    flowId: 'evening',
                    targetKey: 'com.discord',
                    title: 'Discord',
                    untilLabel: 'Until Thursday 4:00 AM',
                    untilUnixMs: 1,
                  ),
                ],
              ),
            ],
            onOpen: () => blocksTapped += 1,
          ),
          onNetwork: () => vpnTapped += 1,
          onNight: () {},
          onProfiles: () {},
          onReview: () {},
          onBrowsers: () {},
          onDevices: () {},
        ),
      ),
    );
    await tester.pump();

    await tester.tap(find.text('Protection on'));
    await tester.tap(find.text('5h 54m'));
    await tester.tap(find.byKey(const Key('active-blocks-card')));
    await tester.tap(find.text('VPN'));
    await tester.pump();

    expect(protectionTapped, 1);
    expect(reviewTapped, 1);
    expect(blocksTapped, 1);
    expect(vpnTapped, 1);
  });
}
