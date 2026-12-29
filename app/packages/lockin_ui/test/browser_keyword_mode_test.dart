import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _rule = BasicRuleModel(
  title: 'Avoid spoilers',
  keywords: ['spoiler'],
  whenKind: BasicWhenKind.always,
);

void main() {
  testWidgets('Basic defaults to Strict Block and saves only the chosen mode', (
    tester,
  ) async {
    BasicRuleModel? saved;
    await tester.binding.setSurfaceSize(const Size(390, 844));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: BasicRuleEditorScreen(
          initialModel: _rule,
          onSave: (next) => saved = next,
        ),
      ),
    );
    expect(_selected(tester, 'Strict Block'), isTrue);
    await tester.tap(find.text('Smart Filter'));
    await tester.pump();
    expect(_selected(tester, 'Smart Filter'), isTrue);
    expect(find.textContaining('App blocking stays the same'), findsOneWidget);
    await tester.tap(find.text('Save Rule'));
    await tester.pump();
    expect(saved!.smartFilter, isTrue);
    expect(saved!.keywords, _rule.keywords);
    expect(saved!.keywordScanScope, 'allExceptExempt');
    await tester.tap(find.text('Strict Block'));
    await tester.pump();
    await tester.tap(find.text('Save Rule'));
    expect(saved!.smartFilter, isFalse);
  });

  testWidgets('Advanced changes only the browser response, not scan scope', (
    tester,
  ) async {
    final graph = RuleFlowGraph.fromBasicModel(
      _rule.copyWith(
        keywordScanScope: 'browsersOnly',
        keywordExemptPackages: ['example.reader'],
      ),
    );
    final original = graph.nodes.first;
    var node = original.copyWith(
      params: {...original.params, 'browserEnforcement': 'unknown'},
    );
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: Scaffold(
          body: StatefulBuilder(
            builder: (context, setState) => FlowNodeConditionEditor(
              node: node,
              metadata: const RuleEditorMetadata(),
              onChanged: (next) => setState(() => node = next),
            ),
          ),
        ),
      ),
    );
    expect(_selected(tester, 'Strict Block'), isTrue);
    expect(_selected(tester, 'Browsers only'), isTrue);
    await tester.tap(find.text('Smart Filter'));
    await tester.pump();
    expect(node.params, {
      ...original.params,
      'browserEnforcement': 'smart_filter',
    });
    await tester.enterText(find.byType(TextField), 'finale');
    await tester.tap(find.text('Add'));
    await tester.pump();
    expect(node.smartFilter, isTrue);
    await tester.tap(find.text('Strict Block'));
    await tester.pump();
    expect(node.params, {
      ...original.params,
      'keywords': ['spoiler', 'finale'],
    });
  });

  test('Basic, Advanced and code preserve the mode and per-app scope', () {
    for (final scope in ['allExceptExempt', 'browsersOnly', 'onlyListed']) {
      for (final smart in [false, true]) {
        final basic = _rule.copyWith(
          smartFilter: smart,
          keywordScanScope: scope,
          keywordScanPackages: ['example.browser'],
          keywordExemptPackages: ['example.reader'],
        );
        final graph = RuleFlowGraph.fromBasicModel(
          basic.copyWith(title: 'Edit'),
        );
        final code = formatFlowDsl(graph);
        expect(code.contains('browser: smart_filter'), smart);
        final edited = parseFlowDsl(code.replaceFirst('Edit', 'New title'))
            .graph!;
        expect(edited.canConvertToBasic(), isTrue);
        final back = edited.toBasicModel();
        expect(back.title, 'New title');
        expect(back.smartFilter, smart);
        expect(back.keywords, basic.keywords);
        expect(back.keywordScanScope, scope);
        expect(back.keywordScanPackages, basic.keywordScanPackages);
        expect(back.keywordExemptPackages, basic.keywordExemptPackages);
        final node = RuleFlowGraph.fromBasicModel(back).nodes.first;
        expect(node.params.containsKey('browserEnforcement'), smart);
      }
    }
  });

  test(
    'code keeps overlapping strict and smart lists separate and Advanced',
    () {
      const source = '''
flow "Mixed" {
  detect {
    keywords ["spoiler"] (browser: strict_block)
    keywords ["spoiler", "finale"] (scope: browsers_only, browser: smart_filter)
  }
  then { block detected for 15m }
}
''';
      final code = formatFlowDsl(parseFlowDsl(source).graph!);
      expect(code, isNot(contains('strict_block')));
      final graph = parseFlowDsl(code).graph!;
      expect(graph.canConvertToBasic(), isFalse);
      final nodes = graph.nodes.where((n) => n.kind == FlowNodeKind.keywords);
      expect(nodes.map((n) => n.smartFilter), [false, true]);
      expect(nodes.first.params.containsKey('browserEnforcement'), isFalse);
      expect(nodes.last.params['scanScope'], 'browsersOnly');
    },
  );

  test('invalid or ambiguous browser settings do not silently update code', () {
    for (final options in [
      'browser: unknown',
      'browser: strict_block, browser: smart_filter',
      'brower: smart_filter',
    ]) {
      final parsed = parseFlowDsl('''
flow "Edited" {
  detect { keywords ["spoiler"] ($options) }
  then { block detected for 15m }
}
''');
      expect(parsed.isValid, isFalse, reason: options);
      expect(parsed.graph, isNull);
    }
  });
}

bool _selected(WidgetTester tester, String label) => tester
    .widget<LockinChip>(
      find.ancestor(of: find.text(label), matching: find.byType(LockinChip)),
    )
    .selected;
