import 'dart:async';
import 'dart:convert';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/rules/draft_page.dart';
import 'package:lockin/rules/routes.dart';
import 'package:lockin/rules/rule_assistant_service.dart';
import 'package:lockin/rules/v2_bridge.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

const _appId = 'com.example.reader';
const _storedId = 'reader-rule';
const _manualTitle = 'My unsaved reading rule';
const _heldTitle = 'Revised held rule';
const _stale = 'The draft changed. Ask again using the updated rule.';
const _caller = 'Rule editor caller';

void main() {
  testWidgets(
    'Basic chat sees live edits and only explicit Save writes the reviewed rule',
    (tester) async {
      final stored = flowFromBasicModel(_basic);
      final repo = _policyRepo([
        stored,
        Flow(id: 'another-rule', title: 'Private unrelated rule'),
      ]);
      final before = repo.bundle.toList();
      final requests = <AssistFlowRequest>[];
      final result = await _openEditor(
        tester,
        repo: repo,
        path: '/edit?id=$_storedId',
        author: (AssistFlowRequest req) async {
          requests.add(req);
          return requests.length == 1
              ? AssistFlowResponse(reply: 'Should it block or close the app?')
              : _closeApp();
        },
      );

      await tester.enterText(_basicTitle, _manualTitle);
      await _openAssistant(tester);
      await _send(tester, 'Make the rule stricter.');

      expect(find.text('Should it block or close the app?'), findsOneWidget);
      expect(_panelText('Apply to Draft'), findsNothing);
      final first = requests.single;
      final context =
          jsonDecode(first.draftContextJson) as Map<String, Object?>;
      final handles = context['handles']! as List<Object?>;
      final rule = handles.single as Map<String, Object?>;
      expect(context['mode'], 'basic');
      expect(rule['title'], _manualTitle);
      expect(rule['targets'], [
        {'kind': 'app', 'key': _appId},
      ]);
      expect(first.draftContextJson, isNot(contains('Private unrelated rule')));
      expect(first.messages.map((m) => m.text), ['Make the rule stricter.']);

      await _send(tester, 'Close it.');
      expect(requests, hasLength(2));
      expect(requests.last.messages.map((m) => (m.role, m.text)), [
        (AssistFlowRole.ASSIST_FLOW_ROLE_USER, 'Make the rule stricter.'),
        (
          AssistFlowRole.ASSIST_FLOW_ROLE_ASSISTANT,
          'Should it block or close the app?',
        ),
        (AssistFlowRole.ASSIST_FLOW_ROLE_USER, 'Close it.'),
      ]);
      expect(_panelText('Proposed Changes'), findsOneWidget);
      expect(repo.previewCalls, 0);
      _expectUnchanged(repo, before);

      await _simulateProposal(tester);
      expect(repo.previewCalls, 1);
      final replay = SimulationRequest.fromBuffer(repo.previewRequest!);
      expect(replay.replaceFlowId, _storedId);
      expect(replay.candidateFlow.title, _manualTitle);
      expect(replay.candidateFlow.respond.steps.single.block.dismiss, isTrue);
      _expectUnchanged(repo, before);

      await _closeSimulation(tester);
      await _closeAssistant(tester);
      expect(_titleText(tester), _manualTitle);
      expect(find.textContaining('Blocks Reader'), findsOneWidget);

      // Reopening retains the pending proposal; Simulate did not apply it.
      await _openAssistant(tester);
      await _applyProposal(tester);
      _expectUnchanged(repo, before);
      await _closeAssistant(tester);
      expect(_titleText(tester), _manualTitle);
      expect(find.textContaining('Closes Reader'), findsOneWidget);

      await tester.tap(find.text('Save Rule'));
      await _settle(tester);
      expect(find.text(_caller), findsOneWidget);
      expect(await result.popped, isNull);
      expect(repo.flowApplies, 1);
      final after = PolicyBundle.fromBuffer(repo.bundle);
      final written = after.flows.singleWhere((f) => f.id == _storedId);
      expect(written.title, _manualTitle);
      expect(written.enabled, isTrue);
      expect(written.respond.steps.single.block.dismiss, isTrue);
      expect(
        after.flows.singleWhere((f) => f.id == 'another-rule').title,
        'Private unrelated rule',
      );
    },
  );

  testWidgets('a new assistant rule is unsaved until Save and stays off', (
    tester,
  ) async {
    final repo = _policyRepo([]);
    final before = repo.bundle.toList();
    final result = await _openEditor(
      tester,
      repo: repo,
      path: '/edit',
      author: (AssistFlowRequest req) async => AssistFlowResponse(
        reply: 'I can block Reader.',
        edits: [
          AssistFlowEdit(handle: 'rule', title: 'Reading break'),
          AssistFlowEdit(
            handle: 'rule',
            addTarget: AssistFlowTarget(
              kind: AssistFlowTargetKind.ASSIST_FLOW_TARGET_KIND_APP,
              key: _appId,
            ),
          ),
        ],
      ),
    );

    await _openAssistant(tester);
    await _send(tester, 'Block Reader.');
    _expectUnchanged(repo, before);
    await _applyProposal(tester);
    _expectUnchanged(repo, before);
    await _closeAssistant(tester);
    expect(_titleText(tester), 'Reading break');
    final saveBeforeEnabling = find.text(
      'Save this rule before turning it on.',
    );
    expect(saveBeforeEnabling, findsOneWidget);
    final enableSwitch = tester.widget<LockinSwitch>(
      find.descendant(
        of: find.ancestor(of: saveBeforeEnabling, matching: find.byType(Row)),
        matching: find.byType(LockinSwitch),
      ),
    );
    expect(enableSwitch.value, isFalse);
    expect(enableSwitch.onChanged, isNull);

    await tester.tap(find.text('Save Rule'));
    await _settle(tester);
    expect(find.text(_caller), findsOneWidget);
    expect(await result.popped, isNull);
    expect(repo.flowApplies, 1);
    final written = PolicyBundle.fromBuffer(repo.bundle).flows.single;
    expect(written.title, 'Reading break');
    expect(written.enabled, isFalse);
    expect(written.selects.single.key, _appId);
  });

  for (final whilePending in [true, false]) {
    testWidgets('desktop rejects a proposal after a manual edit '
        '${whilePending ? 'during the request' : 'before Apply'}', (
      tester,
    ) async {
      final response = Completer<AssistFlowResponse>();
      final repo = _policyRepo([flowFromBasicModel(_basic)]);
      final before = repo.bundle.toList();
      await _openEditor(
        tester,
        repo: repo,
        path: '/edit?id=$_storedId',
        size: const Size(1280, 900),
        author: (AssistFlowRequest req) => response.future,
      );

      await _openAssistant(tester);
      await _send(tester, 'Rename the rule.');
      final rename = AssistFlowResponse(
        reply: 'I have a new name.',
        edits: [AssistFlowEdit(handle: 'rule', title: 'Assistant title')],
      );
      if (!whilePending) {
        response.complete(rename);
        await _settle(tester);
        expect(_panelText('Apply to Draft'), findsOneWidget);
      }

      // The desktop panel coexists with the live editor.
      await tester.enterText(_basicTitle.hitTestable(), _manualTitle);
      await tester.pump();
      if (whilePending) {
        response.complete(rename);
        await _settle(tester);
      } else {
        await _applyProposal(tester);
      }

      expect(_panelText(_stale), findsOneWidget);
      expect(_panelText('Apply to Draft'), findsNothing);
      expect(_titleText(tester), _manualTitle);
      expect(repo.previewCalls, 0);
      _expectUnchanged(repo, before);
    });
  }

  testWidgets('held assistant Simulate and Done do not write policy', (
    tester,
  ) async {
    final held = flowFromBasicModel(_basic.copyWith(id: 'held'));
    final repo = _policyRepo([flowFromBasicModel(_basic)]);
    final before = repo.bundle.toList();
    final result = await _openEditor(
      tester,
      repo: repo,
      path: '/edit?hold=1',
      extra: AuthorHeld.flow(held),
      author: (AssistFlowRequest req) async => AssistFlowResponse(
        reply: 'Here is a clearer name.',
        edits: [AssistFlowEdit(handle: 'rule', title: _heldTitle)],
      ),
    );

    await _openAssistant(tester);
    await _send(tester, 'Rename this draft.');
    await _simulateProposal(tester);
    expect(repo.previewCalls, 1);
    final replay = SimulationRequest.fromBuffer(repo.previewRequest!);
    expect(replay.replaceFlowId, isEmpty);
    expect(replay.candidateFlow.id, held.id);
    expect(replay.candidateFlow.title, _heldTitle);
    expect(replay.candidateFlow.enabled, isTrue);
    expect(repo.previewBundle, orderedEquals(before));
    _expectUnchanged(repo, before);

    await _closeSimulation(tester);
    await _applyProposal(tester);
    _expectUnchanged(repo, before);
    await _closeAssistant(tester);
    await tester.tap(find.text('Done'));
    await _settle(tester);

    expect(find.text(_caller), findsOneWidget);
    final returned = await result.popped;
    expect(returned, isNotNull);
    expect(returned!.id, held.id);
    expect(returned.title, _heldTitle);
    expect(returned.enabled, isFalse);
    expect(returned.selects.single.key, _appId);
    _expectUnchanged(repo, before);
  });

  testWidgets('Advanced applies an edit that leaves the node count unchanged', (
    tester,
  ) async {
    final graph = RuleFlowGraph.fromBasicModel(_basic);
    final block = graph.nodes.singleWhere(
      (n) => n.kind == FlowNodeKind.blockScreen,
    );
    final repo = _policyRepo([]);
    final before = repo.bundle.toList();
    final result = await _openEditor(
      tester,
      repo: repo,
      path: '/edit?mode=flow&hold=1',
      extra: graph,
      author: (AssistFlowRequest req) async => AssistFlowResponse(
        reply: 'I can rename the flow and close the app.',
        edits: [
          AssistFlowEdit(handle: 'rule', title: 'A renamed flow'),
          AssistFlowEdit(
            handle: block.id,
            action: AssistFlowAction.ASSIST_FLOW_ACTION_CLOSE,
          ),
        ],
      ),
    );

    expect(find.text(graph.title), findsOneWidget);
    expect(find.text('Punish · Block'), findsOneWidget);
    await _openAssistant(tester);
    await _send(tester, 'Rename this flow and close Reader.');
    await _applyProposal(tester);
    await _closeAssistant(tester);
    expect(find.text('A renamed flow'), findsOneWidget);
    expect(find.text(graph.title), findsNothing);
    expect(find.text('Punish · Close'), findsOneWidget);
    expect(find.text('Punish · Block'), findsNothing);
    _expectUnchanged(repo, before);

    await tester.tap(find.text('Done'));
    await _settle(tester);
    expect(find.text(_caller), findsOneWidget);
    final returned = (await result.popped)!;
    final returnedGraph = flowGraphFromProto(returned);
    expect(returned.title, 'A renamed flow');
    expect(returned.respond.steps.single.block.dismiss, isTrue);
    expect(returnedGraph.nodes.map((n) => n.id), graph.nodes.map((n) => n.id));
    expect(returnedGraph.edges, graph.edges);
    expect(returnedGraph.nodeById(block.id)?.kind, FlowNodeKind.closeApp);
    _expectUnchanged(repo, before);
  });

  testWidgets(
    'Advanced sends currentDsl and Edit Code opens proposedDsl in Code view',
    (tester) async {
      final graph = RuleFlowGraph.fromBasicModel(_basic);
      final repo = _policyRepo([]);
      final requests = <AssistFlowRequest>[];
      await _openEditor(
        tester,
        repo: repo,
        path: '/edit?mode=flow&hold=1',
        extra: graph,
        size: const Size(1280, 800),
        author: (AssistFlowRequest req) async {
          requests.add(req);
          return AssistFlowResponse(
            reply: 'Switched to Close App for 30 minutes.',
            proposedDsl:
                '''
flow "Reader Strict" {
  detect apps [app "$_appId" as "Reader"]
  then {
    close detected for 30m
  }
}
''',
          );
        },
      );

      await _openAssistant(tester);
      await _send(tester, 'Close Reader for 30m.');
      expect(requests.single.currentDsl, contains(_appId));

      // Toggle DSL preview inside assistant panel.
      await tester.tap(find.byKey(const Key('assistant-toggle-dsl')));
      await tester.pump();
      expect(find.textContaining('close detected for 30m'), findsOneWidget);

      // Click Edit Code -> applies proposal and lands directly in Code editor.
      final editCode = find.byKey(const Key('assistant-edit-code'));
      await tester.ensureVisible(editCode);
      await tester.pumpAndSettle();
      await tester.tap(editCode);
      await _settle(tester);
      expect(find.byKey(const Key('flow-code-textfield')), findsOneWidget);
      expect(find.text('Flow DSL · Synced'), findsOneWidget);
    },
  );
}

