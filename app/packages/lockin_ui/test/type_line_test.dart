import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('inline match feedback and a paste does not land', (
    tester,
  ) async {
    const shown = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
    final controller = TextEditingController();
    addTearDown(controller.dispose);

    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: LockinTypeLine(
            shown: shown,
            hint: 'Type that string',
            controller: controller,
          ),
        ),
      ),
    );

    expect(find.byKey(const Key('typed-challenge')), findsOneWidget);
    expect(find.text('${shown.length} chars left'), findsOneWidget);
    final field = tester.widget<TextField>(find.byType(TextField));
    expect(
      field.controller!
          .buildTextSpan(
            context: tester.element(find.byType(TextField)),
            style: const TextStyle(),
            withComposing: false,
          )
          .toPlainText(),
      shown,
    );
    expect(field.enableInteractiveSelection, isFalse);
    expect(field.contextMenuBuilder, isNotNull);
    final menu = field.contextMenuBuilder!(
      tester.element(find.byType(TextField)),
      tester.state<EditableTextState>(find.byType(EditableText)),
    );
    expect(menu, isA<SizedBox>());
    expect((menu as SizedBox).child, isNull);

    final formatter = field.inputFormatters!.first;
    const one = TextEditingValue(
      text: 'A',
      selection: TextSelection.collapsed(offset: 1),
    );
    expect(formatter.formatEditUpdate(const TextEditingValue(), one).text, 'A');
    expect(
      formatter
          .formatEditUpdate(
            one,
            const TextEditingValue(
              text: shown,
              selection: TextSelection.collapsed(offset: 32),
            ),
          )
          .text,
      'A',
    );
    expect(
      formatter
          .formatEditUpdate(
            const TextEditingValue(
              text: 'AB',
              selection: TextSelection(baseOffset: 0, extentOffset: 2),
            ),
            const TextEditingValue(
              text: 'XY',
              selection: TextSelection.collapsed(offset: 2),
            ),
          )
          .text,
      'AB',
    );

    await tester.showKeyboard(find.byType(TextField));
    final old = tester.widget<TextField>(find.byType(TextField)).controller!;
    tester.testTextInput.updateEditingValue(
      TextEditingValue(
        text: 'A${old.text}',
        selection: const TextSelection.collapsed(offset: 1),
      ),
    );
    await tester.pump();
    expect(controller.text, 'A');
    expect(find.text('${shown.length - 1} chars left'), findsOneWidget);

    await tester.enterText(find.byType(TextField), 'XYZNOTINTHESTRING!!');
    await tester.pump();
    expect(controller.text, 'A');

    controller.text = shown;
    await tester.pump();
    expect(controller.text, shown);
    expect(find.text('0 chars left'), findsOneWidget);
    final full = tester.widget<TextField>(find.byType(TextField)).controller!;
    tester.testTextInput.updateEditingValue(
      TextEditingValue(
        text: '${full.text}Z',
        selection: TextSelection.collapsed(offset: full.text.length + 1),
      ),
    );
    await tester.pump();
    expect(controller.text, shown);
  });
}
