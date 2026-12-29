import 'dart:async';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/rules/routes.dart';
import 'package:lockin/rules/rule_assistant_edits.dart';
import 'package:lockin/rules/stored_save.dart';
import 'package:lockin/rules/v2_bridge.dart';
import 'package:lockin/rules/v2_bridge_gates.dart' show encodeFlowLayout;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

const _mode = 'browserEnforcement';
const _smart = 'smart_filter';

SelectorRef _list(
  List<String> words, {
  String? mode,
  KeywordScanScope scope =
      KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT,
}) {
  final ref = keywordSelectorRef(
    KeywordSelectorParams(
      keywords: words,
      scanScope: scope,
      scanPackages: ['org.example.reader'],
      exemptPackages: ['org.example.player'],
    ),
  );
  if (mode != null) ref.params[_mode] = mode;
  return ref;
}

Flow _flow(List<SelectorRef> lists) => Flow(
  id: 'kw',
  title: 'Keywords',
  enabled: true,
  selects: lists,
  respond: ResponseLadder(
    steps: [ResponseStep(fromAttempt: 1, block: BlockAction(dismiss: true))],
  ),
);

List<FlowNode> _nodes(RuleFlowGraph graph) =>
    graph.nodes.where((n) => n.kind == FlowNodeKind.keywords).toList();

Future<FakePolicyRepo> _openEditor(WidgetTester tester, Flow flow) async {
  final repo = FakePolicyRepo()
    ..bundle = PolicyBundle(flows: [flow]).writeToBuffer();
  final root = rulesRoutes.single as GoRoute;
  final router = GoRouter(
    routes: [
      GoRoute(
        path: '/',
        builder: (_, _) => const Scaffold(),
        routes: [
          root.routes.whereType<GoRoute>().singleWhere((r) => r.path == 'edit'),
        ],
      ),
    ],
  );
  addTearDown(router.dispose);
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(390, 844);
  addTearDown(tester.view.resetDevicePixelRatio);
  addTearDown(tester.view.resetPhysicalSize);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        policyRepoProvider.overrideWithValue(repo),
        commitmentRepoProvider.overrideWithValue(FakeCommitmentRepo()),
        deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
      ],
      child: MaterialApp.router(
        theme: LockinTheme.dark(),
        routerConfig: router,
      ),
    ),
  );
  unawaited(router.push<void>('/edit?id=${flow.id}'));
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
  await tester.pump();
  return repo;
}

