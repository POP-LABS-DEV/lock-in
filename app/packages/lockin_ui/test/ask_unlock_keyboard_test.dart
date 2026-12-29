import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _size = Size(390, 844);
const _keyboard = 336.0;

Future<void> _pump(WidgetTester tester, {double inset = 0}) {
  tester.view.physicalSize = _size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  return tester.pumpWidget(
    MediaQuery(
      data: MediaQueryData(
        size: _size,
        viewInsets: EdgeInsets.only(bottom: inset),
      ),
      child: MaterialApp(
        theme: LockinTheme.light(),
        home: AskUnlockScreen(
          title: 'Unlock with Test Buddy',
          notice: 'A night unlock is 30 minutes.',
          options: const [
            SegmentOption(id: '15', label: '15m'),
            SegmentOption(id: '30', label: '30m'),
          ],
          selectedId: '30',
          onSelected: (_) {},
          reason: TextEditingController(),
          partnerName: 'Test Buddy',
          sendLabel: 'Request unlock',
          onSend: () {},
        ),
      ),
    ),
  );
}

void main() {
  testWidgets('the title names what unlocks and the buddy', (tester) async {
    await _pump(tester);

    expect(find.text('Unlock with Test Buddy'), findsOneWidget);
    expect(find.text('Request unlock'), findsOneWidget);
  });

  testWidgets('the reason field scrolls clear of the keyboard', (tester) async {
    await _pump(tester, inset: _keyboard);

    final field = find.byType(TextField).first;
    await tester.ensureVisible(field);
    await tester.pumpAndSettle();

    expect(
      tester.getRect(field).bottom,
      lessThanOrEqualTo(_size.height - _keyboard),
    );
  });

  testWidgets('with no keyboard the field sits where it was laid out', (
    tester,
  ) async {
    await _pump(tester);

    final field = find.byType(TextField).first;
    await tester.ensureVisible(field);
    await tester.pumpAndSettle();

    expect(tester.getRect(field).bottom, lessThanOrEqualTo(_size.height));
  });
}
