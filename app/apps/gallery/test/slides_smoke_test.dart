import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:gallery/deck.dart';
import 'package:gallery/gallery_chrome.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  final nav = GalleryNav(onTab: (_) {}, onBack: () {});
  final themes = {'dark': LockinTheme.dark(), 'light': LockinTheme.light()};

  for (final theme in themes.entries) {
    for (final page in deckPages) {
      testWidgets('${page.golden} lays out on a phone in ${theme.key}', (
        tester,
      ) async {
        tester.view.physicalSize = const Size(390, 844);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          MaterialApp(theme: theme.value, home: page.build(nav)),
        );
        await tester.pump();
        expect(tester.takeException(), isNull);
      });
    }
  }
}