void main() {
  testWidgets('Basic opts in only when Save Rule writes the choice', (
    tester,
  ) async {
    final repo = await _openEditor(
      tester,
      _flow([
        _list(['one']),
      ]),
    );
    expect(find.byType(BasicRuleEditorScreen), findsOneWidget);
    final choice = find.text('Smart Filter');
    await tester.ensureVisible(choice);
    await tester.pump();
    await tester.tap(choice);
    await tester.pump();
    expect(repo.flowApplies, 0);
    await tester.tap(find.text('Save Rule'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(repo.flowApplies, 1);
    final saved = PolicyBundle.fromBuffer(repo.bundle).flows.single;
    expect(saved.selects.single, _list(['one'], mode: _smart));
  });

  testWidgets('mixed rules open and save in Advanced with Basic disabled', (
    tester,
  ) async {
    final base = _flow([
      _list(['one']),
      _list(['two'], mode: _smart),
    ]);
    final repo = await _openEditor(tester, base);
    expect(find.byType(AdvancedFlowEditorScreen), findsOneWidget);
    await tester.tap(find.byKey(const Key('v2-mode-basic')));
    await tester.pump();
    expect(find.byType(BasicRuleEditorScreen), findsNothing);
    await tester.tap(find.text('Save'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(repo.flowApplies, 1);
    final saved = PolicyBundle.fromBuffer(repo.bundle).flows.single;
    expect(saved.selects, base.selects);
  });

  test('Basic only writes Smart Filter on explicit opt-in', () {
    for (final mode in [null, 'future', 'SMART_FILTER']) {
      final base = _flow([
        _list(['one'], mode: mode),
      ]);
      final basic = basicModelFromFlow(base);
      expect(basic.smartFilter, isFalse);
      final strict = flowFromBasicModel(basic, base: base);
      expect(strict.selects.single.params.containsKey(_mode), isFalse);
      final smart = flowFromBasicModel(
        basic.copyWith(smartFilter: true, keywords: ['one', 'two']),
        base: base,
      );
      expect(smart.selects.single, _list(['one', 'two'], mode: _smart));
      final reopened = basicModelFromFlow(smart);
      expect(reopened.smartFilter, isTrue);
      final tightened = flowFromBasicModel(
        reopened.copyWith(smartFilter: false),
        base: smart,
      );
      expect(tightened.selects.single, _list(['one', 'two']));
    }
  });

  test(
    'Basic, Advanced and Code retain separate scan and browser settings',
    () {
      for (final scope in [
        KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT,
        KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
        KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY,
      ]) {
        final ref = _list(['one', 'two'], mode: _smart, scope: scope);
        final base = _flow([ref]);
        final basic = basicModelFromFlow(base);
        final graph = flowGraphForBasicEdit(basic, flowGraphFromProto(base));
        expect(_nodes(graph).single.smartFilter, isTrue);
        expect(graph.canConvertToBasic(), isTrue);
        expect(flowFromBasicModel(graph.toBasicModel()).selects.single, ref);
        final code = formatFlowDsl(graph);
        final parsed = parseFlowDsl(code, preserveId: base.id);
        expect(parsed.isValid, isTrue, reason: code);
        final saved = flowFromGraph(parsed.graph!, base: base);
        expect(saved.selects.single, ref);
        expect(saved.flowLayoutJson, isNot(contains(_mode)));
        expect(flowFromGraph(flowGraphFromProto(saved)).selects.single, ref);
        saved.clearFlowLayoutJson();
        expect(flowFromGraph(flowGraphFromProto(saved)).selects.single, ref);
      }
    },
  );

  test('mixed selectors cannot collapse into Basic or a stale single list', () {
    final strict = _list(['shared', 'strict']);
    final smart = _list(['shared', 'smart'], mode: _smart);
    final base = _flow([smart, strict]);
    expect(isAdvancedFlow(base), isTrue);
    expect(() => basicModelFromFlow(base), throwsUnsupportedError);
    final stale = encodeFlowLayout(flowGraphFromProto(_flow([smart])));
    for (final layout in ['', stale]) {
      base.flowLayoutJson = layout;
      final graph = flowGraphFromProto(base);
      expect(graph.canConvertToBasic(), isFalse);
      expect(_nodes(graph).map((node) => node.smartFilter), [true, false]);
      final saved = flowFromGraph(graph, base: base);
      expect(saved.selects, [smart, strict]);
      final reopened = flowGraphFromProto(saved);
      expect(flowFromGraph(reopened).selects, [smart, strict]);
      final code = formatFlowDsl(reopened);
      final parsed = parseFlowDsl(code, preserveId: base.id);
      expect(parsed.isValid, isTrue, reason: code);
      expect(flowFromGraph(parsed.graph!).selects, [smart, strict]);
    }
  });

  test(
    'assistant proposals show an opt-in and preserve mixed lists on rename',
    () {
      final strict = _list(['one']);
      final smart = _list(['one'], mode: _smart);
      final original = _flow([strict]);
      final change = buildAssistantDslProposal(
        currentGraph: flowGraphFromProto(original),
        proposedDsl: formatFlowDsl(flowGraphFromProto(_flow([smart]))),
        base: original,
      );
      expect(change.changes, contains(contains('Smart Filter')));
      expect(change.flow.selects.single, smart);
      expect(original.selects.single, strict);

      final mixed = _flow([strict, smart]);
      final rename = buildAssistantProposal(
        base: mixed,
        edits: [AssistFlowEdit(handle: 'rule', title: 'New title')],
      );
      expect(rename.flow.title, 'New title');
      expect(rename.flow.selects, [strict, smart]);
    },
  );

  test('a held or cancelled Smart Filter layout is never authoritative', () {
    final current = _list(['one', 'two']);
    final proposed = _list(
      ['one'],
      mode: _smart,
      scope: KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
    );
    final layout = encodeFlowLayout(flowGraphFromProto(_flow([proposed])));
    final pending = _flow([current])..flowLayoutJson = layout;
    final reopened = flowGraphFromProto(pending);
    expect(_nodes(reopened).single.smartFilter, isFalse);
    expect(_nodes(reopened).single.summary, contains('two'));
    expect(flowFromGraph(reopened, base: pending).selects.single, current);

    // Approval updates the selector, even if the saved layout says strict.
    final approved = _flow([proposed])
      ..flowLayoutJson = encodeFlowLayout(reopened);
    final after = flowGraphFromProto(approved);
    expect(_nodes(after).single.smartFilter, isTrue);
    expect(flowFromGraph(after).selects.single, proposed);

    final removed = _flow([])..flowLayoutJson = layout;
    expect(_nodes(flowGraphFromProto(removed)), isEmpty);
  });

  test(
    'key-only legacy selectors stay strict, including after a code edit',
    () {
      final legacy = _flow([
        SelectorRef(
          extensionId: keywordExtensionId,
          kind: keywordSelectorKind,
          key: 'one',
        ),
      ]);
      final model = basicModelFromFlow(legacy);
      expect(model.keywords, ['one']);
      expect(model.smartFilter, isFalse);
      final graph = flowGraphFromProto(legacy);
      final parsed = parseFlowDsl(formatFlowDsl(graph), preserveId: legacy.id);
      final params = flowFromGraph(parsed.graph!).selects.single.params;
      expect(params['keywords'], 'one');
      expect(params.containsKey(_mode), isFalse);
    },
  );

  test('legacy stored edits keep the response or refuse lossy merging', () {
    final base = _flow([
      _list(['one'], mode: _smart),
    ]);
    const edited = RuleDraft(id: 'kw', keywords: ['one', 'two']);
    final updated = flowFromStored(base, edited);
    expect(updated.selects.single.params[_mode], _smart);
    base.selects.add(_list(['strict']));
    expect(() => flowFromStored(base, edited), throwsUnsupportedError);
  });
}
