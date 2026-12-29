import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) {
  return tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
}

void main() {
  testWidgets('a pending rule shows the chip', (tester) async {
    await _pump(
      tester,
      const RuleCard(
        tag: 'Enforced',
        title: 'Evening Prayers',
        details: [],
        enabled: true,
        pending: true,
      ),
    );

    expect(find.text('Pending'), findsOneWidget);
    expect(find.byIcon(Icons.hourglass_top_rounded), findsOneWidget);
  });

  testWidgets('discard change calls back', (tester) async {
    var discarded = 0;
    await _pump(
      tester,
      PendingEditBanner(
        sentence: 'Turn this rule off.',
        onDiscard: () => discarded += 1,
      ),
    );

    expect(find.text('Turn this rule off.'), findsOneWidget);
    expect(find.text('Discard Change'), findsOneWidget);
    await tester.tap(find.text('Discard Change'));
    await tester.pump();
    expect(discarded, 1);
  });

  testWidgets('a discard refusal shows inside the card', (tester) async {
    const notice = 'Discarding this change was refused. protection_on';
    await _pump(
      tester,
      PendingEditBanner(
        sentence: 'Turn this rule off.',
        notice: notice,
        onDiscard: () {},
      ),
    );

    expect(find.text(notice), findsOneWidget);
    expect(find.text('Discard Change'), findsOneWidget);
    final text = tester.widget<Text>(find.text(notice));
    expect(text.style?.color, LockinPalette.dark.danger);
  });

  testWidgets('a null notice still offers discard', (tester) async {
    await _pump(
      tester,
      PendingEditBanner(
        sentence: 'Turn this rule off.',
        notice: null,
        onDiscard: () {},
      ),
    );

    expect(find.text('Discard Change'), findsOneWidget);
    expect(find.text('protection_on'), findsNothing);
  });
}
