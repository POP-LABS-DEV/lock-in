import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) {
  return tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
}

void main() {
  testWidgets('a disabled row keeps its label and shows the reason', (
    tester,
  ) async {
    var switches = 0;
    await _pump(
      tester,
      LockinGroup(
        children: [
          DisabledRow(
            reason: 'Not available on this phone',
            child: GroupRow(
              icon: Icons.hourglass_empty_rounded,
              title: 'Pause before opening',
              trailing: LockinSwitch(
                value: false,
                onChanged: (_) => switches++,
              ),
            ),
          ),
        ],
      ),
    );

    expect(find.text('Pause before opening'), findsOneWidget);
    expect(find.text('Not available on this phone'), findsOneWidget);

    await tester.tap(find.text('Pause before opening'), warnIfMissed: false);
    await tester.pumpAndSettle();

    expect(switches, 0);
  });

  testWidgets('a disabled picker keeps its label and shows the reason', (
    tester,
  ) async {
    await _pump(
      tester,
      DisabledRow(
        reason: 'Not available on this phone',
        child: ValuePicker<int>(
          values: const [15, 30, 60],
          selected: 15,
          label: (value) => '$value min',
        ),
      ),
    );

    expect(find.text('15 min'), findsWidgets);
    expect(find.text('Not available on this phone'), findsOneWidget);
  });
}
