import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) {
  return tester.pumpWidget(
    MaterialApp(
      theme: LockinTheme.dark(),
      home: Scaffold(body: child),
    ),
  );
}

Future<void> _scrollTo(
  WidgetTester tester,
  Finder finder, {
  double delta = 240,
}) async {
  await tester.scrollUntilVisible(
    finder,
    delta,
    scrollable: find.byType(Scrollable).first,
  );
  await tester.pump();
}

Finder _inAction(Finder matcher) {
  final column = find
      .ancestor(of: find.text('Stay blocked'), matching: find.byType(Column))
      .first;
  return find.descendant(of: column, matching: matcher);
}

void main() {
  testWidgets('until closed is 0 and a set time starts at 5', (tester) async {
    final saved = <RuleDraft>[];
    await _pump(
      tester,
      RuleEditorScreen(
        draft: const RuleDraft(action: 'launch'),
        onSave: saved.add,
      ),
    );

    await _scrollTo(
      tester,
      find.text('Covered until you leave the app, with no timed lockout.'),
    );
    expect(
      tester
          .widget<LockinChip>(
            find.widgetWithText(LockinChip, 'Until app is closed'),
          )
          .selected,
      isTrue,
    );
    expect(_inAction(find.text('None')), findsNothing);
    expect(_inAction(find.text('5 min')), findsNothing);

    await _scrollTo(tester, find.text('For a set time'), delta: -80);
    await tester.tap(find.text('For a set time'));
    await tester.pump();
    await _scrollTo(
      tester,
      find.text('Stays blocked for 5 minutes even after you reopen it.'),
    );
    expect(_inAction(find.text('5 min')), findsWidgets);

    await _scrollTo(tester, find.text('Close it'), delta: -240);
    await tester.tap(find.text('Close it'));
    await tester.pump();
    await _scrollTo(
      tester,
      find.text('The app closes and stays blocked for 5 minutes.'),
    );

    await _scrollTo(tester, find.text('Until app is closed'), delta: -80);
    await tester.tap(find.text('Until app is closed'));
    await tester.pump();
    await _scrollTo(
      tester,
      find.text('The app closes and unblocks once closed.'),
    );
    expect(_inAction(find.text('5 min')), findsNothing);

    await tester.tap(find.text('Save rule'));
    await tester.pump();
    expect(saved.single.action, 'close');
    expect(saved.single.lockoutMinutes, 0);
  });

  testWidgets('a stored odd lockout stays on the time picker', (tester) async {
    await _pump(
      tester,
      const RuleEditorScreen(
        draft: RuleDraft(action: 'launch', lockoutMinutes: 90),
      ),
    );

    await _scrollTo(tester, find.text('Stay blocked'));
    expect(
      tester
          .widget<LockinChip>(find.widgetWithText(LockinChip, 'For a set time'))
          .selected,
      isTrue,
    );
    expect(_inAction(find.text('90 min')), findsWidgets);
    expect(
      find.text('Stays blocked for 90 minutes even after you reopen it.'),
      findsOneWidget,
    );
  });
}
