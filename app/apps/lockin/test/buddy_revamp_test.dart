import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/buddy/buddy_feed_mapper.dart';
import 'package:lockin/buddy/buddy_metrics_mapper.dart';
import 'package:lockin/buddy/buddy_provider.dart';
import 'package:lockin/buddy/ledger.dart';
import 'package:lockin/buddy/routes.dart';
import 'package:lockin/buddy/sharing.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fake_pass_engine.dart';
import 'fakes/buddy_fixtures.dart';

void main() {
  test(
    'all 9 payload kinds ingest per partner and survive cache round-trip',
    () {
      final ledger = BuddyLedger.night(
        passEngine: FakePassEngine(),
        partnership: testBuddyPartnership(id: 'pid-relay', name: 'Relay Buddy'),
      );
      ledger.linkPartner(id: 'pid-alex', name: 'Alex', select: false);

      const now = 1_760_000_000_000;
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-phone',
          fromDeviceName: 'Pixel 11 Pro (Relay)',
          sharingPolicy: SharingPolicy(
            status: true,
            tamper: true,
            dailyRollup: true,
            insights: true,
            grantRequests: true,
            buddyVisibleBlocks: true,
            weeklyReview: true,
            browsingAndSearches: true,
            dailyMetrics: true,
          ),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-phone',
          fromDeviceName: 'Pixel 11 Pro (Relay)',
          status: StatusSnapshot(
            levelId: 'device_lock',
            levelTitle: 'Device Lock',
            deviceOwner: true,
            accessibilityEnabled: true,
            network: NetworkHealth(
              runningMode: NetworkMode.NETWORK_MODE_FULL_VPN,
              upstreamConnected: true,
            ),
          ),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-desktop',
          fromDeviceName: 'Arch Desktop (Relay)',
          tamper: TamperRecord(
            id: 't-1',
            atUnixMs: Int64(now),
            kind: TamperKind.TAMPER_KIND_BROWSER_EXTENSION_MISSING,
            appId: 'brave-browser',
            detail: 'Brave closed',
          ),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-phone',
          dailyRollup: DailyRollup(
            epochDay: Int64(20420),
            foregroundMs: Int64(120 * 60000),
            blocks: 3,
            grants: 1,
          ),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-phone',
          insights: Insights(hourlyMs: List<Int64>.filled(24, Int64(600000))),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-phone',
          block: BlockRecord(
            id: 'b-1',
            atUnixMs: Int64(now),
            flowId: 'night-shield',
            flowTitle: 'Night Shield',
            appId: 'com.instagram.android',
            decision: Decision.DECISION_BLOCK,
          ),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-phone',
          review: Review(
            weekStartUnixMs: Int64(now - 6 * 86400000),
            fires: [
              FlowFires(
                flowId: 'night-shield',
                title: 'Night Shield',
                blocks: 5,
              ),
            ],
            reflection: 'Steady week.',
          ),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-desktop',
          browsing: BrowsingRecord(
            id: 'br-1',
            atUnixMs: Int64(now),
            kind: BrowsingEntryKind.BROWSING_ENTRY_KIND_SEARCH_QUERY,
            searchQuery: 'rust tokio select',
            searchEngine: 'DuckDuckGo',
          ),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now - 3600000),
          fromDeviceId: 'tb-phone',
          fromDeviceName: 'Pixel 11 Pro (Relay)',
          metrics: MetricsSnapshot(
            capturedAtUnixMs: Int64(now - 3600000),
            placeNames: const [MapEntry('place-gym', 'Gym')],
            signals: [
              SignalValue(
                extensionId: 'lockin.builtin.context',
                signalId: 'inside_place',
                key: 'place-gym',
                value: Value(boolValue: true),
                observedAtUnixMs: Int64(now - 3600000),
              ),
              SignalValue(
                extensionId: 'lockin.builtin.context',
                signalId: 'place_dwell_minutes_today',
                key: 'place-gym',
                value: Value(intValue: Int64(20)),
                observedAtUnixMs: Int64(now - 3600000),
              ),
            ],
          ),
        ),
        partnershipId: 'pid-relay',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(now),
          fromDeviceId: 'tb-phone',
          fromDeviceName: 'Pixel 11 Pro (Relay)',
          metrics: MetricsSnapshot(
            capturedAtUnixMs: Int64(now),
            placeNames: const [MapEntry('place-gym', 'Gym')],
            signals: [
              SignalValue(
                extensionId: 'lock-in.extension.health_connect',
                signalId: 'days_since_workout',
                value: Value(intValue: Int64(0)),
                observedAtUnixMs: Int64(now),
              ),
              SignalValue(
                extensionId: 'lock-in.extension.health_connect',
                signalId: 'workouts_7d',
                value: Value(intValue: Int64(4)),
                observedAtUnixMs: Int64(now),
              ),
              SignalValue(
                extensionId: 'lock-in.extension.health_connect',
                signalId: 'active_kcal_1d',
                value: Value(intValue: Int64(540)),
                observedAtUnixMs: Int64(now),
              ),
              SignalValue(
                extensionId: 'lockin.builtin.context',
                signalId: 'place_dwell_minutes_today',
                key: 'place-gym',
                value: Value(intValue: Int64(58)),
                observedAtUnixMs: Int64(now),
              ),
            ],
          ),
        ),
        partnershipId: 'pid-relay',
      );

      final relay = ledger.partnerFor('pid-relay')!;
      final alex = ledger.partnerFor('pid-alex')!;
      expect(relay.partnerSharing?.browsingAndSearches, isTrue);
      expect(relay.partnerSharing?.dailyMetrics, isTrue);
      expect(relay.deviceStatuses.length, 1);
      expect(relay.tampers.length, 1);
      expect(relay.dailyRollups.length, 1);
      expect(relay.latestInsights, isNotNull);
      expect(relay.blockEntries.single.record.flowTitle, 'Night Shield');
      expect(relay.latestReview?.reflection, 'Steady week.');
      expect(
        relay.browsingEntries.single.record.searchQuery,
        'rust tokio select',
      );
      expect(relay.deviceMetrics.length, 1);
      expect(relay.metricsHistory.length, 2);

      final mapped = buildBuddyFeedSnapshot(relay);
      expect(mapped.metrics, isNotNull);
      expect(mapped.metrics!.highlights.first.label, 'Workout');
      expect(mapped.metrics!.highlights.first.value, 'Today');
      expect(mapped.metrics!.timeline.length, 2);
      expect(mapped.metrics!.groups.map((g) => g.title), [
        'Gym & Fitness',
        'Places Today',
      ]);

      // No cross-partner bleed into Alex.
      expect(alex.partnerSharing, isNull);
      expect(alex.deviceStatuses, isEmpty);
      expect(alex.tampers, isEmpty);
      expect(alex.blockEntries, isEmpty);
      expect(alex.browsingEntries, isEmpty);
      expect(alex.metricsHistory, isEmpty);

      // Cache round-trip restores all 9 categories.
      final cached = relay.toCacheJson();
      final restored = BuddyPartnerState(
        partnership: testBuddyPartnership(id: 'pid-relay', name: 'Relay Buddy'),
      )..applyCacheJson(cached);
      expect(restored.partnerSharing?.status, isTrue);
      expect(restored.partnerSharing?.browsingAndSearches, isTrue);
      expect(restored.partnerSharing?.dailyMetrics, isTrue);
      expect(restored.deviceStatuses.length, 1);
      expect(restored.tampers.length, 1);
      expect(restored.dailyRollups.length, 1);
      expect(restored.latestInsights, isNotNull);
      expect(restored.blockEntries.length, 1);
      expect(restored.latestReview?.reflection, 'Steady week.');
      expect(restored.browsingEntries.length, 1);
      expect(restored.metricsHistory.length, 2);
      expect(restored.deviceMetrics.length, 1);
    },
  );

  test('buildBuddyMetricsSnapshot keeps gym/health/place signals and filters volatile/network ones', () {
    const now = 1_760_000_000_000;
    final bundle = PolicyBundle(
      context: ContextConfig(
        places: [Place(id: 'p-gym', name: 'Gym')],
      ),
      extensions: [
        InstalledExtension(
          manifest: ExtensionManifest(
            id: 'lock-in.extension.health_connect',
            displayName: 'Health Connect',
          ),
        ),
      ],
    );
    final snap = buildBuddyMetricsSnapshot(
      nowMs: now,
      bundle: bundle,
      signals: [
        SignalValue(
          extensionId: 'lock-in.extension.health_connect',
          signalId: 'days_since_workout',
          value: Value(intValue: Int64(0)),
        ),
        SignalValue(
          extensionId: 'lock-in.extension.wearable',
          signalId: 'sample_age_s',
          value: Value(intValue: Int64(12)),
        ),
        SignalValue(
          extensionId: 'lockin.builtin.context',
          signalId: 'network_connected',
          key: 'home-wifi',
          value: Value(boolValue: true),
        ),
        SignalValue(
          extensionId: 'lockin.builtin.context',
          signalId: 'place_dwell_minutes_today',
          key: 'p-gym',
          value: Value(intValue: Int64(45)),
        ),
        SignalValue(
          extensionId: 'com.example.habits',
          signalId: 'morning_days_since_miss',
          value: Value(intValue: Int64(2)),
        ),
      ],
    );
    expect(snap.signals.map((s) => s.signalId).toList(), [
      'days_since_workout',
      'place_dwell_minutes_today',
      'morning_days_since_miss',
    ]);
    expect(snap.placeNames['p-gym'], 'Gym');
    expect(
      snap.extensionNames['lock-in.extension.health_connect'],
      'Health Connect',
    );
    expect(
      allowsPayload(
        Partnership(sharing: SharingPolicy(dailyMetrics: false)),
        AccountabilityPayload(metrics: snap),
      ),
      isFalse,
    );
    expect(
      allowsPayload(
        Partnership(sharing: SharingPolicy(dailyMetrics: true)),
        AccountabilityPayload(metrics: snap),
      ),
      isTrue,
    );
  });

  testWidgets(
    'partner dashboard shows ON cards and collapsed Not Shared footer',
    (tester) async {
      final ledger = BuddyLedger.night(
        passEngine: FakePassEngine(),
        partnership: testBuddyPartnership(id: 'pid-alex', name: 'Alex'),
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(1_760_000_000_000),
          fromDeviceId: 'alex-phone',
          fromDeviceName: 'Pixel 11 Pro',
          sharingPolicy: SharingPolicy(
            status: true,
            tamper: false,
            dailyRollup: true,
            insights: false,
            grantRequests: true,
            buddyVisibleBlocks: false,
            weeklyReview: false,
            browsingAndSearches: false,
          ),
        ),
        partnershipId: 'pid-alex',
      );
      ledger.ingest(
        AccountabilityPayload(
          atUnixMs: Int64(1_760_000_000_000),
          fromDeviceId: 'alex-phone',
          fromDeviceName: 'Pixel 11 Pro',
          status: StatusSnapshot(
            levelId: 'device_lock',
            levelTitle: 'Device Lock',
            deviceOwner: true,
            accessibilityEnabled: true,
            network: NetworkHealth(
              runningMode: NetworkMode.NETWORK_MODE_FULL_VPN,
              upstreamConnected: true,
            ),
          ),
        ),
        partnershipId: 'pid-alex',
      );

      final router = GoRouter(initialLocation: '/buddy', routes: buddyRoutes);
      await tester.pumpWidget(
        ProviderScope(
          overrides: [buddyLedgerProvider.overrideWith((ref) => ledger)],
          child: MaterialApp.router(
            theme: LockinTheme.dark(),
            routerConfig: router,
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Device Status'), findsOneWidget);
      expect(find.text('Daily Rollup'), findsOneWidget);
      expect(find.text('Not shared by Alex (6)'), findsOneWidget);
      // OFF items are collapsed until tapped.
      expect(find.text('Turned off by Alex'), findsNothing);

      await tester.scrollUntilVisible(
        find.text('Not shared by Alex (6)'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('Not shared by Alex (6)'));
      await tester.pumpAndSettle();
      expect(find.text('Turned off by Alex'), findsWidgets);
    },
  );

  testWidgets(
    'ask page allows unlocking rules, apps/sites, installs, and protection edits even without night',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(430, 1200));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      final ledger = BuddyLedger(
        partnership: testBuddyPartnership(id: 'pid-alex', name: 'Alex'),
        passesPerNight: 0,
        minutesPerPass: 0,
        stack: BarrierStack(),
      );

      final router = GoRouter(
        initialLocation: '/buddy/ask',
        routes: buddyRoutes,
      );
      await tester.pumpWidget(
        ProviderScope(
          overrides: [buddyLedgerProvider.overrideWith((ref) => ledger)],
          child: MaterialApp.router(
            theme: LockinTheme.dark(),
            routerConfig: router,
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Never dead-ends on "No Night Unlocks Configured": shows real unlock scopes.
      expect(find.text('App or Website'), findsWidgets);
      expect(find.text('Allow an Install'), findsOneWidget);
      expect(find.text('Protection & Rule Edit'), findsOneWidget);
      expect(find.byType(SegmentedChoice), findsOneWidget);

      final fields = find.byType(TextField);
      await tester.enterText(fields.at(0), 'youtube.com');
      await tester.enterText(fields.at(1), 'Watching a lecture video.');
      await tester.tap(find.text('Request unlock'));
      await tester.pumpAndSettle();

      expect(ledger.openRequest, isNotNull);
      expect(
        ledger.openRequest!.scope.whichKind(),
        GrantScope_Kind.generalPass,
      );
      expect(ledger.openRequest!.scope.generalPass.domain, 'youtube.com');
      expect(find.text('Sent to Alex. Blocking stays active.'), findsOneWidget);
    },
  );
}
