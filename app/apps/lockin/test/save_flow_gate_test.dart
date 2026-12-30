import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/save_flow.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('appendGateAdditions adds a new condition', () {
    const schedule = GateAddition(kind: GateAddKind.schedule);
    final flow = Flow(
      gate: Gate(all: GateList(gates: [gateFromAddition(schedule)!])),
    );

    appendGateAdditions(flow, const [
      GateAddition(kind: GateAddKind.quota, limitMinutes: 12),
    ]);

    final gates = flow.gate.all.gates;
    expect(gates, hasLength(2));
    expect(gates[0].whichKind(), Gate_Kind.schedule);
    expect(gates[1].whichKind(), Gate_Kind.quota);
    expect(gates[1].quota.limit.toInt(), 12);
  });

  test(
    'appendGateAdditions currently appends a restated schedule condition',
    () {
      const schedule = GateAddition(kind: GateAddKind.schedule);
      final flow = Flow(
        gate: Gate(all: GateList(gates: [gateFromAddition(schedule)!])),
      );

      appendGateAdditions(flow, const [schedule]);

      // The stored-condition check compares encoded buffers with List.contains,
      // which uses identity, so a restated schedule is appended again.
      expect(flow.gate.all.gates, hasLength(2));
      expect(flow.gate.all.gates[0].whichKind(), Gate_Kind.schedule);
      expect(flow.gate.all.gates[1].whichKind(), Gate_Kind.schedule);
    },
  );

  test('wrapGateNot wraps one child in negate', () {
    final flow = Flow(
      gate: Gate(
        all: GateList(
          gates: [
            gateFromAddition(const GateAddition(kind: GateAddKind.schedule))!,
            gateFromAddition(
              const GateAddition(kind: GateAddKind.quota, limitMinutes: 12),
            )!,
          ],
        ),
      ),
    );

    wrapGateNot(flow, 0);

    final gates = flow.gate.all.gates;
    expect(gates, hasLength(2));
    expect(gates[0].whichKind(), Gate_Kind.negate);
    expect(gates[0].negate.whichKind(), Gate_Kind.schedule);
    expect(gates[1].whichKind(), Gate_Kind.quota);
  });

  test('reorderGateChildren reorders when the order list is a permutation', () {
    final flow = Flow(
      gate: Gate(
        all: GateList(
          gates: [
            gateFromAddition(const GateAddition(kind: GateAddKind.schedule))!,
            gateFromAddition(
              const GateAddition(kind: GateAddKind.quota, limitMinutes: 12),
            )!,
            gateFromAddition(const GateAddition(kind: GateAddKind.cooldown))!,
          ],
        ),
      ),
    );

    reorderGateChildren(flow, const [2, 0, 1]);

    final gates = flow.gate.all.gates;
    expect(gates.map((gate) => gate.whichKind()), [
      Gate_Kind.cooldown,
      Gate_Kind.schedule,
      Gate_Kind.quota,
    ]);
  });

  test('reorderGateChildren leaves the tree unchanged for a bad order', () {
    final flow = Flow(
      gate: Gate(
        all: GateList(
          gates: [
            gateFromAddition(const GateAddition(kind: GateAddKind.schedule))!,
            gateFromAddition(
              const GateAddition(kind: GateAddKind.quota, limitMinutes: 12),
            )!,
          ],
        ),
      ),
    );
    final before = flow.gate.writeToBuffer();

    reorderGateChildren(flow, const [0, 0]);

    expect(flow.gate.writeToBuffer(), before);
    expect(flow.gate.all.gates.map((gate) => gate.whichKind()), [
      Gate_Kind.schedule,
      Gate_Kind.quota,
    ]);
  });

  test('removeGateChild removes a child when at least two children exist', () {
    final flow = Flow(
      gate: Gate(
        all: GateList(
          gates: [
            gateFromAddition(const GateAddition(kind: GateAddKind.schedule))!,
            gateFromAddition(
              const GateAddition(kind: GateAddKind.quota, limitMinutes: 12),
            )!,
          ],
        ),
      ),
    );

    removeGateChild(flow, 0);

    final gates = flow.gate.all.gates;
    expect(gates, hasLength(1));
    expect(gates.single.whichKind(), Gate_Kind.quota);
    expect(gates.single.quota.limit.toInt(), 12);
  });

  test('removeGateChild leaves a single child alone', () {
    final flow = Flow(
      gate: Gate(
        all: GateList(
          gates: [
            gateFromAddition(const GateAddition(kind: GateAddKind.schedule))!,
          ],
        ),
      ),
    );
    final before = flow.gate.writeToBuffer();

    removeGateChild(flow, 0);

    expect(flow.gate.writeToBuffer(), before);
    expect(flow.gate.all.gates, hasLength(1));
    expect(flow.gate.all.gates.single.whichKind(), Gate_Kind.schedule);
  });
}
