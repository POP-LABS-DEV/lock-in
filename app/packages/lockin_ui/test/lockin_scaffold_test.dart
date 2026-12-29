import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets(
    'LockinScaffold with footer keeps TextField focus when keyboard opens',
    (tester) async {
      final controller = TextEditingController();
      final focusNode = FocusNode();
      addTearDown(controller.dispose);
      addTearDown(focusNode.dispose);

      Widget buildApp(double keyboardInset) {
        return MaterialApp(
          theme: LockinTheme.light(),
          home: MediaQuery(
            data: MediaQueryData(
              size: const Size(412, 915),
              viewInsets: EdgeInsets.only(bottom: keyboardInset),
            ),
            child: LockinScaffold(
              title: 'New profile',
              footer: LockinButton(label: 'Save', onPressed: () {}),
              body: ListView(
                children: [
                  TextField(controller: controller, focusNode: focusNode),
                ],
              ),
            ),
          ),
        );
      }

      await tester.pumpWidget(buildApp(0));
      await tester.tap(find.byType(TextField));
      await tester.pump();
      expect(focusNode.hasFocus, isTrue);

      // Simulate the soft keyboard appearing (footer hides, body gets bottom padding).
      await tester.pumpWidget(buildApp(320));
      await tester.pump();
      expect(focusNode.hasFocus, isTrue);

      await tester.enterText(find.byType(TextField), 'Work');
      expect(controller.text, 'Work');
      expect(focusNode.hasFocus, isTrue);

      // Simulate the soft keyboard closing.
      await tester.pumpWidget(buildApp(0));
      await tester.pump();
      expect(focusNode.hasFocus, isTrue);
      expect(controller.text, 'Work');
    },
  );
}
