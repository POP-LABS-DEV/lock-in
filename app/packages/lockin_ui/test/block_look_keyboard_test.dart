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
        home: BlockLookScreen(
          value: const BlockLookValue(
            kind: BlockLookKind.image,
            imageIds: ['img1', 'img2', 'img3'],
            cycleSeconds: 15,
            message: 'Put the phone down.',
          ),
          messageController: TextEditingController(text: 'Put the phone down.'),
        ),
      ),
    ),
  );
}

void main() {
  testWidgets('the cover line scrolls clear of the keyboard', (tester) async {
    await _pump(tester, inset: _keyboard);

    final field = find.byType(TextField).first;
    await tester.ensureVisible(field);
    await tester.pump();

    expect(
      tester.getRect(field).bottom,
      lessThanOrEqualTo(_size.height - _keyboard),
    );
  });

  testWidgets('two photos show the change-photo slider', (tester) async {
    await _pump(tester);

    final change = find.text('Change photo');
    await tester.dragUntilVisible(
      change,
      find.byType(Scrollable).first,
      const Offset(0, -240),
    );
    await tester.pump();

    expect(change, findsOneWidget);
    expect(find.byType(Slider), findsOneWidget);
    expect(find.textContaining('skipping the last three'), findsOneWidget);
  });
}
