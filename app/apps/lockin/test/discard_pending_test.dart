import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/rules/edit_outcome.dart';
import 'package:lockin/rules/held_edits.dart';

void main() {
  test('two rows with one id cancel once', () async {
    final calls = <String>[];
    final result = await discardPendingEdits(
      const [
        HeldRuleEdit(id: 'edit-1', flowId: 'rule-a', sentence: 'Turn off A.'),
        HeldRuleEdit(id: 'edit-1', flowId: 'rule-b', sentence: 'Turn off B.'),
      ],
      (id) async {
        calls.add(id);
        return const EditResult.ok();
      },
    );

    expect(calls, ['edit-1']);
    expect(result.cancelCalls, 1);
    expect(result.cleared, isTrue);
    expect(result.notice, isNull);
  });

  test('unknown_edit means the queued change is already gone', () async {
    final result = await discardPendingEdits(
      const [
        HeldRuleEdit(id: 'edit-1', flowId: 'rule-a', sentence: 'Turn off A.'),
      ],
      (_) async {
        throw PlatformException(code: 'refused', message: 'unknown_edit');
      },
    );

    expect(result.cleared, isTrue);
    expect(result.notice, isNull);
    expect(result.cancelCalls, 1);
  });

  test('a real refusal stays on the card with the reason', () async {
    const refused = EditResult.refused('protection_on');
    final result = await discardPendingEdits(const [
      HeldRuleEdit(id: 'edit-1', flowId: 'rule-a', sentence: 'Turn off A.'),
    ], (_) async => refused);

    final line = refusalLine(refused, 'Discarding this change');
    expect(result.cleared, isFalse);
    expect(result.notice, isNotNull);
    expect(result.notice, line);
    expect(result.notice, contains('protection_on'));
    expect(result.notice, isNot('Discarding this change was refused.'));
  });

  test('a challenge for a remaining edit is not a refusal', () async {
    final calls = <String>[];
    final result = await discardPendingEdits(
      const [
        HeldRuleEdit(id: 'edit-1', flowId: 'rule-a', sentence: 'Turn off A.'),
        HeldRuleEdit(id: 'edit-2', flowId: 'rule-b', sentence: 'Turn off B.'),
      ],
      (id) async {
        calls.add(id);
        if (id == 'edit-1') {
          return const EditResult.challenge('edit-2', 'loosen', 'Turn off B.');
        }
        return const EditResult.ok();
      },
    );

    expect(calls, ['edit-1', 'edit-2']);
    expect(result.cleared, isTrue);
    expect(result.notice, isNull);
  });
}
