import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'package:lockin/rules/driving_gate.dart';

void main() {
  test('drivingGateFromDraft builds over_cap and over_limit any', () {
    final gate = drivingGateFromDraft(
      RuleDraft(
        id: 'd1',
        title: 'Driving',
        drivingPunishHoldS: 20,
        drivingUseCap: true,
        drivingUseLimit: true,
      ),
    );
    expect(gate, isNotNull);
    expect(gate!.whichKind(), Gate_Kind.any);
    expect(gate.any.gates, hasLength(2));
  });

  test('extractDrivingGate round trips hold', () {
    final draft = RuleDraft(
      id: 'd2',
      title: 'Driving',
      drivingPunishHoldS: 15,
      drivingUseCap: true,
      drivingUseLimit: false,
      drivingFailClosed: false,
    );
    final gate = drivingGateFromDraft(draft);
    final extracted = extractDrivingGate(gate);
    expect(extracted, isNotNull);
    expect(extracted!.useCap, isTrue);
    expect(extracted.useLimit, isFalse);
    expect(extracted.punishHoldS, 15);
  });
}
