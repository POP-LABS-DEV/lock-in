import 'fakes/repo_fakes.dart';

import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/network/network_home_page.dart';
import 'package:lockin/network/tunnel_page.dart';
import 'package:lockin_proto/lockin_proto.dart';

class _StopChallengeNetworkRepo extends FakeNetworkRepo {
  _StopChallengeNetworkRepo({
    this.stopResults = const [EditResult.ok()],
    this.forceSlotResults = const [EditResult.ok()],
    this.initialForceSlot = false,
  });

  final List<EditResult> stopResults;
  final List<EditResult> forceSlotResults;
  bool initialForceSlot;
  int stopCalls = 0;
  int forceSlotCalls = 0;
  int splitCalls = 0;

  @override
  Future<Uint8List> state() async {
    return Uint8List.fromList(
      NetworkClientState(serviceRunning: true).writeToBuffer(),
    );
  }

  @override
  Future<Uint8List> runtime() async => Uint8List.fromList(
    NetworkRuntimeState(operationPhase: OperationPhase.OPERATION_PHASE_STOPPING)
        .writeToBuffer(),
  );

  @override
  Future<bool> forceSlot() async => initialForceSlot;

  @override
  Future<EditResult> setForceSlot(bool on) async {
    final index = forceSlotCalls < forceSlotResults.length
        ? forceSlotCalls
        : forceSlotResults.length - 1;
    forceSlotCalls++;
    final result = forceSlotResults[index];
    if (result.ok) initialForceSlot = on;
    return result;
  }

  @override
  Future<EditResult> setSplit(
    List<String> included,
    List<String> excluded,
  ) async {
    splitCalls++;
    return const EditResult.ok();
  }

  @override
  Future<EditResult> stop() async {
    final index = stopCalls < stopResults.length
        ? stopCalls
        : stopResults.length - 1;
    stopCalls++;
    return stopResults[index];
  }
}

