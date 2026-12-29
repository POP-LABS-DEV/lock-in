import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/buddy/buddy_channel.dart';
import 'package:lockin/buddy/buddy_provider.dart';
import 'package:lockin/buddy/ledger.dart';
import 'package:lockin/main.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'fakes/buddy_fixtures.dart';

void main() {
  testWidgets('/buddy/grant shows FREEZE_INSTALLS and does not self-approve', (
    tester,
  ) async {
    final ledger = BuddyLedger.night(partnership: testBuddyPartnership());
    final session = _HeldChannel();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          enforcerProvider.overrideWithValue(Enforcer()),
          buddyLedgerProvider.overrideWith(
            (ref) => ledger,
            disposeNotifier: false,
          ),
          buddySessionProvider.overrideWithValue(session),
        ],
        child: const LockinApp(),
      ),
    );
    await tester.pumpAndSettle();
    GoRouter.of(tester.element(find.text('Rules').first))
        .go('/buddy/grant?kind=FREEZE_INSTALLS');
    await tester.pumpAndSettle();

    expect(find.text('Allow new installs.'), findsWidgets);
    expect(find.text('FREEZE_INSTALLS'), findsNothing);
    expect(find.textContaining('Approve'), findsNothing);

    await tester.tap(find.text('Ask Alex'));
    await tester.pumpAndSettle();

    expect(find.text('Allow new installs.'), findsWidgets);
    expect(find.text('FREEZE_INSTALLS'), findsNothing);
    expect(find.textContaining('Approve'), findsNothing);
    expect(session.approvals, 0);
    final request = ledger.openRequest;
    expect(request, isNotNull);
    expect(ledger.owns(request!.id), isTrue);
    expect(ledger.editKind(request), 'FREEZE_INSTALLS');
    expect(ledger.grants, isEmpty);
  });

  test(
    'owned approve cannot mint an upstream change without partner proof',
    () async {
      final ledger = BuddyLedger.night(partnership: testBuddyPartnership());
      const now = 10;
      final request = ledger.requestUpstreamChange(
        tunnelId: 'abc123',
        nowMs: now,
      );

      expect(request, isNotNull);
      expect(request!.scope.whichKind(), GrantScope_Kind.upstreamChange);
      expect(request.scope.upstreamChange.upstreamId, 'abc123');
      expect(request.customMinutes, levelEditMinutes);

      expect(
        await ledger.approve(
          requestId: request.id,
          minutes: levelEditMinutes,
          nowMs: now,
        ),
        isNull,
      );
      expect(ledger.fault, 'a buddy has to allow this upstream change');
      expect(ledger.grants, isEmpty);
      expect(ledger.decisions, isEmpty);

      final grant = await ledger.commitMinted(
        requestId: request.id,
        minutes: levelEditMinutes,
        nowMs: now,
      );
      expect(grant, isNotNull);
      expect(grant!.scope.whichKind(), GrantScope_Kind.upstreamChange);
      expect(grant.scope.upstreamChange.upstreamId, 'abc123');
    },
  );

  test('owned approve cannot mint a level edit; commitMinted can', () async {
    final ledger = BuddyLedger.night(partnership: testBuddyPartnership());
    const now = 10;
    final request = ledger.requestLevelEdit(
      kind: 'FREEZE_INSTALLS',
      nowMs: now,
    );

    expect(request, isNotNull);
    expect(ledger.editKind(request!), 'FREEZE_INSTALLS');
    expect(request.customMinutes, levelEditMinutes);

    expect(
      await ledger.approve(
        requestId: request.id,
        minutes: levelEditMinutes,
        nowMs: now,
      ),
      isNull,
    );
    expect(ledger.fault, 'a buddy has to allow this level edit');
    expect(ledger.grants, isEmpty);

    final grant = await ledger.commitMinted(
      requestId: request.id,
      minutes: levelEditMinutes,
      nowMs: now,
    );

    expect(grant, isNotNull);
    expect(grant!.scope.whichKind(), GrantScope_Kind.levelEdit);
    expect(grant.reason, levelEditSentence('FREEZE_INSTALLS'));
    expect(ledger.deviceLockHeld, isTrue);
    expect(
      ledger.requestNightPass(
        reason: 'Need a recipe from a creator.',
        minutes: 30,
        nowMs: now + 1,
      ),
      isNotNull,
    );
  });

  test('the night offline path cannot turn protection off', () async {
    final ledger = BuddyLedger.night(partnership: testBuddyPartnership())
      ..relayDown(0);
    final request = ledger.requestLevelEdit(
      kind: 'device protection',
      nowMs: 0,
    );
    expect(request, isNotNull);
    final doneAt =
        (ledger.stack.offlineAfterMinutes + ledger.offlineWaitMinutes) * 60000;
    expect(
      await ledger.completeOffline(
        requestId: request!.id,
        typed: nightOfflinePhrase,
        nowMs: doneAt,
      ),
      isNull,
    );
    expect(ledger.fault, 'offline path cannot change a level');
    expect(ledger.grants, isEmpty);
    expect(ledger.deviceLockHeld, isTrue);
  });
}

class _HeldChannel implements BuddyChannel {
  int approvals = 0;

  @override
  bool get linked => true;

  @override
  bool get devServer => false;

  @override
  String? code;

  @override
  bool get sharesAllowed => false;

  @override
  Future<void> showCode() async {}

  @override
  Future<void> enterCode(String raw) async {}

  @override
  Future<void> push() async {}

  @override
  Future<void> approve({
    required String requestId,
    required int minutes,
  }) async {
    approvals += 1;
  }

  @override
  Future<void> deny({required String requestId}) async {}
}
