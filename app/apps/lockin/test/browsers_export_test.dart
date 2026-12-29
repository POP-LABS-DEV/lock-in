import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('a bundled .xpi exports and step 3 points at Downloads', (
    tester,
  ) async {
    String? exported;
    await _pump(
      tester,
      bundled: true,
      onExport: () async {
        exported = 'Exported to Downloads/lockin-firefox.xpi';
        return exported;
      },
    );

    expect(find.text('Export .xpi to Downloads'), findsOneWidget);
    expect(find.text('3. Pick the Lock-In .xpi.'), findsOneWidget);
    expect(
      find.text('Extension file not bundled — contact developer'),
      findsNothing,
    );

    await tester.tap(find.text('Export .xpi to Downloads'));
    await tester.pumpAndSettle();

    expect(exported, 'Exported to Downloads/lockin-firefox.xpi');
    expect(find.text('3. Pick the file from Downloads.'), findsOneWidget);
    expect(find.text('3. Pick the Lock-In .xpi.'), findsNothing);
    expect(
      find.text('Exported to Downloads/lockin-firefox.xpi'),
      findsOneWidget,
    );
  });

  testWidgets('without a bundled .xpi the note replaces the button', (
    tester,
  ) async {
    await _pump(tester, bundled: false);

    expect(find.text('Export .xpi to Downloads'), findsNothing);
    expect(
      find.text('Extension file not bundled — contact developer'),
      findsOneWidget,
    );
  });
}

Future<void> _pump(
  WidgetTester tester, {
  required bool bundled,
  Future<String?> Function()? onExport,
}) async {
  await tester.binding.setSurfaceSize(const Size(800, 1600));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    MaterialApp(
      theme: LockinTheme.dark(),
      home: BrowsersLinksScreen(
        choice: BrowserChoice.chooser,
        privateMode: PrivateMode.off,
        readWebViews: false,
        requireExtension: true,
        firefoxExtensionMissing: true,
        extensionBundled: bundled,
        browsers: const [
          LinkBrowserOption(
            appId: 'org.mozilla.fenix',
            name: 'Firefox Nightly',
            privateFromOtherApps: true,
          ),
        ],
        browserAppId: '',
        roleHeld: false,
        onExport: onExport,
      ),
    ),
  );
  await tester.pumpAndSettle();
}
