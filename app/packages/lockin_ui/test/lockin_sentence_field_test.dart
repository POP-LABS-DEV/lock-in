import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Widget _wrap(Widget child, {double inset = 0}) {
  return MediaQuery(
    data: MediaQueryData(
      size: const Size(390, 844),
      viewInsets: EdgeInsets.only(bottom: inset),
    ),
    child: MaterialApp(
      theme: LockinTheme.dark(),
      home: Scaffold(
        body: Padding(padding: const EdgeInsets.all(16), child: child),
      ),
    ),
  );
}

List<TextSpan> _leafSpans(InlineSpan span) {
  if (span is TextSpan) {
    final children = span.children;
    if (children == null || children.isEmpty) return [span];
    return [for (final child in children) ..._leafSpans(child)];
  }
  return const [];
}

List<TextSpan> _painted(WidgetTester tester) {
  final field = tester.widget<TextField>(find.byType(TextField));
  final span = field.controller!.buildTextSpan(
    context: tester.element(find.byType(TextField)),
    style: const TextStyle(fontSize: 15),
    withComposing: false,
  );
  return _leafSpans(span);
}

void main() {
  testWidgets('renders target in grey and shows remaining chars when empty', (
    tester,
  ) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    const target = 'Focus first';

    await tester.pumpWidget(
      _wrap(LockinSentenceField(target: target, controller: controller)),
    );

    expect(find.text('11 chars left'), findsOneWidget);
    expect(find.text('Exact match'), findsNothing);
    expect(controller.text, isEmpty);

    final spans = _painted(tester);
    expect(spans, hasLength(1));
    expect(spans.single.text, target);
    expect(spans.single.style?.color, LockinPalette.dark.muted);
  });

  testWidgets(
    'colors matching green, mismatching red, and keeps upcoming grey',
    (tester) async {
      final controller = TextEditingController();
      addTearDown(controller.dispose);
      const target = 'Hello';

      await tester.pumpWidget(
        _wrap(LockinSentenceField(target: target, controller: controller)),
      );

      controller.text = 'Hex';
      await tester.pump();

      expect(find.text('1 wrong'), findsOneWidget);
      expect(find.text('2 chars left'), findsOneWidget);
      expect(controller.text, 'Hex');

      final paintedSpans = _painted(tester);
      expect(paintedSpans.map((s) => s.text).join(), 'Hexlo');
      expect(paintedSpans.map((s) => s.text).toList(), ['He', 'x', 'lo']);
      expect(paintedSpans[0].style?.color, LockinPalette.dark.ok);
      expect(paintedSpans[1].style?.color, LockinPalette.dark.danger);
      expect(paintedSpans[2].style?.color, LockinPalette.dark.muted);
    },
  );

  testWidgets('keeps a newline in the same paragraph as the grey tail', (
    tester,
  ) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    const target = 'Hello\nWorld';

    await tester.pumpWidget(
      _wrap(LockinSentenceField(target: target, controller: controller)),
    );

    controller.text = 'Hel';
    await tester.pump();

    expect(controller.text, 'Hel');
    final field = tester.widget<TextField>(find.byType(TextField));
    expect(field.controller!.text, 'Hel');
    expect(field.controller!.selection.extentOffset, 3);
    var spans = _painted(tester);
    expect(spans.map((s) => s.text).join(), target);
    expect(spans.map((s) => s.text).toList(), ['Hel', 'lo\nWorld']);
    expect(spans[0].style?.color, LockinPalette.dark.ok);
    expect(spans[1].style?.color, LockinPalette.dark.muted);

    controller.text = 'Hello\nWor';
    await tester.pump();

    expect(controller.text, 'Hello\nWor');
    spans = _painted(tester);
    expect(spans.map((s) => s.text).join(), target);
    expect(spans.map((s) => s.text).toList(), ['Hello\nWor', 'ld']);
    expect(spans[0].style?.color, LockinPalette.dark.ok);
    expect(spans[0].text, contains('\n'));
    expect(spans[1].style?.color, LockinPalette.dark.muted);
    expect(find.text('Exact match'), findsNothing);
  });

  testWidgets('a wrong character keeps the target newline in the grey tail', (
    tester,
  ) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    const target = 'Hello\nWorld';

    await tester.pumpWidget(
      _wrap(LockinSentenceField(target: target, controller: controller)),
    );

    controller.text = 'HellX';
    await tester.pump();

    expect(controller.text, 'HellX');
    expect(find.text('1 wrong'), findsOneWidget);
    final spans = _painted(tester);
    expect(spans.map((s) => s.text).join(), 'HellX\nWorld');
    expect(spans.last.text, '\nWorld');
    expect(spans.last.style?.color, LockinPalette.dark.muted);
    expect(
      spans.singleWhere((s) => s.text == 'X').style?.color,
      LockinPalette.dark.danger,
    );

    controller.text = 'HelloX';
    await tester.pump();
    final missedBreak = _painted(tester).singleWhere((s) => s.text == 'X');
    expect(missedBreak.style?.color, LockinPalette.dark.danger);
    expect(missedBreak.style?.backgroundColor, isNotNull);

    controller.text = target;
    await tester.pump();
    expect(controller.text, target);
    expect(find.text('Exact match'), findsOneWidget);
    expect(_painted(tester).map((s) => s.text).join(), target);
  });

  testWidgets('an extra character in the middle is red by itself', (
    tester,
  ) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    const target = 'Focus first';

    await tester.pumpWidget(
      _wrap(LockinSentenceField(target: target, controller: controller)),
    );

    controller.text = 'FoXcus first';
    await tester.pump();

    expect(find.text('1 wrong'), findsOneWidget);
    expect(find.text('1 extra'), findsOneWidget);
    var spans = _painted(tester);
    expect(spans.map((s) => s.text).toList(), ['Fo', 'X', 'cus first']);
    expect(spans[0].style?.color, LockinPalette.dark.ok);
    expect(spans[1].style?.color, LockinPalette.dark.danger);
    expect(spans[2].style?.color, LockinPalette.dark.ok);

    controller.text = 'FoXcus firs';
    await tester.pump();

    expect(find.text('1 wrong'), findsOneWidget);
    expect(find.text('1 char left'), findsOneWidget);
    spans = _painted(tester);
    expect(spans.map((s) => s.text).join(), 'FoXcus first');
    expect(spans.map((s) => s.text).toList(), ['Fo', 'X', 'cus firs', 't']);
    expect(spans[0].style?.color, LockinPalette.dark.ok);
    expect(spans[1].style?.color, LockinPalette.dark.danger);
    expect(spans[2].style?.color, LockinPalette.dark.ok);
    expect(spans[3].style?.color, LockinPalette.dark.muted);

    controller.text = 'FoXYcus first';
    await tester.pump();

    expect(find.text('2 wrong'), findsOneWidget);
    expect(find.text('2 extra'), findsOneWidget);
    spans = _painted(tester);
    expect(spans.map((s) => s.text).toList(), ['Fo', 'XY', 'cus first']);
    expect(spans[1].style?.color, LockinPalette.dark.danger);
    expect(spans[2].style?.color, LockinPalette.dark.ok);
  });

  testWidgets('a wrong letter in place does not shift the rest', (
    tester,
  ) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    const target = 'Hello';

    await tester.pumpWidget(
      _wrap(LockinSentenceField(target: target, controller: controller)),
    );

    controller.text = 'Hexlo';
    await tester.pump();

    expect(find.text('1 wrong'), findsOneWidget);
    expect(find.text('0 chars left'), findsOneWidget);
    final spans = _painted(tester);
    expect(spans.map((s) => s.text).toList(), ['He', 'x', 'lo']);
    expect(spans[0].style?.color, LockinPalette.dark.ok);
    expect(spans[1].style?.color, LockinPalette.dark.danger);
    expect(spans[2].style?.color, LockinPalette.dark.ok);
  });

  testWidgets('shows Exact match when complete and extra count when over', (
    tester,
  ) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    const target = 'Hi';

    await tester.pumpWidget(
      _wrap(LockinSentenceField(target: target, controller: controller)),
    );

    controller.text = 'Hi';
    await tester.pump();
    expect(controller.text, 'Hi');
    expect(find.text('Exact match'), findsOneWidget);
    expect(find.text('0 chars left'), findsOneWidget);

    controller.text = 'Hi!!';
    await tester.pump();
    expect(controller.text, 'Hi!!');
    expect(find.text('2 wrong'), findsOneWidget);
    expect(find.text('2 extra'), findsOneWidget);
  });

  testWidgets('delete and paste cannot write the sentence', (tester) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    const target = 'Focus first';

    await tester.pumpWidget(
      _wrap(LockinSentenceField(target: target, controller: controller)),
    );

    final field = tester.widget<TextField>(find.byType(TextField));
    expect(field.enableInteractiveSelection, isFalse);
    expect(field.contextMenuBuilder, isNotNull);
    final menu = field.contextMenuBuilder!(
      tester.element(find.byType(TextField)),
      tester.state<EditableTextState>(find.byType(EditableText)),
    );
    expect(menu, isA<SizedBox>());
    expect((menu as SizedBox).child, isNull);
    expect(field.controller!.text, isEmpty);

    await tester.showKeyboard(find.byType(TextField));
    tester.testTextInput.updateEditingValue(
      TextEditingValue(
        text: target.substring(1),
        selection: const TextSelection.collapsed(offset: 0),
      ),
    );
    await tester.pump();
    expect(controller.text, isEmpty);
    expect(field.controller!.text, isEmpty);

    tester.testTextInput.updateEditingValue(
      const TextEditingValue(
        text: 'F',
        selection: TextSelection.collapsed(offset: 1),
      ),
    );
    await tester.pump();
    expect(controller.text, 'F');
    expect(find.text('Exact match'), findsNothing);

    tester.testTextInput.updateEditingValue(
      TextEditingValue(
        text: target,
        selection: TextSelection.collapsed(offset: target.length),
      ),
    );
    await tester.pump();
    expect(controller.text, 'F');

    var typed = 'F';
    for (var i = 1; i < target.length; i++) {
      typed = target.substring(0, i + 1);
      tester.testTextInput.updateEditingValue(
        TextEditingValue(
          text: typed,
          selection: TextSelection.collapsed(offset: typed.length),
        ),
      );
      await tester.pump();
    }
    expect(controller.text, target);
    expect(find.text('Exact match'), findsOneWidget);

    tester.testTextInput.updateEditingValue(
      TextEditingValue(
        text: target.substring(0, target.length - 1),
        selection: TextSelection.collapsed(offset: target.length - 1),
      ),
    );
    await tester.pump();
    expect(controller.text, 'Focus firs');
    expect(find.text('Exact match'), findsNothing);

    final inner = tester.widget<TextField>(find.byType(TextField)).controller!;
    inner.selection = TextSelection(
      baseOffset: 0,
      extentOffset: inner.text.length,
    );
    expect(inner.selection.isCollapsed, isTrue);
    expect(inner.text, isNot(target));
  });

  testWidgets('LockinScaffold hides footer when keyboard inset is open', (
    tester,
  ) async {
    const size = Size(390, 844);
    const keyboard = 336.0;
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      MediaQuery(
        data: const MediaQueryData(
          size: size,
          viewInsets: EdgeInsets.only(bottom: keyboard),
        ),
        child: MaterialApp(
          theme: LockinTheme.dark(),
          home: LockinScaffold(
            title: 'Challenge',
            footer: const Text('Pinned Footer'),
            body: ListView(
              children: const [SizedBox(height: 600), Text('Bottom Item')],
            ),
          ),
        ),
      ),
    );

    expect(find.text('Pinned Footer'), findsNothing);
    final listRect = tester.getRect(find.byType(ListView));
    expect(listRect.bottom, closeTo(size.height - keyboard, 0.5));
  });
}
