import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('a tapped tick label is reported', (tester) async {
    final picked = <int>[];
    await _pump(
      tester,
      ValuePicker<int>(
        values: const [1, 5, 10, 15, 30],
        selected: 1,
        label: (value) => '$value min',
        onChanged: picked.add,
      ),
    );

    await tester.tap(find.text('10 min'));
    await tester.pumpAndSettle();

    expect(picked, [10]);
    expect(find.text('10 min'), findsWidgets);
  });

  testWidgets('dragging the slider is reported', (tester) async {
    final picked = <int>[];
    await _pump(
      tester,
      ValuePicker<int>(
        values: const [0, 1, 2, 3, 4, 5, 6, 7],
        selected: 0,
        label: (value) => '$value',
        onChanged: picked.add,
      ),
    );

    await tester.drag(find.byType(Slider), const Offset(200, 0));
    await tester.pumpAndSettle();

    expect(picked, isNotEmpty);
    expect(picked.last, greaterThan(0));
    expect(picked.last, lessThan(8));
  });

  testWidgets('a null onChanged greys out the picker and reports nothing', (
    tester,
  ) async {
    await _pump(
      tester,
      const ValuePicker<int>(values: [1, 5, 10], selected: 5, label: _label),
    );

    await tester.tap(find.text('10'));
    await tester.pumpAndSettle();

    final text = tester.widget<Text>(find.text('5').first);
    expect(text.style?.color, LockinPalette.dark.faint);
  });

  testWidgets('selected value and range are displayed', (tester) async {
    await _pump(
      tester,
      ValuePicker<int>(
        values: const [0, 1, 2, 3, 4],
        selected: 2,
        label: _label,
        onChanged: (_) {},
      ),
    );
    expect(find.text('2'), findsWidgets);
    expect(find.text('0 – 4'), findsOneWidget);
  });
}

String _label(int value) => '$value';

Future<void> _pump(WidgetTester tester, Widget child) async {
  tester.view.physicalSize = const Size(390, 844);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
  await tester.pump();
}
