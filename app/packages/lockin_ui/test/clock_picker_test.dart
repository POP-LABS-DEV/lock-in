import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) {
  return tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
}

void main() {
  testWidgets('the clock opens on the dial and returns the picked minute', (
    tester,
  ) async {
    int? picked;
    await _pump(
      tester,
      Builder(
        builder: (context) => ElevatedButton(
          onPressed: () async {
            picked = await pickClock(context, 21 * 60);
          },
          child: const Text('Pick'),
        ),
      ),
    );

    await tester.tap(find.text('Pick'));
    await tester.pumpAndSettle();

    final dialog = tester.widget<TimePickerDialog>(
      find.byType(TimePickerDialog),
    );
    expect(dialog.initialTime, const TimeOfDay(hour: 21, minute: 0));
    expect(dialog.initialEntryMode, TimePickerEntryMode.dial);

    await tester.tap(find.text('OK'));
    await tester.pumpAndSettle();

    expect(picked, 21 * 60);
  });

  testWidgets('a dismissed clock returns null', (tester) async {
    int? picked = 0;
    await _pump(
      tester,
      Builder(
        builder: (context) => ElevatedButton(
          onPressed: () async {
            picked = await pickClock(context, 0);
          },
          child: const Text('Pick'),
        ),
      ),
    );

    await tester.tap(find.text('Pick'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();

    expect(picked, isNull);
  });

  testWidgets('a minute past the day wraps onto the clock', (tester) async {
    await _pump(
      tester,
      Builder(
        builder: (context) => ElevatedButton(
          onPressed: () => pickClock(context, 25 * 60 + 30),
          child: const Text('Pick'),
        ),
      ),
    );

    await tester.tap(find.text('Pick'));
    await tester.pumpAndSettle();

    final dialog = tester.widget<TimePickerDialog>(
      find.byType(TimePickerDialog),
    );
    expect(dialog.initialTime, const TimeOfDay(hour: 1, minute: 30));
  });
}
