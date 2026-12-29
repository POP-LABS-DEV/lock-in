import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:gallery/slides/moment_deck.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('a hard block shows go back, open, and ask', (tester) async {
    await tester.pumpWidget(
      MaterialApp(theme: LockinTheme.dark(), home: momentHardBlock()),
    );

    expect(find.text('Go back'), findsOneWidget);
    expect(find.text('Open what you meant'), findsOneWidget);
    expect(find.text('Ask for a pass'), findsOneWidget);
    expect(find.text('Continue'), findsNothing);
    expect(find.text('Instagram is blocked.'), findsOneWidget);
    expect(find.text('Until 7:00 am.'), findsOneWidget);
  });

  testWidgets('a cover can show a clock, a line, stats, and where it fired', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const BlockScreen(
          sentence: 'Instagram is blocked.',
          message: 'Put the phone down.',
          clock: '9:41',
          stats: '4 blocks today',
          source: 'Night\nForeground · com.instagram.android',
        ),
      ),
    );

    expect(find.text('9:41'), findsOneWidget);
    expect(find.text('Put the phone down.'), findsOneWidget);
    expect(find.text('4 blocks today'), findsOneWidget);
    expect(find.textContaining('Foreground'), findsOneWidget);
  });
}
