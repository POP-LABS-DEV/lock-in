import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('the Firefox install steps show while the extension is missing', (
    tester,
  ) async {
    await _pump(tester, missing: true);

    expect(find.text('Install the Lock-In extension'), findsOneWidget);
    expect(
      find.text('2. Back in Settings, tap "Install extension from file".'),
      findsOneWidget,
    );
    expect(find.text('Check again'), findsNothing);
    expect(find.text('Request status update'), findsNothing);
  });

  testWidgets('the steps leave once the extension has connected', (
    tester,
  ) async {
    await _pump(tester, missing: false);

    expect(find.text('Install the Lock-In extension'), findsNothing);
    expect(find.text('Check again'), findsNothing);
    expect(find.text('Block browsers without the extension'), findsOneWidget);
  });
}

Future<void> _pump(WidgetTester tester, {required bool missing}) async {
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
        firefoxExtensionMissing: missing,
        browsers: const [
          LinkBrowserOption(
            appId: 'org.mozilla.fenix',
            name: 'Firefox Nightly',
            privateFromOtherApps: true,
          ),
        ],
        browserAppId: '',
        roleHeld: false,
      ),
    ),
  );
  await tester.pumpAndSettle();
}
