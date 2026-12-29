import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/health/optimizations_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

PowerSnapshot _optSnapshot() {
  return PowerSnapshot(
    overall: PowerOverall(batteryUnrestricted: false),
    prefs: LocalPowerPrefs(pauseIdleWatchers: false, coalesceHudUpdates: false),
    optimizations: [
      OptimizationItem(
        id: 'safe_pause_idle_watchers',
        title: 'Pause Idle Watchers',
        summary: 'Suspends extension timers when no enabled rule uses them.',
        impactLabel: 'Save ~10% background CPU',
        estimatedSavingsPct: 10,
        tier: OptimizationTier.OPTIMIZATION_TIER_SAFE_LOCAL,
        prefKey: 'pause_idle_watchers',
        applied: false,
      ),
      OptimizationItem(
        id: 'sys_battery_unrestricted',
        title: 'Allow Unrestricted Background',
        summary: 'Prevents Android Doze restart loops.',
        impactLabel: 'Prevents restart drain',
        estimatedSavingsPct: 8,
        tier: OptimizationTier.OPTIMIZATION_TIER_SYSTEM_SETTING,
        deepLinkRoute: 'permission:battery_optimization',
      ),
      OptimizationItem(
        id: 'policy_screen_interval_rule-shorts',
        title: 'Slow Down Block Shorts Checks',
        summary: 'Samples every 5s.',
        impactLabel: 'Save ~35% vision CPU',
        estimatedSavingsPct: 35,
        tier: OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK,
        deepLinkRoute: '/edit',
        deepLinkArg: 'rule-shorts',
      ),
    ],
  );
}

void main() {
  testWidgets(
    'OptimizationsPage toggles safe prefs inline and deep-links system/policy items',
    (tester) async {
      final powerRepo = FakePowerRepo(initial: _optSnapshot());
      final deviceRepo = FakeDeviceRepo();
      final commitmentRepo = FakeCommitmentRepo();
      String? pushedRoute;

      final router = GoRouter(
        initialLocation: '/health/battery/optimizations',
        routes: [
          GoRoute(
            path: '/health/battery/optimizations',
            builder: (_, _) => const OptimizationsPage(),
          ),
          GoRoute(
            path: '/edit',
            builder: (_, state) {
              pushedRoute = state.uri.toString();
              return const Scaffold(body: Text('Rule Editor'));
            },
          ),
        ],
      );

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            powerRepoProvider.overrideWithValue(powerRepo),
            deviceRepoProvider.overrideWithValue(deviceRepo),
            commitmentRepoProvider.overrideWithValue(commitmentRepo),
          ],
          child: MaterialApp.router(
            theme: LockinTheme.dark(),
            routerConfig: router,
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('QUICK WINS'), findsOneWidget);

      // Open Android battery optimization settings (listed first under Quick Wins).
      await tester.scrollUntilVisible(
        find.text('Open Battery Settings'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('Open Battery Settings'));
      await tester.pumpAndSettle();
      expect(deviceRepo.openedPermissions, contains('battery_optimization'));

      // Toggle safe local preference inline.
      await tester.scrollUntilVisible(
        find.text('Pause Idle Watchers'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('Pause Idle Watchers'));
      await tester.pumpAndSettle();
      expect(powerRepo.appliedPrefs.length, 1);
      expect(powerRepo.appliedPrefs.single.pauseIdleWatchers, isTrue);

      // Deep-link policy tweak to rule editor.
      await tester.scrollUntilVisible(
        find.text('RULE & EXTENSION TWEAKS'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('RULE & EXTENSION TWEAKS'), findsOneWidget);
      await tester.scrollUntilVisible(
        find.text('Slow Down Block Shorts Checks'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('Slow Down Block Shorts Checks'));
      await tester.pumpAndSettle();
      expect(pushedRoute, '/edit?id=rule-shorts');
    },
  );
}
