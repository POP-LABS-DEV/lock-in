import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/rules/edit_outcome.dart';
import 'package:lockin/rules/held_edits.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('a queued flow change is kept and a bundle restore is not', () {
    final bytes = PendingEdits(
      edits: [
        PendingEdit(
          id: 'edit-1',
          sentence: 'Turn this rule off.',
          op: EditOp(entity: 'flow', entityId: 'evening'),
        ),
        PendingEdit(
          id: 'edit-2',
          sentence: 'Restore rules from the server.',
          op: EditOp(entity: 'bundle', entityId: 'bundle'),
        ),
      ],
    ).writeToBuffer();

    final held = heldRuleEdits(bytes);
    expect(held, hasLength(1));
    expect(held.single.id, 'edit-1');
    expect(held.single.flowId, 'evening');
    expect(held.single.sentence, 'Turn this rule off.');
    expect(heldRuleEdits(const []), isEmpty);
  });

  test('extraOps inside a queued edit also map to their rule cards', () {
    final bytes = PendingEdits(
      edits: [
        PendingEdit(
          id: 'sync-1',
          sentence: 'Turn off rule A.\nTurn off rule B.',
          op: EditOp(entity: 'active-level', entityId: 'active-level'),
          extraOps: [
            EditOp(entity: 'flow', entityId: 'rule-a'),
            EditOp(entity: 'flow', entityId: 'rule-b'),
            EditOp(entity: 'flow', entityId: 'rule-a'),
          ],
        ),
      ],
    ).writeToBuffer();

    final held = heldRuleEdits(bytes);
    expect(held.map((e) => e.flowId).toList(), ['rule-a', 'rule-b']);
  });

  test('refusalLine translates edit_pending into plain English', () {
    final line = refusalLine(
      const EditResult.refused('edit_pending'),
      'Turning this rule off',
    );
    expect(line, isNotNull);
    expect(line, isNot(contains('edit_pending')));
    expect(line, contains('protected change'));
  });
}