const _basic = BasicRuleModel(
  id: _storedId,
  title: 'Reader limits',
  targets: [BasicTargetItem(id: _appId, label: 'Reader')],
  whenKind: BasicWhenKind.always,
);

FakePolicyRepo _policyRepo(List<Flow> stored) {
  final now = DateTime.now();
  return FakePolicyRepo()
    ..bundle = PolicyBundle(flows: stored).writeToBuffer()
    ..activity = ActivityLog(
      samples: [
        UsageSample(
          appId: _appId,
          startUnixMs: Int64(
            DateTime(now.year, now.month, now.day, 12).millisecondsSinceEpoch,
          ),
          foregroundMs: Int64(60000),
          opens: 1,
        ),
      ],
    ).writeToBuffer();
}

AssistFlowResponse _closeApp() => AssistFlowResponse(
  reply: 'I can close Reader when the rule fires.',
  edits: [
    AssistFlowEdit(
      handle: 'rule',
      action: AssistFlowAction.ASSIST_FLOW_ACTION_CLOSE,
    ),
  ],
);

Future<({Future<Flow?> popped})> _openEditor(
  WidgetTester tester, {
  required FakePolicyRepo repo,
  required String path,
  required RuleAssistantCall author,
  Object? extra,
  Size size = const Size(390, 844),
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.resetDevicePixelRatio);
  addTearDown(tester.view.resetPhysicalSize);
  final rules = rulesRoutes.single as GoRoute;
  final router = GoRouter(
    routes: [
      GoRoute(
        path: '/',
        builder: (_, _) => const Scaffold(body: Text(_caller)),
        routes: [
          rules.routes.whereType<GoRoute>().singleWhere(
            (r) => r.path == 'edit',
          ),
        ],
      ),
    ],
  );
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        policyRepoProvider.overrideWithValue(repo),
        commitmentRepoProvider.overrideWithValue(FakeCommitmentRepo()),
        deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
        ruleAssistantServiceProvider.overrideWithValue(author),
      ],
      child: MaterialApp.router(
        theme: LockinTheme.dark(),
        routerConfig: router,
      ),
    ),
  );
  final popped = router.push<Flow>(path, extra: extra);
  await _settle(tester);
  return (popped: popped);
}

