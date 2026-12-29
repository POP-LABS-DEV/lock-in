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
  testWidgets('notify stays a gray row with its reason', (tester) async {
    await _pump(
      tester,
      const RuleEditorScreen(
        draft: RuleDraft(id: 'rule-1', summary: 'One rule.'),
      ),
    );
    await tester.scrollUntilVisible(
      find.text('Notify'),
      300,
      scrollable: find.byType(Scrollable).first,
    );

    expect(find.text('Notify'), findsOneWidget);
    expect(find.text('Notify unavailable'), findsNothing);
    expect(find.text('Not built yet'), findsOneWidget);
  });

  testWidgets(
    'vision categories come from viceCategories, not a builtin table',
    (tester) async {
      await _pump(
        tester,
        const RuleEditorScreen(
          draft: RuleDraft(id: 'rule-1', screenWatch: true),
          visionPrecision: 'fp16',
          viceCategories: [
            ViceCategoryInfo(
              id: 'gambling',
              displayName: 'Catalog Gambling',
              description: 'From the session bundle',
              defaultCutoff: 0.03,
            ),
          ],
        ),
      );
      await tester.scrollUntilVisible(
        find.text('Catalog Gambling'),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('Catalog Gambling'), findsOneWidget);
      expect(find.text('Adult Content'), findsNothing);
    },
  );

  testWidgets('empty viceCategories shows Load a bundle hint for cutoffs', (
    tester,
  ) async {
    await _pump(
      tester,
      const RuleEditorScreen(
        draft: RuleDraft(id: 'rule-1', screenWatch: true),
        visionPrecision: 'fp16',
        viceCategories: [],
      ),
    );
    await tester.scrollUntilVisible(
      find.text('FALCONS'),
      300,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.pumpAndSettle();
    expect(find.text('Load a bundle to see category cutoffs'), findsWidgets);
  });

  testWidgets('ValuePicker selects the tapped value', (tester) async {
    int? selected;
    await _pump(
      tester,
      ValuePicker<int>(
        values: const [5, 10, 15, 30, 60],
        selected: 15,
        label: (value) => '$value s',
        onChanged: (value) => selected = value,
      ),
    );

    // Tap 30 s - it should be visible in the horizontal list
    await tester.tap(find.text('30 s'));
    await tester.pumpAndSettle();

    expect(selected, 30);
  });
}
