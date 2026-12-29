import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets(
    'RulesHomeScreen hides refresh button when no other device is paired',
    (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: RulesHomeScreen(onExtensions: () {}),
        ),
      );
      expect(find.byTooltip('Extensions'), findsOneWidget);
      expect(find.byTooltip('Sync state & rules'), findsNothing);
      expect(find.byIcon(Icons.refresh_rounded), findsNothing);
    },
  );

  testWidgets(
    'RulesHomeScreen shows refresh button next to Extensions when paired and spins while syncing',
    (tester) async {
      var syncTapped = 0;
      await tester.pumpWidget(
        MaterialApp(
          home: RulesHomeScreen(
            onExtensions: () {},
            onSync: () => syncTapped += 1,
          ),
        ),
      );
      final syncBtn = find.byTooltip('Sync state & rules');
      final extBtn = find.byTooltip('Extensions');
      expect(syncBtn, findsOneWidget);
      expect(extBtn, findsOneWidget);
      // Sync button sits immediately to the left of Extensions.
      expect(
        tester.getTopLeft(syncBtn).dx,
        lessThan(tester.getTopLeft(extBtn).dx),
      );

      await tester.tap(syncBtn);
      await tester.pump();
      expect(syncTapped, 1);

      // While syncing, button shows progress indicator and ignores double taps.
      await tester.pumpWidget(
        MaterialApp(
          home: RulesHomeScreen(
            onExtensions: () {},
            onSync: () => syncTapped += 1,
            syncing: true,
          ),
        ),
      );
      expect(find.byType(CircularProgressIndicator), findsOneWidget);
      await tester.tap(syncBtn);
      await tester.pump();
      expect(syncTapped, 1);
    },
  );
}
