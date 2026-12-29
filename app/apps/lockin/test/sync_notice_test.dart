import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/sync_notice.dart';
import 'package:lockin/rules/held_edits.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('a queued loosen is waiting, not a failed pull', () {
    final notice = syncFailureNotice(
      'PlatformException(refused, edit_pending, null, null)',
      waiting: 'Turn this rule off.',
    );
    expect(
      notice,
      'Waiting on this device: Turn this rule off. Everything else from the sync was saved.',
    );
    expect(notice, isNot(contains('Sync failed')));
    expect(notice, isNot(contains('PlatformException')));
    expect(notice, isNot(contains('computer')));
    expect(notice, isNot(contains('phone')));
    expect(
      syncWaitingNotice('Turn protection off.\nDelete this rule.'),
      'Waiting on this device: Turn protection off. Delete this rule. Everything else from the sync was saved.',
    );
  });

  test('other failures stay as the raw sync error', () {
    expect(
      syncFailureNotice('relay not connected'),
      'Sync failed: relay not connected',
    );
  });

  test('a deadline from the account server is plain English', () {
    const raw =
        'gRPC Error (code: 4, codeName: DEADLINE_EXCEEDED, message: Deadline exceeded)';
    final notice = syncFailureNotice(raw);
    expect(
      notice,
      'Sync failed: The account server did not answer in time. A hanging route, including IPv6, can cause that.',
    );
    expect(notice, isNot(contains('codeName')));
    expect(notice, isNot(contains('DEADLINE_EXCEEDED')));
    expect(notice, isNot(contains('gRPC')));
  });

  test('a bundle restore sentence is readable', () {
    final bytes = PendingEdits(
      edits: [
        PendingEdit(
          sentence: 'Restore rules from the server.',
          op: EditOp(entity: 'bundle', entityId: 'bundle'),
        ),
      ],
    ).writeToBuffer();
    expect(heldEditSentences(bytes), 'Restore rules from the server.');
    expect(heldRuleEdits(bytes), isEmpty);
  });
}
