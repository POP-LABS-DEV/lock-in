import 'package:lockin_proto/lockin_proto.dart';

import '../data/edit_result.dart';
import 'edit_outcome.dart';

/// One queued change that belongs to a single rule.
class HeldRuleEdit {
  const HeldRuleEdit({
    required this.id,
    required this.flowId,
    required this.sentence,
  });

  final String id;
  final String flowId;
  final String sentence;
}

/// Rule changes waiting in an encoded [PendingEdits] queue.
///
/// Inspects both [PendingEdit.op] and [PendingEdit.extraOps] so batched
/// edits still map back to every affected rule card.
List<HeldRuleEdit> heldRuleEdits(List<int> bytes) {
  if (bytes.isEmpty) return const [];
  final queue = PendingEdits.fromBuffer(bytes);
  final edits = <HeldRuleEdit>[];
  final seen = <String>{};
  for (final edit in queue.edits) {
    final ops = <EditOp>[if (edit.hasOp()) edit.op, ...edit.extraOps];
    for (final op in ops) {
      if (op.entity != 'flow' || op.entityId.isEmpty) continue;
      final key = '${edit.id}:${op.entityId}';
      if (!seen.add(key)) continue;
      edits.add(
        HeldRuleEdit(id: edit.id, flowId: op.entityId, sentence: edit.sentence),
      );
    }
  }
  return edits;
}

/// Sentences waiting in an encoded [PendingEdits] queue, including a restore.
String heldEditSentences(List<int> bytes) {
  if (bytes.isEmpty) return '';
  final queue = PendingEdits.fromBuffer(bytes);
  return queue.edits
      .map((edit) => edit.sentence.trim())
      .where((sentence) => sentence.isNotEmpty)
      .join('\n');
}

/// What happened while dropping the queued edits for one rule.
class DiscardPendingResult {
  const DiscardPendingResult({
    required this.cleared,
    this.notice,
    this.cancelCalls = 0,
  });

  /// Every distinct id was cancelled or already gone.
  final bool cleared;

  /// Refusal to show on the pending card. Null when [cleared].
  final String? notice;

  /// Cancel calls made. Rows that share an id count once.
  final int cancelCalls;
}

Future<EditResult> _cancelOne(
  Future<EditResult> Function(String id) cancel,
  String id,
) async {
  try {
    return await cancel(id);
  } catch (error) {
    return EditResult.from(error);
  }
}

/// Cancels each distinct queued id once.
///
/// Rows that share an id are one queued change. `unknown_edit` means that
/// id is already gone. A challenge for another edit still in the queue is
/// not a refusal. A real refusal stops and leaves the card up.
Future<DiscardPendingResult> discardPendingEdits(
  List<HeldRuleEdit> edits,
  Future<EditResult> Function(String id) cancel,
) async {
  final seen = <String>{};
  var cancelCalls = 0;
  for (final edit in edits) {
    final id = edit.id;
    if (id.isEmpty || !seen.add(id)) continue;
    cancelCalls += 1;
    final result = await _cancelOne(cancel, id);
    final reason = result.reason;
    if (reason != null && reason.contains('unknown_edit')) continue;
    final refused = reason != null && result.challengeId == null;
    if (refused) {
      return DiscardPendingResult(
        cleared: false,
        notice:
            refusalLine(result, 'Discarding this change') ??
            'Discarding this change was refused.',
        cancelCalls: cancelCalls,
      );
    }
  }
  return DiscardPendingResult(cleared: true, cancelCalls: cancelCalls);
}
