import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('waiting and classify are the two states', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.light(),
        home: const Column(
          children: [
            Expanded(
              child: HeldInstallScreen(
                label: 'Slots',
                kind: HeldInstallKind.waiting,
              ),
            ),
            Expanded(
              child: HeldInstallScreen(
                label: 'Slots',
                kind: HeldInstallKind.classify,
                category: 'gambling',
              ),
            ),
          ],
        ),
      ),
    );

    expect(
      find.text('Slots stays blocked while it is looked up.'),
      findsOneWidget,
    );
    expect(
      find.text('Pass the barrier, then pick one category for Slots.'),
      findsOneWidget,
    );
    expect(find.text('Gambling'), findsOneWidget);
    expect(find.text('New app'), findsOneWidget);
    expect(find.text('Classify'), findsOneWidget);
    expect(find.text('Blocked'), findsNothing);
  });
}
