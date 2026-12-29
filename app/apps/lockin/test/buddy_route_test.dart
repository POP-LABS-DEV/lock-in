import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/buddy/buddy_provider.dart';
import 'package:lockin/buddy/ledger.dart';
import 'package:lockin/buddy/routes.dart';
import 'package:lockin/main.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fake_pass_engine.dart';
import 'fakes/buddy_fixtures.dart';

/// The 2x30 fixture, minting through the fake engine.
BuddyLedger nightLedger({int nowMs = 0}) => BuddyLedger.night(
  passEngine: FakePassEngine(nowMs: nowMs),
  partnership: testBuddyPartnership(),
);

void main() {
  testWidgets('buddy tab asks Alex and an approval opens a night pass', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(430, 1400));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    final ledger = nightLedger();
    await _pump(tester, ledger);

    await tester.tap(find.text('Buddy'));
    await tester.pumpAndSettle();
    expect(
      find.text('Alex can approve unlocks and rule exceptions.'),
      findsOneWidget,
    );

    await tester.tap(find.text('Request unlock'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'Need the night off.');
    await tester.tap(find.text('Request unlock'));
    await tester.pumpAndSettle();
    expect(find.text('Sent to Alex. Night stays on.'), findsOneWidget);

    await tester.tap(find.byIcon(Icons.arrow_back_rounded));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Review'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Approve 30m'));
    await tester.pumpAndSettle();

    expect(find.text(nightPassOpen), findsOneWidget);
    final grant = ledger.grants.single;
    expect(grant.scope.whichKind(), GrantScope_Kind.nightPass);
    expect(grant.scope.nightPass.nightPlanId, 'sleep');
    expect(grant.passedPathIds, ['buddy']);
    expect(ledger.deviceLockHeld, isTrue);
    expect(ledger.delivered, isNotEmpty);
    expect(ledger.outbox, isEmpty);
  });

  testWidgets(
    'offline path grants the night pass after the wait and the line',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(430, 1400));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      final ledger = nightLedger()..relayDown(0);
      await _pump(tester, ledger);

      await tester.tap(find.text('Buddy'));
      await tester.pumpAndSettle();
      expect(
        find.text(
          'The relay has been down long enough. The offline path is open.',
        ),
        findsOneWidget,
      );

      await tester.tap(find.text('Request unlock'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), 'Need the night off.');
      await tester.tap(find.text('Request unlock'));
      await tester.pumpAndSettle();
      expect(find.text(nightOfflinePhrase), findsOneWidget);

      await tester.enterText(find.byType(TextField), nightOfflinePhrase);
      await tester.pump();
      await tester.tap(find.text('Continue'));
      await tester.pump();

      expect(find.text(nightPassOpen), findsOneWidget);
      expect(ledger.grants.single.passedPathIds, [
        'offline-wait',
        'offline-type',
      ]);
      expect(ledger.deviceLockHeld, isTrue);
      expect(ledger.outbox, isNotEmpty);
    },
  );

  test('a short approval cannot run longer than the request', () async {
    const now = 1_000_000;
    final ledger = nightLedger(nowMs: now);
    final request = ledger.requestNightPass(
      reason: 'Need a recipe from a creator.',
      minutes: 30,
      nowMs: now,
    );
    final grant = await ledger.approve(
      requestId: request!.id,
      minutes: 10,
      nowMs: now,
    );

    expect(grant!.endsAtUnixMs, Int64(now + 10 * 60 * 1000));
    expect(ledger.deviceLockHeld, isTrue);
  });

  test(
    'an approval longer than the request is cut back to what was asked',
    () async {
      const now = 1_000_000;
      final ledger = nightLedger(nowMs: now);
      final request = ledger.requestNightPass(
        reason: 'Need a recipe from a creator.',
        minutes: 30,
        nowMs: now,
      );
      final grant = await ledger.approve(
        requestId: request!.id,
        minutes: 90,
        nowMs: now,
      );

      expect(grant!.endsAtUnixMs, Int64(now + 30 * 60 * 1000));
    },
  );

  test('a deny leaves the night closed', () async {
    final ledger = nightLedger();
    final request = ledger.requestNightPass(
      reason: 'Need a recipe from a creator.',
      minutes: 30,
      nowMs: 0,
    );
    ledger.deny(requestId: request!.id, nowMs: 1);

    expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED);
    expect(ledger.grants, isEmpty);
    expect(ledger.deviceLockHeld, isTrue);
  });

  test(
    'a down relay queues the request until the offline stack opens',
    () async {
      final ledger = nightLedger()..relayDown(0);
      const minute = 60 * 1000;
      final request = ledger.requestNightPass(
        reason: 'Need a recipe from a creator.',
        minutes: 30,
        nowMs: 0,
      );

      expect(ledger.pathAt(0), BuddyPathMode.waiting);
      expect(ledger.outbox, hasLength(1));
      expect(ledger.delivered, isEmpty);
      expect(
        await ledger.completeOffline(
          requestId: request!.id,
          typed: nightOfflinePhrase,
          nowMs: 0,
        ),
        isNull,
      );

      final openedAt = ledger.stack.offlineAfterMinutes * minute;
      expect(ledger.pathAt(openedAt), BuddyPathMode.offline);
      expect(
        await ledger.completeOffline(
          requestId: request.id,
          typed: nightOfflinePhrase,
          nowMs: openedAt,
        ),
        isNull,
      );
      expect(ledger.fault, 'offline wait has not finished');

      final doneAt = openedAt + ledger.offlineWaitMinutes * minute;
      expect(
        await ledger.completeOffline(
          requestId: request.id,
          typed: 'not the line',
          nowMs: doneAt,
        ),
        isNull,
      );
      final grant = await ledger.completeOffline(
        requestId: request.id,
        typed: nightOfflinePhrase,
        nowMs: doneAt,
      );
      expect(grant, isNotNull);
      expect(grant!.scope.whichKind(), GrantScope_Kind.nightPass);
      expect(ledger.deviceLockHeld, isTrue);
    },
  );

  test('without an offline stack the request waits for the relay', () async {
    final ledger = BuddyLedger(
      partnership: Partnership(
        id: 'alex',
        partnerDisplayName: 'Alex',
        status: PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE,
      ),
      passesPerNight: 1,
      minutesPerPass: 30,
      stack: BarrierStack(
        offlineAfterMinutes: 15,
        paths: [
          UnlockPath(
            id: 'buddy',
            buddy: BuddyPath(partnershipIds: ['alex'], minApprovals: 1),
          ),
        ],
      ),
    )..relayDown(0);
    final request = ledger.requestNightPass(
      reason: 'Need a recipe from a creator.',
      minutes: 30,
      nowMs: 0,
    );

    expect(ledger.pathAt(60 * 60 * 1000), BuddyPathMode.waiting);
    expect(
      await ledger.completeOffline(
        requestId: request!.id,
        typed: nightOfflinePhrase,
        nowMs: 60 * 60 * 1000,
      ),
      isNull,
    );
    expect(ledger.grants, isEmpty);
    expect(ledger.outbox, hasLength(1));
  });

  test('a queued denial is applied when the relay returns', () async {
    final ledger = nightLedger()..relayDown(0);
    final request = ledger.requestNightPass(
      reason: 'Need a recipe from a creator.',
      minutes: 30,
      nowMs: 0,
    );
    ledger.deny(requestId: request!.id, nowMs: 1);
    expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING);
    expect(ledger.outbox, hasLength(2));

    await ledger.relayUp(2);
    expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED);
    expect(ledger.grants, isEmpty);
    expect(ledger.outbox, isEmpty);
    expect(ledger.delivered, hasLength(2));
  });

  test(
    'a queued approval becomes a night pass when the relay returns',
    () async {
      final ledger = nightLedger()..relayDown(5 * 60 * 1000);
      final request = ledger.requestNightPass(
        reason: 'Need a recipe from a creator.',
        minutes: 30,
        nowMs: 5 * 60 * 1000,
      );
      expect(
        await ledger.approve(
          requestId: request!.id,
          minutes: 30,
          nowMs: 6 * 60 * 1000,
        ),
        isNull,
      );
      expect(ledger.grants, isEmpty);

      await ledger.relayUp(7 * 60 * 1000);
      expect(ledger.grants.single.scope.whichKind(), GrantScope_Kind.nightPass);
      expect(ledger.deviceLockHeld, isTrue);
      expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED);
    },
  );

  testWidgets(
    'install page starts empty, validates, and sends a real request',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(430, 932));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      final ledger = nightLedger();
      final router = GoRouter(
        initialLocation: '/buddy/install',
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

      // No hardcoded test-harness defaults or "Allow it myself" stub.
      expect(find.text('com.example.held'), findsNothing);
      expect(find.text('Allow it myself'), findsNothing);

      await tester.tap(find.text('Send Request to Alex'));
      await tester.pump();
      expect(
        find.text('Enter the app or package name to install.'),
        findsOneWidget,
      );

      final fields = find.byType(TextField);
      await tester.enterText(fields.at(0), heldInstallApp);
      await tester.enterText(
        fields.at(1),
        'Need offline maps for a road trip.',
      );
      await tester.tap(find.text('Send Request to Alex'));
      await tester.pumpAndSettle();

      expect(
        find.text('Sent to Alex. The install stays blocked.'),
        findsOneWidget,
      );
      expect(ledger.grants, isEmpty);
      expect(ledger.deviceLockHeld, isTrue);
    },
  );

  test(
    'owned install approve is refused; commitMinted writes the grant',
    () async {
      final ledger = nightLedger();
      const now = 5_000;
      expect(ledger.allowInstallAlone(heldInstallApp), isNull);
      expect(ledger.fault, 'a buddy has to allow this install');

      final request = ledger.requestInstall(
        appId: heldInstallApp,
        reason: 'It is a map for the trip.',
        nowMs: now,
      );
      expect(
        await ledger.approve(requestId: request!.id, minutes: 90, nowMs: now),
        isNull,
      );
      expect(ledger.fault, 'a buddy has to allow this install');
      expect(ledger.grants, isEmpty);

      expect(
        await ledger.commitMinted(
          requestId: request.id,
          minutes: 90,
          nowMs: now,
        ),
        isNull,
      );
      expect(ledger.fault, 'approved minutes are longer than the request');

      final grant = await ledger.commitMinted(
        requestId: request.id,
        minutes: installAskedMinutes,
        nowMs: now,
      );

      expect(grant!.scope.flow.flowId, installFlowId(heldInstallApp));
      expect(grant.endsAtUnixMs, Int64(now + installAskedMinutes * 60 * 1000));
      expect(ledger.deviceLockHeld, isTrue);
      expect(
        ledger.requestNightPass(
          reason: 'Need a recipe from a creator.',
          minutes: 30,
          nowMs: now + 1,
        ),
        isNotNull,
      );
    },
  );

  test('the offline stack cannot allow an install', () async {
    final ledger = nightLedger()..relayDown(0);
    final request = ledger.requestInstall(
      appId: heldInstallApp,
      reason: 'It is a map for the trip.',
      nowMs: 0,
    );
    final doneAt =
        (ledger.stack.offlineAfterMinutes + ledger.offlineWaitMinutes) *
        60 *
        1000;

    expect(
      await ledger.completeOffline(
        requestId: request!.id,
        typed: nightOfflinePhrase,
        nowMs: doneAt,
      ),
      isNull,
    );
    expect(ledger.fault, 'offline path cannot allow an install');
    expect(ledger.grants, isEmpty);
  });

  test(
    'an owned install approve stays blocked when the relay returns',
    () async {
      final ledger = nightLedger()..relayDown(0);
      final request = ledger.requestInstall(
        appId: heldInstallApp,
        reason: 'It is a map for the trip.',
        nowMs: 0,
      );

      expect(
        await ledger.approve(requestId: request!.id, minutes: 15, nowMs: 1),
        isNull,
      );
      expect(ledger.fault, 'a buddy has to allow this install');
      expect(ledger.grants, isEmpty);
      expect(ledger.decisions, isEmpty);

      await ledger.relayUp(2);
      expect(ledger.grants, isEmpty);
      expect(ledger.deviceLockHeld, isTrue);
    },
  );

  test('a denied install writes no grant', () async {
    final ledger = nightLedger();
    final request = ledger.requestInstall(
      appId: heldInstallApp,
      reason: 'It is a map for the trip.',
      nowMs: 0,
    );
    ledger.deny(requestId: request!.id, nowMs: 1);

    expect(request.status, GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED);
    expect(ledger.grants, isEmpty);
    expect(ledger.deviceLockHeld, isTrue);
  });

  test('a saved night plan limits the pass and uses its barrier', () async {
    final ledger = ledgerFromNightPlan(
      NightPlan(
        id: 'night',
        enabled: true,
        lightsOutMinute: 22 * 60,
        wakeMinute: 7 * 60,
        passes: PassBudget(
          passesPerNight: 1,
          minutesPerPass: 10,
          unlock: BarrierStack(
            offlineAfterMinutes: 15,
            paths: [UnlockPath(id: 'buddy', buddy: BuddyPath(minApprovals: 1))],
            offline: BarrierStack(
              paths: [
                UnlockPath(id: 'offline-wait', wait: WaitPath(minutes: 60)),
                UnlockPath(
                  id: 'offline-type',
                  typedText: TypedTextPath(custom: 'Open it for the recipe.'),
                ),
              ],
            ),
          ),
        ),
      ),
      partnership: Partnership(
        id: 'sam',
        partnerDisplayName: 'Sam',
        status: PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE,
      ),
      passEngine: FakePassEngine(nowMs: 5),
    );

    expect(
      ledger.requestNightPass(reason: 'Too long', minutes: 30, nowMs: 5),
      isNull,
    );
    expect(ledger.fault, 'a night pass is 10 minutes');
    final request = ledger.requestNightPass(
      reason: 'Recipe',
      minutes: 10,
      nowMs: 5,
    );
    expect(request, isNotNull);
    expect(
      await ledger.approve(requestId: request!.id, minutes: 10, nowMs: 5),
      isNotNull,
    );
    expect(ledger.grants.single.scope.nightPass.nightPlanId, 'night');
    expect(ledger.offlinePhrase, 'Open it for the recipe.');
  });

  test('a review or a tamper record does not mint a grant', () async {
    final ledger = nightLedger();
    ledger.ingest(AccountabilityPayload(review: Review()));
    ledger.ingest(AccountabilityPayload(tamper: TamperRecord()));
    expect(ledger.grants, isEmpty);
    expect(ledger.requests, isEmpty);
    expect(ledger.statuses, isEmpty);
    expect(ledger.blocks, isEmpty);
  });

  test('duplicate block ids from one device are shown only once', () {
    final ledger = nightLedger();
    final block = AccountabilityPayload(
      fromDeviceId: 'phone-a',
      block: BlockRecord(id: 'event-1'),
    );
    ledger.ingest(block);
    ledger.ingest(block.deepCopy());
    ledger.ingest(
      AccountabilityPayload(
        fromDeviceId: 'phone-b',
        block: BlockRecord(id: 'event-1'),
      ),
    );
    expect(ledger.blocks, hasLength(2));
  });

  testWidgets('the buddy sharing screen lists sharing switches', (
    tester,
  ) async {
    final ledger = nightLedger();
    await _pump(tester, ledger);
    await tester.tap(find.text('Buddy'));
    await tester.pumpAndSettle();
    expect(
      find.text('Alex can approve unlocks and rule exceptions.'),
      findsOneWidget,
    );
    await tester.tap(find.text('Sharing (1/${BuddyCategory.values.length})'));
    await tester.pumpAndSettle();
    await tester.scrollUntilVisible(find.text('Grant Requests'), 200);
    expect(find.text('Grant Requests'), findsOneWidget);
    await tester.scrollUntilVisible(find.text('Daily Metrics'), 200);
    expect(find.text('Daily Metrics'), findsOneWidget);
    expect(find.text('Which rules are on'), findsNothing);
  });

  testWidgets('a hold uses the time the buddy typed and does not approve', (
    tester,
  ) async {
    var approved = false;
    int? held;
    await tester.binding.setSurfaceSize(const Size(800, 1600));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(
      MaterialApp(
        home: ReviewUnlockScreen(
          lead: 'Partner wants 30 minutes for ',
          accent: 'Social',
          tail: '.',
          meta: 'Waiting',
          reason: '',
          askedMinutes: 30,
          onApprove: (_) => approved = true,
          onDelay: (until) => held = until,
        ),
      ),
    );
    expect(find.text('No reason provided'), findsOneWidget);
    expect(find.textContaining('recipe'), findsNothing);
    expect(find.text('Instagram'), findsNothing);
    expect(find.text('Saturday, 15 min'), findsNothing);
    await tester.enterText(find.byType(TextField), '100');
    await tester.tap(find.text('Hold'));
    await tester.pump();
    expect(held, 100);
    expect(approved, isFalse);
  });

  testWidgets(
    'PairBuddyScreen shows neutral fallback with empty partner name',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(800, 1400));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      await tester.pumpWidget(
        const MaterialApp(
          home: PairBuddyScreen(partnerName: '', code: ''),
        ),
      );
      expect(find.text('Your buddy'), findsOneWidget);
      expect(find.text('Link buddy'), findsOneWidget);
      expect(find.textContaining('Alex'), findsNothing);
      expect(find.text('482913'), findsNothing);
    },
  );

  testWidgets('BuddyStatusPage displays approved and denied outcomes', (
    tester,
  ) async {
    final ledger = BuddyLedger.night(partnership: testBuddyPartnership());
    final req = ledger.requestRuleUnlock(
      flowId: 'social',
      flowTitle: 'Social',
      reason: 'Check work message',
      minutes: 15,
      nowMs: 1700000000000,
    )!;
    ledger.markDenied(req.id);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          buddyLedgerProvider.overrideWith(
            (ref) => ledger,
            disposeNotifier: false,
          ),
        ],
        child: MaterialApp.router(
          routerConfig: GoRouter(
            initialLocation: '/buddy/status',
            routes: buddyRoutes,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('No unlock request yet'), findsNothing);
    expect(find.text('Denied by Alex'), findsOneWidget);
    expect(find.text('Done'), findsOneWidget);
    expect(find.text('Cancel request'), findsNothing);
  });
}

Future<void> _pump(WidgetTester tester, BuddyLedger ledger) async {
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        enforcerProvider.overrideWithValue(Enforcer()),
        buddyLedgerProvider.overrideWith(
          (ref) => ledger,
          disposeNotifier: false,
        ),
      ],
      child: const LockinApp(),
    ),
  );
  await tester.pumpAndSettle();
}