void main() {
  testWidgets(
    'NetworkHomePage routes VPN stop through edit-challenge and retries stop on pass',
    (tester) async {
      final repo = _StopChallengeNetworkRepo(
        stopResults: const [
          EditResult.challenge(
            'edit-1',
            'LOOSEN',
            'Turn off the Lock-In VPN.',
            entity: 'vpn_stop',
          ),
          EditResult.ok(),
        ],
      );
      var visitedBuddyGrant = false;
      var visitedEditChallenge = false;

      final router = GoRouter(
        initialLocation: '/network',
        routes: [
          GoRoute(
            path: '/network',
            builder: (context, state) => const NetworkHomePage(),
          ),
          GoRoute(
            path: '/settings/edit-challenge',
            builder: (context, state) {
              visitedEditChallenge = true;
              return Scaffold(
                body: Center(
                  child: ElevatedButton(
                    onPressed: () => context.pop(true),
                    child: const Text('Pass challenge'),
                  ),
                ),
              );
            },
          ),
          GoRoute(
            path: '/buddy/grant',
            builder: (context, state) {
              visitedBuddyGrant = true;
              return const Scaffold(body: Text('Buddy Grant'));
            },
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [networkRepoProvider.overrideWithValue(repo)],
          child: MaterialApp.router(routerConfig: router),
        ),
      );
      await tester.pumpAndSettle();

      await tester.tap(find.text('Stop'));
      await tester.pumpAndSettle();

      expect(visitedEditChallenge, isTrue);
      expect(visitedBuddyGrant, isFalse);
      expect(repo.stopCalls, 1);

      await tester.tap(find.text('Pass challenge'));
      await tester.pumpAndSettle();

      expect(repo.stopCalls, 2);
      expect(visitedBuddyGrant, isFalse);
    },
  );

  testWidgets(
    'TunnelPage does not retry stop when edit-challenge is cancelled',
    (tester) async {
      final repo = _StopChallengeNetworkRepo(
        stopResults: const [
          EditResult.challenge(
            'edit-2',
            'LOOSEN',
            'Turn off the Lock-In VPN.',
            entity: 'vpn_stop',
          ),
          EditResult.ok(),
        ],
      );
      var visitedEditChallenge = false;

      final router = GoRouter(
        initialLocation: '/network/tunnel',
        routes: [
          GoRoute(
            path: '/network/tunnel',
            builder: (context, state) => const TunnelPage(),
          ),
          GoRoute(
            path: '/settings/edit-challenge',
            builder: (context, state) {
              visitedEditChallenge = true;
              return Scaffold(
                body: Center(
                  child: ElevatedButton(
                    onPressed: () => context.pop(false),
                    child: const Text('Cancel challenge'),
                  ),
                ),
              );
            },
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [networkRepoProvider.overrideWithValue(repo)],
          child: MaterialApp.router(routerConfig: router),
        ),
      );
      await tester.pumpAndSettle();

      await tester.tap(find.text('Stop'));
      await tester.pumpAndSettle();

      expect(visitedEditChallenge, isTrue);
      expect(repo.stopCalls, 1);

      await tester.tap(find.text('Cancel challenge'));
      await tester.pumpAndSettle();

      expect(repo.stopCalls, 1);
    },
  );

  testWidgets(
    'NetworkHomePage routes Force the VPN slot off through edit-challenge and retries on pass',
    (tester) async {
      final repo = _StopChallengeNetworkRepo(
        initialForceSlot: true,
        forceSlotResults: const [
          EditResult.challenge(
            'edit-slot-1',
            'LOOSEN',
            "Release Lock-In's Always-on VPN slot.",
            entity: 'vpn_force_slot',
          ),
          EditResult.ok(),
        ],
      );
      var visitedEditChallenge = false;

      final router = GoRouter(
        initialLocation: '/network',
        routes: [
          GoRoute(
            path: '/network',
            builder: (context, state) => const NetworkHomePage(),
          ),
          GoRoute(
            path: '/settings/edit-challenge',
            builder: (context, state) {
              visitedEditChallenge = true;
              return Scaffold(
                body: Center(
                  child: ElevatedButton(
                    onPressed: () => context.pop(true),
                    child: const Text('Pass slot challenge'),
                  ),
                ),
              );
            },
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [networkRepoProvider.overrideWithValue(repo)],
          child: MaterialApp.router(routerConfig: router),
        ),
      );
      await tester.pumpAndSettle();

      await tester.scrollUntilVisible(find.text('Force the VPN slot'), 200);
      await tester.pumpAndSettle();
      final slotRow = find.ancestor(
        of: find.text('Force the VPN slot'),
        matching: find.byType(Row),
      );
      await tester.tap(
        find.descendant(of: slotRow, matching: find.byType(Switch)),
      );
      await tester.pumpAndSettle();

      expect(visitedEditChallenge, isTrue);
      expect(repo.forceSlotCalls, 1);

      await tester.tap(find.text('Pass slot challenge'));
      await tester.pumpAndSettle();

      expect(repo.forceSlotCalls, 2);
      expect(repo.initialForceSlot, isFalse);
    },
  );

  testWidgets(
    'TunnelPage shows refusal notice when LAN bypass is locked under Device Protection',
    (tester) async {
      final repo = _StopChallengeNetworkRepo();
      final router = GoRouter(
        initialLocation: '/network/tunnel',
        routes: [
          GoRoute(
            path: '/network/tunnel',
            builder: (context, state) => const TunnelPage(),
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            networkRepoProvider.overrideWithValue(
              _RefusedLanBypassNetworkRepo(),
            ),
          ],
          child: MaterialApp.router(routerConfig: router),
        ),
      );
      await tester.pumpAndSettle();

      await tester.scrollUntilVisible(
        find.text('LAN bypass'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.pumpAndSettle();
      final lanRow = find.ancestor(
        of: find.text('LAN bypass'),
        matching: find.byType(Row),
      );
      await tester.tap(
        find.descendant(of: lanRow, matching: find.byType(Switch)),
      );
      await tester.pumpAndSettle();

      await tester.scrollUntilVisible(
        find.text(
          'LAN bypass is locked while Device Protection requires the VPN.',
        ),
        -200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.pumpAndSettle();

      expect(
        find.text(
          'LAN bypass is locked while Device Protection requires the VPN.',
        ),
        findsOneWidget,
      );
      expect(repo.splitCalls, 0);
    },
  );
}

class _RefusedLanBypassNetworkRepo extends _StopChallengeNetworkRepo {
  @override
  Future<EditResult> setLanBypass(bool enabled) async =>
      const EditResult.refused('vpn_required_lan_bypass');
}
