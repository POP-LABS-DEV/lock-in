import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/src/block_screen.dart';
import 'package:lockin_ui/src/theme.dart';

void main() {
  test('blockFill and blockPanel are 100% opaque to prevent content bleed', () {
    expect((blockFill.toARGB32() >>> 24) & 0xFF, 0xFF);
    expect((blockPanel.toARGB32() >>> 24) & 0xFF, 0xFF);
  });

  testWidgets(
    'BlockScreen renders real FilledButtons, headline, cover line, clock, stats, and source',
    (tester) async {
      tester.view.physicalSize = const Size(390, 844);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      var backed = 0;
      var opened = 0;
      var asked = 0;

      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: BlockScreen(
            sentence: 'Instagram is blocked.\nUntil 7:00 am.',
            futureYou: 'Read the book.',
            message: 'Put the phone down.',
            clock: '9:41',
            stats: '4 blocks today · 38 min in this app',
            source: 'Night\nForeground · com.instagram.android',
            choices: const [
              BlockChoice.goBack,
              BlockChoice.openMeant,
              BlockChoice.ask,
            ],
            onGoBack: () => backed++,
            onOpen: () => opened++,
            onAsk: () => asked++,
          ),
        ),
      );

      expect(find.text('Instagram is blocked.'), findsOneWidget);
      expect(find.text('Until 7:00 am.'), findsOneWidget);
      expect(find.text('Put the phone down.'), findsOneWidget);
      expect(find.text('Read the book.'), findsOneWidget);
      expect(find.text('9:41'), findsOneWidget);
      expect(find.text('4 blocks today · 38 min in this app'), findsOneWidget);
      expect(find.textContaining('com.instagram.android'), findsOneWidget);
      expect(find.byType(FilledButton), findsNWidgets(3));

      await tester.tap(find.text('Go back'));
      await tester.tap(find.text('Open what you meant'));
      await tester.tap(find.text('Ask for a pass'));
      await tester.pump();

      expect(backed, 1);
      expect(opened, 1);
      expect(asked, 1);
    },
  );
}
