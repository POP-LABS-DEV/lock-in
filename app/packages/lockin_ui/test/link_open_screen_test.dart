import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('open reports the chosen browser and private switch', (
    tester,
  ) async {
    LinkBrowserOption? opened;
    var private = false;
    await tester.pumpWidget(
      MaterialApp(
        home: LinkOpenScreen(
          url: 'https://youtube.com/watch?v=1',
          browsers: const [
            LinkBrowserOption(
              appId: 'org.mozilla.firefox',
              name: 'Firefox',
              privateFromOtherApps: true,
            ),
            LinkBrowserOption(
              appId: 'com.android.chrome',
              name: 'Chrome',
              privateFromOtherApps: false,
              privateNote: 'Chrome ignores private requests.',
            ),
          ],
          onOpen: (browser, isPrivate) {
            opened = browser;
            private = isPrivate;
          },
        ),
      ),
    );

    await tester.tap(find.byType(Switch));
    await tester.pump();
    await tester.tap(find.text('Open'));
    await tester.pump();

    expect(opened?.appId, 'org.mozilla.firefox');
    expect(private, isTrue);

    await tester.tap(find.text('Chrome'));
    await tester.pump();
    expect(find.text('Chrome ignores private requests.'), findsOneWidget);

    await tester.tap(find.text('Open'));
    await tester.pump();
    expect(opened?.appId, 'com.android.chrome');
    expect(private, isFalse);
  });
}
