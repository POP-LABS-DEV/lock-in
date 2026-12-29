import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/network/blocked_requests_page.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'fakes/repo_fakes.dart';

class _GatedAllowPolicyRepo extends FakePolicyRepo {
  _GatedAllowPolicyRepo({this.requireChallenge = false});

  final bool requireChallenge;
  final List<List<AllowedHost>> addedBatches = [];
  final List<List<AllowedHost>> removedBatches = [];

  @override
  Future<EditResult> commitAllowedHosts({
    required Uint8List addHosts,
    required Uint8List removeHosts,
    required int nowUnixMs,
  }) async {
    if (addHosts.isNotEmpty) {
      addedBatches.add(NetworkPolicy.fromBuffer(addHosts).allowedHosts);
      if (requireChallenge) {
        return const EditResult.challenge(
          'edit-allow-1',
          'LOOSEN',
          'Allow 2 domains past network blocks.',
          entity: 'network_allow',
        );
      }
    }
    if (removeHosts.isNotEmpty) {
      removedBatches.add(NetworkPolicy.fromBuffer(removeHosts).allowedHosts);
    }
    return super.commitAllowedHosts(
      addHosts: addHosts,
      removeHosts: removeHosts,
      nowUnixMs: nowUnixMs,
    );
  }
}

void main() {
  testWidgets(
    'shows originating app on blocked DNS requests and allows multiselect for this app only or any app',
    (tester) async {
      final netRepo = FakeNetworkRepo()
        ..blockedBytes = BlockedRequests(
          entries: [
            BlockedRequest(
              host: 'gateway.discord.gg',
              uid: 10100,
              appId: 'com.discord',
              transport: Transport.TRANSPORT_UDP,
              outcome: FlowOutcome.FLOW_OUTCOME_BLOCKED,
              reason: 'Site list: streaming-sites',
              lastAtUnixMs: Int64(DateTime.now().millisecondsSinceEpoch),
              hitCount: 7,
              isDns: true,
            ),
            BlockedRequest(
              host: 'cdn.discordapp.com',
              uid: 10100,
              appId: 'com.discord',
              transport: Transport.TRANSPORT_TCP,
              destinationPort: 443,
              outcome: FlowOutcome.FLOW_OUTCOME_BLOCKED,
              reason: 'Site list: streaming-sites',
              lastAtUnixMs: Int64(DateTime.now().millisecondsSinceEpoch),
              hitCount: 3,
              isDns: false,
            ),
          ],
        ).writeToBuffer();
      final policyRepo = _GatedAllowPolicyRepo();
      final deviceRepo = FakeDeviceRepo()
        ..apps = InstalledApps(
          apps: [InstalledApp(packageName: 'com.discord', label: 'Discord')],
        ).writeToBuffer();

      final router = GoRouter(
        initialLocation: '/network/blocked',
        routes: [
          GoRoute(
            path: '/network/blocked',
            builder: (context, state) => const BlockedRequestsPage(),
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            networkRepoProvider.overrideWithValue(netRepo),
            policyRepoProvider.overrideWithValue(policyRepo),
            deviceRepoProvider.overrideWithValue(deviceRepo),
          ],
          child: MaterialApp.router(routerConfig: router),
        ),
      );
      await tester.pumpAndSettle();

      // Shows app name and reason
      expect(find.text('Discord'), findsNWidgets(2));
      expect(find.text('gateway.discord.gg'), findsOneWidget);
      expect(find.text('Site list: streaming-sites'), findsNWidgets(2));

      // Select both entries — defaults to "This app only"
      await tester.tap(find.text('gateway.discord.gg'));
      await tester.tap(find.text('cdn.discordapp.com'));
      await tester.pumpAndSettle();

      expect(find.text('This app only'), findsOneWidget);
      expect(find.text('Any app'), findsOneWidget);
      expect(find.text('Allow 2 domains'), findsOneWidget);

      await tester.tap(find.text('Allow 2 domains'));
      await tester.pumpAndSettle();

      expect(policyRepo.addedBatches, hasLength(1));
      expect(policyRepo.addedBatches.single.map((e) => (e.host, e.appId)), [
        ('gateway.discord.gg', 'com.discord'),
        ('cdn.discordapp.com', 'com.discord'),
      ]);

      // Switch to Allowed tab and verify "Discord only" scope + instant Revoke
      await tester.tap(find.text('Allowed (2)'));
      await tester.pumpAndSettle();
      expect(find.text('Discord only'), findsNWidgets(2));
      await tester.tap(find.text('Revoke').first);
      await tester.pumpAndSettle();
      expect(policyRepo.removedBatches, hasLength(1));
    },
  );

  testWidgets(
    'an allow from a desktop row stores the desktop id and the binary name',
    (tester) async {
      final netRepo = FakeNetworkRepo()
        ..blockedBytes = BlockedRequests(
          entries: [
            BlockedRequest(
              host: 'example.com',
              appId: 'zen-bin',
              binaryName: 'zen-bin',
              desktopId: 'app.zen_browser.zen',
              displayName: 'Zen',
              attributionKind: AttributionKind.ATTRIBUTION_KIND_DESKTOP_APP,
              transport: Transport.TRANSPORT_TCP,
              destinationPort: 443,
              isTlsHandshake0x16: true,
              outcome: FlowOutcome.FLOW_OUTCOME_BLOCKED,
              reason: 'Host rule',
            ),
          ],
        ).writeToBuffer();
      final policyRepo = _GatedAllowPolicyRepo();
      final deviceRepo = FakeDeviceRepo()
        ..apps = InstalledApps(
          apps: [
            InstalledApp(packageName: 'app.zen_browser.zen', label: 'Zen'),
          ],
        ).writeToBuffer();
      final router = GoRouter(
        initialLocation: '/network/blocked',
        routes: [
          GoRoute(
            path: '/network/blocked',
            builder: (context, state) => const BlockedRequestsPage(),
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            networkRepoProvider.overrideWithValue(netRepo),
            policyRepoProvider.overrideWithValue(policyRepo),
            deviceRepoProvider.overrideWithValue(deviceRepo),
          ],
          child: MaterialApp.router(routerConfig: router),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Zen'), findsOneWidget);
      expect(find.text('zen-bin'), findsOneWidget);
      expect(find.text('TLS'), findsOneWidget);

      await tester.tap(find.text('example.com'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Allow 1 domain'));
      await tester.pumpAndSettle();

      expect(policyRepo.addedBatches.single.map((e) => (e.host, e.appId)), [
        ('example.com', 'app.zen_browser.zen'),
        ('example.com', 'zen-bin'),
      ]);
    },
  );

  testWidgets(
    'selecting Any app emits empty appId and routes through edit-challenge when protected',
    (tester) async {
      final netRepo = FakeNetworkRepo()
        ..blockedBytes = BlockedRequests(
          entries: [
            BlockedRequest(
              host: 'api.example.com',
              uid: 10200,
              appId: 'com.android.chrome',
              transport: Transport.TRANSPORT_UDP,
              outcome: FlowOutcome.FLOW_OUTCOME_BLOCKED,
              reason: 'Host rule',
              lastAtUnixMs: Int64(DateTime.now().millisecondsSinceEpoch),
              hitCount: 2,
              isDns: true,
            ),
          ],
        ).writeToBuffer();
      final policyRepo = _GatedAllowPolicyRepo(requireChallenge: true)
        ..bundle = PolicyBundle(commitment: Commitment(activeLevelId: 'strict'))
            .writeToBuffer();
      final deviceRepo = FakeDeviceRepo()
        ..apps = InstalledApps(
          apps: [
            InstalledApp(packageName: 'com.android.chrome', label: 'Chrome'),
          ],
        ).writeToBuffer();

      var visitedChallenge = false;
      final router = GoRouter(
        initialLocation: '/network/blocked',
        routes: [
          GoRoute(
            path: '/network/blocked',
            builder: (context, state) => const BlockedRequestsPage(),
          ),
          GoRoute(
            path: '/settings/edit-challenge',
            builder: (context, state) {
              visitedChallenge = true;
              return Scaffold(
                body: ElevatedButton(
                  onPressed: () => context.pop(true),
                  child: const Text('Pass batch challenge'),
                ),
              );
            },
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            networkRepoProvider.overrideWithValue(netRepo),
            policyRepoProvider.overrideWithValue(policyRepo),
            deviceRepoProvider.overrideWithValue(deviceRepo),
          ],
          child: MaterialApp.router(routerConfig: router),
        ),
      );
      await tester.pumpAndSettle();

      await tester.tap(find.text('api.example.com'));
      await tester.pumpAndSettle();

      // Switch scope to Any app
      await tester.tap(find.text('Any app'));
      await tester.pumpAndSettle();
      expect(find.text('Allows api.example.com from any app.'), findsOneWidget);

      await tester.tap(find.text('Allow 1 domain'));
      await tester.pumpAndSettle();

      expect(visitedChallenge, isTrue);
      expect(policyRepo.addedBatches, hasLength(1));
      expect(policyRepo.addedBatches.single.single.host, 'api.example.com');
      expect(policyRepo.addedBatches.single.single.appId, '');

      await tester.tap(find.text('Pass batch challenge'));
      await tester.pumpAndSettle();
      expect(
        find.text('Allowed api.example.com from any app.'),
        findsOneWidget,
      );
    },
  );
}
