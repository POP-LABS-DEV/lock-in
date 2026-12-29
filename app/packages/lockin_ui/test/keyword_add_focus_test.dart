import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('basic keyword field stays focused after Enter and Add', (
    tester,
  ) async {
    final keywords = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: StatefulBuilder(
            builder: (context, setState) {
              return BasicTargetsCard(
                model: BasicRuleModel(keywords: keywords),
                metadata: const RuleEditorMetadata(),
                onRemoveTarget: (_) {},
                onToggleSurface: (_, _) {},
                onModelChanged: (next) => setState(() {
                  keywords
                    ..clear()
                    ..addAll(next.keywords);
                }),
              );
            },
          ),
        ),
      ),
    );

    await tester.tap(find.text('Keywords'));
    await tester.pump();

    final field = find.byType(TextField);
    await tester.enterText(field, 'casino');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();

    expect(keywords, ['casino']);
    expect(_keywordFocused(tester), isTrue);

    await tester.enterText(field, 'poker');
    await tester.tap(find.text('Add'), kind: PointerDeviceKind.mouse);
    await tester.pump();

    expect(keywords, ['casino', 'poker']);
    expect(_keywordFocused(tester), isTrue);
    expect(tester.widget<TextField>(field).controller?.text, isEmpty);
  });

  testWidgets('advanced keyword field stays focused after Enter and Add', (
    tester,
  ) async {
    var node = const FlowNode(
      id: 'k1',
      category: FlowNodeCategory.detect,
      kind: FlowNodeKind.keywords,
      title: 'Keywords',
      summary: 'No keywords yet',
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: StatefulBuilder(
            builder: (context, setState) {
              return FlowNodeConditionEditor(
                node: node,
                metadata: const RuleEditorMetadata(),
                onChanged: (next) => setState(() => node = next),
              );
            },
          ),
        ),
      ),
    );

    final field = find.byType(TextField);
    await tester.enterText(field, 'reels');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();

    expect(node.params['keywords'], ['reels']);
    expect(_keywordFocused(tester), isTrue);

    await tester.enterText(field, 'shorts');
    await tester.tap(find.text('Add'), kind: PointerDeviceKind.mouse);
    await tester.pump();

    expect(node.params['keywords'], ['reels', 'shorts']);
    expect(_keywordFocused(tester), isTrue);
  });
}

bool _keywordFocused(WidgetTester tester) {
  final node = tester.widget<TextField>(find.byType(TextField)).focusNode;
  return node?.hasFocus ?? false;
}
