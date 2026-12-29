import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/health/battery_page.dart';
import 'package:lockin/health/optimizations_page.dart';
import 'package:lockin/health/power_mapper.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

PowerSnapshot _sampleSnapshot() {
  return PowerSnapshot(
    window: PowerWindow.POWER_WINDOW_HOURS_24,
    capturedAtUnixMs: Int64(1700000000000),
    overall: PowerOverall(
      cpuMs: Int64(860000),
      estimatedMah: 182.0,
      batterySharePct: 4.2,
      gpsMs: Int64(492000),
      batteryUnrestricted: true,
      sampleSpanMs: Int64(86400000),
      impactLevel: PowerImpactLevel.POWER_IMPACT_LEVEL_MODERATE,
    ),
    buckets: [
      PowerBucket(
        bucketStartUnixMs: Int64(1700000000000 - 7200000),
        cpuMs: Int64(300000),
        estimatedMah: 60.0,
      ),
      PowerBucket(
        bucketStartUnixMs: Int64(1700000000000 - 3600000),
        cpuMs: Int64(560000),
        estimatedMah: 122.0,
      ),
    ],
    extensions: [
      ResourceAttribution(
        scope: ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
        id: 'lock-in.extension.vision.adult',
        label: 'Adult Vision Model',
        subtitle: '7m 40s CPU · 94 mAh · 412 runs',
        cpuMs: Int64(460000),
        estimatedMah: 94.0,
        sharePct: 60.0,
        invocations: Int64(412),
        linkedLabels: ['Block Shorts'],
        deepLinkRoute: '/settings/extensions',
        impactLevel: PowerImpactLevel.POWER_IMPACT_LEVEL_HIGH,
      ),
    ],
    features: [
      ResourceAttribution(
        scope: ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
        id: 'feature.screen_watch',
        label: 'Screen Watch',
        subtitle: '7m 40s CPU · 94 mAh · 412 runs',
        cpuMs: Int64(460000),
        estimatedMah: 94.0,
        sharePct: 60.0,
        invocations: Int64(412),
        deepLinkRoute: '/settings/extensions',
        impactLevel: PowerImpactLevel.POWER_IMPACT_LEVEL_HIGH,
      ),
    ],
    rules: [
      ResourceAttribution(
        scope: ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE,
        id: 'rule-shorts',
        label: 'Block Shorts',
        subtitle: '5m 12s CPU · 62 mAh · 280 runs',
        cpuMs: Int64(312000),
        estimatedMah: 62.0,
        sharePct: 100.0,
        invocations: Int64(280),
        linkedLabels: ['Screen Watch'],
        deepLinkRoute: '/edit',
        deepLinkArg: 'rule-shorts',
        impactLevel: PowerImpactLevel.POWER_IMPACT_LEVEL_HIGH,
      ),
    ],
    optimizations: [
      OptimizationItem(
        id: 'safe_pause_idle_watchers',
        title: 'Pause Idle Watchers',
        summary: 'Suspends extension timers when unused.',
        impactLabel: 'Save ~10% background CPU',
        estimatedSavingsPct: 10,
        tier: OptimizationTier.OPTIMIZATION_TIER_SAFE_LOCAL,
        prefKey: 'pause_idle_watchers',
        applied: false,
      ),
    ],
  );
}

void main() {
  testWidgets(
    'BatteryPage renders overall metrics, switches tabs, and opens detail sheet',
    (tester) async {
      final powerRepo = FakePowerRepo(initial: _sampleSnapshot());
      final deviceRepo = FakeDeviceRepo();
      final commitmentRepo = FakeCommitmentRepo();
      String? navigated;

      final router = GoRouter(
        initialLocation: '/health/battery',
        routes: [
          GoRoute(
            path: '/health/battery',
            builder: (_, _) => const BatteryPage(),
            routes: [
              GoRoute(
                path: 'optimizations',
                builder: (_, _) => const OptimizationsPage(),
              ),
            ],
          ),
          GoRoute(
            path: '/edit',
            builder: (_, state) {
              navigated = state.uri.toString();
              return const Scaffold(body: Text('Edit Target'));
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

      expect(find.text('4.2%'), findsOneWidget);
      expect(find.text('182 mAh est.'), findsOneWidget);

      // Switch window to 7d.
      await tester.tap(find.text('7d'));
      await tester.pumpAndSettle();
      expect(powerRepo.lastWindowHours, 168);

      // Scroll to breakdown and verify Extensions tab row.
      await tester.scrollUntilVisible(
        find.text('Adult Vision Model'),
        250,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('Adult Vision Model'), findsOneWidget);

      // Switch breakdown tab to Rules and open detail sheet.
      await tester.ensureVisible(find.text('Rules'));
      await tester.tap(find.text('Rules'));
      await tester.pumpAndSettle();
      await tester.scrollUntilVisible(
        find.text('Block Shorts'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('Block Shorts'), findsOneWidget);

      await tester.tap(find.text('Block Shorts'));
      await tester.pumpAndSettle();
      expect(find.text('USES WATCHERS'), findsOneWidget);
      expect(find.text('Edit Rule'), findsOneWidget);

      // Jump to rule editor from sheet.
      await tester.ensureVisible(find.text('Edit Rule'));
      await tester.tap(find.text('Edit Rule'));
      await tester.pumpAndSettle();
      expect(navigated, '/edit?id=rule-shorts');
    },
  );

  test('batteryViewFromSnapshot maps desktop Linux power and sampled span', () {
    final snap = PowerSnapshot(
      window: PowerWindow.POWER_WINDOW_HOURS_24,
      overall: PowerOverall(
        cpuMs: Int64(120000),
        estimatedMah: 45.0,
        batterySharePct: 1.5,
        deviceBatteryPct: 82,
        charging: true,
        batteryUnrestricted: false,
        sampleSpanMs: Int64(4 * 3600000),
        impactLevel: PowerImpactLevel.POWER_IMPACT_LEVEL_LOW,
      ),
    );
    final linux = batteryViewFromSnapshot(
      snap,
      requestedWindow: PowerWindowOption.hours24,
      isDesktop: true,
    );
    expect(linux.isDesktop, isTrue);
    expect(linux.middleStatLabel, 'Power');
    expect(linux.wakeGpsLabel, 'AC · 82%');
    expect(linux.batteryUnrestricted, isTrue);
    expect(linux.sampledSpanLabel, '4h sampled');

    final android = batteryViewFromSnapshot(
      snap,
      requestedWindow: PowerWindowOption.hours24,
      isDesktop: false,
    );
    expect(android.isDesktop, isFalse);
    expect(android.middleStatLabel, 'GPS / Wake');
    expect(android.batteryUnrestricted, isFalse);
  });
}
