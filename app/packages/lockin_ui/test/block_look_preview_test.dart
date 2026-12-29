import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _png =
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';

Future<void> _pump(
  WidgetTester tester, {
  BlockLookValue value = const BlockLookValue(),
  TextEditingController? message,
  ImageProvider? previewPhoto,
  Color solidColor = const Color(0xFF4A148C),
}) {
  tester.view.physicalSize = const Size(390, 844);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  return tester.pumpWidget(
    MaterialApp(
      theme: LockinTheme.dark(),
      home: BlockLookScreen(
        value: value,
        messageController: message,
        previewPhoto: previewPhoto,
        solidColor: solidColor,
      ),
    ),
  );
}

void main() {
  testWidgets('the preview shows the sample block and follows the cover line', (
    tester,
  ) async {
    final message = TextEditingController(text: 'Put the phone down.');
    addTearDown(message.dispose);
    await _pump(tester, message: message);

    expect(find.text('PREVIEW'), findsOneWidget);
    expect(find.text('Instagram'), findsWidgets);
    expect(find.text('Daily limit reached'), findsWidgets);
    expect(find.text('Put the phone down.'), findsWidgets);
    expect(find.text('Full Preview'), findsOneWidget);
    expect(find.text('9:41'), findsNothing);

    await tester.enterText(find.byType(TextField).first, 'Stay here');
    await tester.pump();

    expect(find.text('Stay here'), findsWidgets);
    expect(find.text('Put the phone down.'), findsNothing);
  });

  testWidgets('clock, stats, and source follow the switches', (tester) async {
    await _pump(
      tester,
      value: const BlockLookValue(
        kind: BlockLookKind.theme,
        themeId: 'forest',
        showClock: true,
        showStats: true,
        showSource: true,
        message: 'A line',
      ),
    );

    expect(find.text('9:41'), findsOneWidget);
    expect(find.text('3 blocks today · 42m'), findsOneWidget);
    expect(find.text('Daily limit · Instagram'), findsOneWidget);
  });

  testWidgets('full preview opens and Go back closes it', (tester) async {
    await _pump(
      tester,
      previewPhoto: MemoryImage(Uint8List.fromList(base64Decode(_png))),
      value: const BlockLookValue(kind: BlockLookKind.image),
    );

    await tester.tap(find.byKey(const ValueKey('block-preview-full')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));

    final goBack = find.descendant(
      of: find.byType(Dialog),
      matching: find.text('Go back'),
    );
    expect(goBack, findsOneWidget);
    await tester.tap(goBack);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.byType(Dialog), findsNothing);
  });
}
