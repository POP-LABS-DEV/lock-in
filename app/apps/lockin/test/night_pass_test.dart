import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/ledger.dart';
import 'package:lockin/rules/save_night.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'fake_pass_engine.dart';

void main() {
  final sam = Partnership(
    id: 'sam',
    partnerDisplayName: 'Sam',
    status: PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE,
  );

  NightPlan openNight({int passes = 1, int length = 10}) {
    return NightPlan(
      id: 'night',
      enabled: true,
      lightsOutMinute: 22 * 60,
      wakeMinute: 7 * 60,
      passes: PassBudget(
        passesPerNight: passes,
        minutesPerPass: length,
        unlock: defaultNightUnlock(),
      ),
    );
  }

  test(
    'an approval mints through the engine and keeps its lease times',
    () async {
      final engine = FakePassEngine(nowMs: 3);
      final ledger = ledgerFromNightPlan(
        openNight(),
        partnership: sam,
        passEngine: engine,
      );

      final request = ledger.requestNightPass(
        reason: 'Recipe',
        minutes: 10,
        nowMs: 3,
      );
      final grant = await ledger.approve(
        requestId: request!.id,
        minutes: 10,
        nowMs: 3,
      );

      expect(grant, isNotNull);
      expect(grant!.id, 'lease-1');
      expect(grant.startsAtUnixMs, Int64(3));
      expect(grant.endsAtUnixMs, Int64(3 + 10 * 60 * 1000));
      expect(grant.scope.whichKind(), GrantScope_Kind.nightPass);
      expect(engine.requested.single.planId, 'night');
      expect(engine.requested.single.minutes, 10);
      expect(ledger.grants, hasLength(1));
    },
  );

  test(
    'an engine refusal leaves the night closed and names the reason',
    () async {
      final engine = FakePassEngine(refusal: 'budget');
      final ledger = ledgerFromNightPlan(
        openNight(),
        partnership: sam,
        passEngine: engine,
      );

      final request = ledger.requestNightPass(
        reason: 'Recipe',
        minutes: 10,
        nowMs: 1,
      );
      final grant = await ledger.approve(
        requestId: request!.id,
        minutes: 10,
        nowMs: 1,
      );

      expect(grant, isNull);
      expect(ledger.grants, isEmpty);
      expect(ledger.fault, 'that is past the night pass budget');
    },
  );

  test('without a pass engine nothing is minted', () async {
    final ledger = ledgerFromNightPlan(openNight(), partnership: sam);
    final request = ledger.requestNightPass(
      reason: 'Recipe',
      minutes: 10,
      nowMs: 1,
    );

    expect(
      await ledger.approve(requestId: request!.id, minutes: 10, nowMs: 1),
      isNull,
    );
    expect(ledger.fault, 'the night pass engine is not running');
  });

  test('the offline path sends the typed line and no proof', () async {
    final engine = FakePassEngine(nowMs: 5);
    final ledger = ledgerFromNightPlan(
      openNight(),
      partnership: sam,
      passEngine: engine,
    )..relayDown(0);
    final doneAt =
        (ledger.stack.offlineAfterMinutes + ledger.offlineWaitMinutes) *
        60 *
        1000;
    final request = ledger.requestNightPass(
      reason: 'Recipe',
      minutes: 10,
      nowMs: 0,
    );

    final grant = await ledger.completeOffline(
      requestId: request!.id,
      typed: nightOfflinePhrase,
      nowMs: doneAt,
    );

    expect(grant, isNotNull);
    expect(engine.requested.single.offlineTyped, nightOfflinePhrase);
    expect(engine.requested.single.proved, isFalse);
    expect(grant!.passedPathIds, ['offline-wait', 'offline-type']);
  });

  test('zero passes and an empty barrier refuse the ask', () {
    final none = ledgerFromNightPlan(
      openNight(passes: 0),
      partnership: sam,
      passEngine: FakePassEngine(),
    );
    expect(
      none.requestNightPass(reason: 'Recipe', minutes: 10, nowMs: 1),
      isNull,
    );
    expect(none.fault, 'no night passes left');

    final empty = BuddyLedger(
      stack: BarrierStack(),
      partnership: sam,
      passesPerNight: 1,
      minutesPerPass: 10,
      planId: 'night',
    );
    expect(
      empty.requestNightPass(reason: 'Recipe', minutes: 10, nowMs: 1),
      isNull,
    );
    expect(empty.fault, 'night pass has no unlock');
  });

  test('a request longer than the pass is refused before the engine', () {
    final ledger = ledgerFromNightPlan(
      openNight(length: 10),
      partnership: sam,
      passEngine: FakePassEngine(),
    );
    expect(
      ledger.requestNightPass(reason: 'Recipe', minutes: 15, nowMs: 1),
      isNull,
    );
    expect(ledger.fault, 'a night pass is 10 minutes');
  });
}
