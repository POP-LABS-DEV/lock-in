import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/buddy/buddy_pages.dart';
import 'package:lockin/buddy/buddy_provider.dart';
import 'package:lockin/buddy/ledger.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin/settings/edit_challenge_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

class _ChallengePolicyRepo extends FakePolicyRepo {
  _ChallengePolicyRepo({this.pendingBytes, this.completeResult});

  Uint8List? pendingBytes;
  EditResult? completeResult;
  var completeCalls = 0;
  var cancelCalls = 0;

  @override
  Future<Uint8List> readPendingEdits() async => pendingBytes ?? Uint8List(0);

  @override
  Future<EditResult> completeEdit({
    required String editId,
    required String passphrase,
    required String sentence,
    required Uint8List grant,
    required bool buddyLinked,
    required int nowUnixMs,
    required String trustedSecret,
    required String typed,
    required int utcOffsetMinutes,
    required String routeId,
  }) async {
    completeCalls += 1;
    return completeResult ?? const EditResult.ok();
  }

  @override
  Future<EditResult> cancelEdit(String editId) async {
    cancelCalls += 1;
    return const EditResult.ok();
  }
}

Commitment _waitOnlyCommitment({int delayMinutes = 60}) {
  return Commitment(
    activeLevelId: 'device-lock',
    levels: [
      CommitmentLevel(id: 'off', rank: 0, title: 'Off'),
      CommitmentLevel(
        id: 'device-lock',
        rank: 1,
        title: 'Device lock',
        lowerDelayMinutes: delayMinutes,
        unlock: BarrierStack(),
      ),
    ],
  );
}

void main() {
  testWidgets(
    'wait-only protection never asks for a passphrase, starts the wait, and back does not cancel it',
    (tester) async {
      const nowMs = 1_700_000_000_000;
      final commitments = FakeCommitmentRepo()
        ..current = _waitOnlyCommitment(delayMinutes: 60).writeToBuffer();
      final policies = _ChallengePolicyRepo(
        completeResult: const EditResult.challenge(
          'edit-1',
          'LOOSEN',
          'Release Browser extension until Tuesday 12:00 AM.',
          entity: 'block_release',
          waitMinutes: 60,
        ),
      );
      final router = GoRouter(
        initialLocation: '/home',
        routes: [
          GoRoute(
            path: '/home',
            builder: (context, state) => Scaffold(
              body: Center(
                child: ElevatedButton(
                  onPressed: () => context.push('/challenge'),
                  child: const Text('Open'),
                ),
              ),
            ),
          ),
          GoRoute(
            path: '/challenge',
            builder: (context, state) => const EditChallengePage(
              editId: 'edit-1',
              kind: 'LOOSEN',
              sentence: 'Release Browser extension until Tuesday 12:00 AM.',
              entity: 'block_release',
            ),
          ),
        ],
      );
      addTearDown(router.dispose);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            commitmentRepoProvider.overrideWithValue(commitments),
            policyRepoProvider.overrideWithValue(policies),
            settingsClockProvider.overrideWithValue(() => nowMs),
            settingsOffsetProvider.overrideWithValue(() => 0),
          ],
          child: MaterialApp.router(
            theme: LockinTheme.dark(),
            routerConfig: router,
          ),
        ),
      );
      await tester.pumpAndSettle();

      await tester.tap(find.text('Open'));
      await tester.pumpAndSettle();

      // Must NOT show a Passphrase prompt when no passphrase was configured.
      expect(find.text('Passphrase'), findsNothing);
      expect(find.text('Wait 1 hour'), findsOneWidget);
      expect(find.text('Start the wait'), findsOneWidget);

      await tester.tap(find.text('Start the wait'));
      await tester.pump();

      expect(policies.completeCalls, 1);
      expect(find.text('60 min left'), findsOneWidget);
      expect(
        find.text('The wait keeps running if you leave this screen.'),
        findsOneWidget,
      );

      // Backing out while waiting leaves the pending wait running on disk.
      await tester.tap(find.byIcon(Icons.arrow_back_rounded));
      await tester.pumpAndSettle();

      expect(policies.cancelCalls, 0);
      expect(find.text('Open'), findsOneWidget);
    },
  );

  testWidgets('re-opening a waiting edit restores the countdown from disk', (
    tester,
  ) async {
    const nowMs = 1_700_000_000_000;
    final commitments = FakeCommitmentRepo()
      ..current = _waitOnlyCommitment(delayMinutes: 60).writeToBuffer();
    final policies = _ChallengePolicyRepo(
      pendingBytes: PendingEdits(
        edits: [
          PendingEdit(
            id: 'edit-2',
            sentence: 'Turn off YouTube.',
            eligibleAtUnixMs: Int64(nowMs + 52 * 60_000),
          ),
        ],
      ).writeToBuffer(),
    );

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          commitmentRepoProvider.overrideWithValue(commitments),
          policyRepoProvider.overrideWithValue(policies),
          settingsClockProvider.overrideWithValue(() => nowMs),
          settingsOffsetProvider.overrideWithValue(() => 0),
        ],
        child: MaterialApp(
          theme: LockinTheme.dark(),
          home: const EditChallengePage(
            editId: 'edit-2',
            kind: 'LOOSEN',
            sentence: 'Turn off YouTube.',
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.pump();

    expect(find.text('52 min left'), findsOneWidget);
    expect(find.text('Passphrase'), findsNothing);
  });

  testWidgets('BuddyAskPage shows No Buddy Linked state when unlinked', (
    tester,
  ) async {
    final ledger = BuddyLedger(
      stack: BarrierStack(),
      partnership: Partnership(),
      passesPerNight: 0,
      minutesPerPass: 0,
    );
    final router = GoRouter(
      initialLocation: '/buddy/ask',
      routes: [
        GoRoute(
          path: '/buddy/ask',
          builder: (context, state) => const BuddyAskPage(),
        ),
        GoRoute(
          path: '/buddy/pair',
          builder: (context, state) => const Scaffold(body: Text('Pair Page')),
        ),
      ],
    );
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          buddyLedgerProvider.overrideWith((ref) => ledger),
          policyRepoProvider.overrideWithValue(FakePolicyRepo()),
        ],
        child: MaterialApp.router(
          theme: LockinTheme.dark(),
          routerConfig: router,
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('No Buddy Linked'), findsOneWidget);
    expect(find.text('Link a Buddy'), findsOneWidget);
    await tester.tap(find.text('Link a Buddy'));
    await tester.pumpAndSettle();
    expect(find.text('Pair Page'), findsOneWidget);
  });
}
