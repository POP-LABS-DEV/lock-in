import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/ledger.dart';
import 'package:lockin/rules/save_night.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'fake_pass_engine.dart';

void main() {
  test('a committed grant is handed to the recorder', () async {
    final seen = <Grant>[];
    final ledger = ledgerFromNightPlan(
      NightPlan(
        id: 'night',
        enabled: true,
        lightsOutMinute: 22 * 60,
        wakeMinute: 7 * 60,
        passes: PassBudget(
          passesPerNight: 1,
          minutesPerPass: 10,
          unlock: defaultNightUnlock(),
        ),
      ),
      partnership: Partnership(
        id: 'sam',
        partnerDisplayName: 'Sam',
        status: PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE,
      ),
      onGrant: seen.add,
      passEngine: FakePassEngine(nowMs: 3),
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
    expect(seen, [grant]);
    expect(seen.single.reason, 'Recipe');
  });
}
