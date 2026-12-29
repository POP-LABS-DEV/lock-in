import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) {
  return tester.pumpWidget(
    MaterialApp(
      theme: LockinTheme.dark(),
      home: Scaffold(body: child),
    ),
  );
}

void main() {
  testWidgets('app picker filters by name and package, then toggles', (
    tester,
  ) async {
    PickedApp? toggled;
    await _pump(
      tester,
      AppPicker(
        apps: const [
          PickedApp(packageName: 'com.instagram.android', label: 'Instagram'),
          PickedApp(packageName: 'com.android.chrome', label: 'Chrome'),
        ],
        selected: const {'com.android.chrome'},
        onToggle: (app) => toggled = app,
      ),
    );

    expect(find.text('Instagram'), findsOneWidget);
    expect(find.byIcon(Icons.check_rounded), findsOneWidget);

    await tester.enterText(find.byType(TextField), 'com.android.chrome');
    await tester.pump();

    expect(find.text('Instagram'), findsNothing);
    expect(find.text('Chrome'), findsOneWidget);

    await tester.tap(find.text('Chrome'));
    await tester.pump();
    expect(toggled?.packageName, 'com.android.chrome');

    await tester.enterText(find.byType(TextField), 'zzzz');
    await tester.pump();
    expect(find.text('No app matches that.'), findsOneWidget);
  });

  testWidgets('app picker trailing is the split label', (tester) async {
    await _pump(
      tester,
      AppPicker(
        apps: const [
          PickedApp(packageName: 'com.android.chrome', label: 'Chrome'),
        ],
        trailing: (app) => Text('Through ${app.packageName}'),
      ),
    );

    expect(find.text('Through com.android.chrome'), findsOneWidget);
    expect(find.byIcon(Icons.check_rounded), findsNothing);
  });

  testWidgets('six digit field groups the code and keeps digits', (
    tester,
  ) async {
    final digits = TextEditingController();
    await _pump(tester, SixDigitCodeField(controller: digits));

    await tester.enterText(find.byType(TextField), '48a29137');
    await tester.pump();

    expect(digits.text, '482913');
    final shown = tester.widget<EditableText>(find.byType(EditableText));
    expect(shown.controller.text, '482 913');
  });

  testWidgets('account mark opens and a partner initial stays a mark', (
    tester,
  ) async {
    var taps = 0;
    await _pump(
      tester,
      LockinScaffold(
        title: 'Rules',
        tab: LockinTab.rules,
        onAvatar: () => taps++,
        body: const SizedBox.shrink(),
      ),
    );
    expect(find.byTooltip('Account'), findsOneWidget);
    await tester.tap(find.byTooltip('Account'));
    expect(taps, 1);

    await _pump(
      tester,
      const LockinScaffold(
        title: 'Buddy',
        tab: LockinTab.buddy,
        avatarLabel: 'A',
        body: SizedBox.shrink(),
      ),
    );
    expect(find.byTooltip('Account'), findsNothing);
    expect(find.text('A'), findsOneWidget);
  });
}
