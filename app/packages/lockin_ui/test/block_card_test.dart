import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('shows what was blocked, why, and when it ends', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.light(),
        home: const Scaffold(
          body: BlockCard(
            title: 'Instagram is blocked',
            explanation: 'Focus block until the assignment is in.',
            until: '17:00',
          ),
        ),
      ),
    );

    expect(find.text('Instagram is blocked'), findsOneWidget);
    expect(
      find.text('Focus block until the assignment is in.'),
      findsOneWidget,
    );
    expect(find.text('Ends 17:00'), findsOneWidget);
  });
}