final _panel = find.byType(RuleAssistantPanel);
final _basicTitle = find
    .descendant(
      of: find.byType(BasicRuleEditorScreen),
      matching: find.byType(EditableText),
    )
    .first;

String _titleText(WidgetTester tester) =>
    tester.widget<EditableText>(_basicTitle).controller.text;

Finder _panelText(String label) =>
    find.descendant(of: _panel, matching: find.text(label));

Future<void> _openAssistant(WidgetTester tester) async {
  await tester.tap(find.byTooltip('Ask AI'));
  await _settle(tester);
  expect(_panel, findsOneWidget);
}

Future<void> _send(WidgetTester tester, String message) async {
  await tester.enterText(
    find.descendant(of: _panel, matching: find.byType(EditableText)),
    message,
  );
  await tester.pump();
  await tester.tap(_panelText('Send'));
  await tester.pump();
  await tester.pump();
}

Future<void> _applyProposal(WidgetTester tester) async {
  final button = _panelText('Apply to Draft');
  await tester.ensureVisible(button);
  await tester.tap(button);
  await _settle(tester);
}

Future<void> _simulateProposal(WidgetTester tester) async {
  final button = _panelText('Simulate');
  await tester.ensureVisible(button);
  await tester.tap(button);
  await _settle(tester);
  expect(find.byType(SimulateImpactSheet), findsOneWidget);
}

Future<void> _closeSimulation(WidgetTester tester) async {
  await tester.tap(
    find.descendant(
      of: find.byType(SimulateImpactSheet),
      matching: find.byIcon(Icons.close_rounded),
    ),
  );
  await _settle(tester);
}

Future<void> _closeAssistant(WidgetTester tester) async {
  await tester.tap(find.byTooltip('Close Rule Assistant'));
  await _settle(tester);
  expect(_panel, findsNothing);
}

Future<void> _settle(WidgetTester tester) async {
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
  await tester.pump();
}

void _expectUnchanged(FakePolicyRepo repo, List<int> before) {
  expect(repo.flowApplies, 0);
  expect(repo.bundle, orderedEquals(before));
}
