import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

AlarmClauseDraft _stop([AlarmClauseKind kind = AlarmClauseKind.signalDone]) =>
    AlarmClauseDraft(role: AlarmRole.ringWhen, kind: kind);

AlarmClauseDraft _quiet(AlarmClauseKind kind) =>
    AlarmClauseDraft(role: AlarmRole.quietWhile, kind: kind);

void main() {
  test('one task per alarm keeps the first stop gate', () {
    final saved = alarmClausesForSave([
      _stop(),
      _quiet(AlarmClauseKind.appOpen),
      _stop(AlarmClauseKind.quotaReached),
    ]);

    expect(saved.length, 2);
    expect(saved.first.role, AlarmRole.ringWhen);
    expect(saved.first.kind, AlarmClauseKind.signalDone);
    expect(saved.last.kind, AlarmClauseKind.appOpen);
  });

  test('quiet clauses keep one of each kind', () {
    final saved = alarmClausesForSave([
      _stop(),
      _quiet(AlarmClauseKind.appOpen),
      _quiet(AlarmClauseKind.profile),
      _quiet(AlarmClauseKind.appOpen),
      _quiet(AlarmClauseKind.window),
      _quiet(AlarmClauseKind.window),
    ]);

    expect(saved.map((clause) => clause.kind), [
      AlarmClauseKind.signalDone,
      AlarmClauseKind.appOpen,
      AlarmClauseKind.profile,
      AlarmClauseKind.window,
    ]);
  });

  test('an alarm with no task saves with no clauses at all', () {
    expect(alarmClausesForSave(const []), isEmpty);
    expect(alarmClausesForSave([_quiet(AlarmClauseKind.appOpen)]).length, 1);
  });
}
