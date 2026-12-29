import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/review_route.dart';
import 'package:lockin/rules/calendar_gate.dart';
import 'package:lockin/rules/save_flow.dart';
import 'package:lockin/rules/stored_save.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('span label uses to, not a dash', () {
    final label = calendarSpanLabel(
      DateTime(2026, 11, 20, 13, 15),
      DateTime(2026, 11, 20, 14, 45),
    );
    expect(label, '1:15 PM to 2:45 PM (1h 30m)');
    expect(label.contains('\u2013'), isFalse);
    expect(label.contains('\u2014'), isFalse);
  });

  test('gap route opens the quick log', () {
    expect(calendarGapRoute('lockin_calendar_gap=1'), '/calendar/log');
    expect(calendarGapRoute('lockin_calendar_gap'), '/calendar/log');
    expect(calendarGapRoute('/calendar/log'), '/calendar/log');
    expect(calendarGapRoute('/rules/review'), isNull);
  });

  test('one gap threshold is a single signal gate', () {
    const draft = RuleDraft(
      id: 'gap',
      title: 'Log the gap',
      when: 0,
      calendarGapMinutes: 30,
      calendarFailClosed: true,
    );
    final gate = calendarGateFromDraft(draft)!;
    expect(gate.whichKind(), Gate_Kind.signal);
    expect(gate.signal.extensionId, calendarExtensionId);
    expect(gate.signal.signalId, 'largest_gap_minutes');
    expect(gate.signal.comparison.op, ComparisonOp.COMPARISON_OP_GE);
    expect(gate.signal.comparison.operand.intValue.toInt(), 30);
    expect(gate.signal.whenMissing, isTrue);

    final restored = draftFromFlow(flowFromDraft(draft));
    expect(restored.calendarGapMinutes, 30);
    expect(restored.calendarUnloggedMinutes, isNull);
    expect(restored.calendarFailClosed, isTrue);
    expect(restored.signals, isEmpty);
  });

  test('blank day threshold is a single signal gate', () {
    const draft = RuleDraft(
      id: 'blank',
      title: 'Log the day',
      when: 0,
      calendarUnloggedMinutes: 60,
    );
    final gate = calendarGateFromDraft(draft)!;
    expect(gate.signal.signalId, 'unlogged_minutes_today');
    expect(gate.signal.comparison.operand.intValue.toInt(), 60);
    expect(gate.signal.whenMissing, isFalse);
    final restored = draftFromFlow(flowFromDraft(draft));
    expect(restored.calendarUnloggedMinutes, 60);
    expect(restored.calendarGapMinutes, isNull);
  });

  test('both thresholds are an any group and round-trip', () {
    const draft = RuleDraft(
      id: 'both',
      title: 'Either gap',
      when: 1,
      startMinute: 9 * 60,
      endMinute: 17 * 60,
      calendarGapMinutes: 30,
      calendarUnloggedMinutes: 90,
      calendarFailClosed: true,
    );
    final flow = flowFromDraft(draft);
    expect(flow.gate.whichKind(), Gate_Kind.all);
    final calendar = flow.gate.all.gates.last;
    expect(calendar.whichKind(), Gate_Kind.any);
    expect(calendar.any.gates, hasLength(2));
    final restored = draftFromFlow(flow);
    expect(restored.when, 1);
    expect(restored.calendarGapMinutes, 30);
    expect(restored.calendarUnloggedMinutes, 90);
    expect(restored.calendarFailClosed, isTrue);
    expect(restored.signals, isEmpty);

    final edited = RuleDraft(
      id: draft.id,
      title: draft.title,
      when: 1,
      startMinute: draft.startMinute,
      endMinute: draft.endMinute,
      days: draft.days,
      calendarGapMinutes: 45,
      calendarUnloggedMinutes: 90,
      calendarFailClosed: true,
    );
    final stored = flowFromStored(flow, edited);
    final again = draftFromFlow(stored);
    expect(again.calendarGapMinutes, 45);
    expect(again.calendarUnloggedMinutes, 90);
  });

  test('fail closed alone does not emit a gate', () {
    const draft = RuleDraft(when: 0, calendarFailClosed: true);
    expect(calendarGateFromDraft(draft), isNull);
    expect(flowFromDraft(draft).hasGate(), isFalse);
  });
}
