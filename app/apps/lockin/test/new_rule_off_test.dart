import 'dart:async';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/rules/routes.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

void main() {
  testWidgets('new Basic rule starts turned off and saves disabled', (
    tester,
  ) async {
    final repo = FakePolicyRepo()..bundle = PolicyBundle().writeToBuffer();
    await _openEditor(
      tester,
      repo: repo,
      path: '/edit?mode=basic',
      extra: const BasicRuleModel(
        title: 'Gym Focus',
        enabled: true,
        targets: [
          BasicTargetItem(id: 'com.instagram.android', label: 'Instagram'),
        ],
        whenKind: BasicWhenKind.always,
      ),
    );

    expect(find.text('This rule is off until you turn it on.'), findsOneWidget);

    await tester.tap(find.text('Save Rule'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));

    final saved = PolicyBundle.fromBuffer(repo.bundle).flows.single;
    expect(saved.title, 'Gym Focus');
    expect(saved.enabled, isFalse);
  });

  testWidgets('new scratch Basic rule starts turned off', (tester) async {
    final repo = FakePolicyRepo()..bundle = PolicyBundle().writeToBuffer();
    await _openEditor(tester, repo: repo, path: '/edit?mode=basic');

    expect(find.text('This rule is off until you turn it on.'), findsOneWidget);
    final sw = tester.widget<LockinSwitch>(find.byType(LockinSwitch).first);
    expect(sw.value, isFalse);
  });

  testWidgets('new Flow rule starts turned off and saves disabled', (
    tester,
  ) async {
    final repo = FakePolicyRepo()..bundle = PolicyBundle().writeToBuffer();
    await _openEditor(
      tester,
      repo: repo,
      path: '/edit?mode=flow',
      extra: const RuleFlowGraph(
        title: 'Evening Guard',
        enabled: true,
        nodes: [
          FlowNode(
            id: 'd1',
            category: FlowNodeCategory.detect,
            kind: FlowNodeKind.appOrSite,
            title: 'Instagram',
            summary: 'Instagram',
            targets: ['Instagram'],
            params: {
              'targetIds': ['com.instagram.android'],
            },
          ),
          FlowNode(
            id: 'p1',
            category: FlowNodeCategory.punish,
            kind: FlowNodeKind.blockScreen,
            title: 'Block Apps',
            summary: 'Detected items · 1h',
            matchDetectedTargets: true,
            duration: PunishmentDuration.minutes(60),
          ),
        ],
        edges: [FlowEdge(fromId: 'd1', toId: 'p1')],
      ),
    );

    await tester.tap(find.text('Save'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));

    final saved = PolicyBundle.fromBuffer(repo.bundle).flows.single;
    expect(saved.title, 'Evening Guard');
    expect(saved.enabled, isFalse);
  });

  testWidgets('editing an existing enabled rule preserves enabled = true', (
    tester,
  ) async {
    final existing = Flow(
      id: 'existing-1',
      title: 'Existing Rule',
      enabled: true,
      selects: [
        SelectorRef(
          extensionId: 'lockin.builtin.apps',
          kind: 'app',
          key: 'com.instagram.android',
          label: 'Instagram',
        ),
      ],
      respond: ResponseLadder(
        steps: [ResponseStep(fromAttempt: 1, block: BlockAction())],
      ),
    );
    final repo = FakePolicyRepo()
      ..bundle = PolicyBundle(flows: [existing]).writeToBuffer();
    await _openEditor(tester, repo: repo, path: '/edit?id=existing-1');

    expect(find.text('This rule is on.'), findsOneWidget);
  });
}

Future<void> _openEditor(
  WidgetTester tester, {
  required FakePolicyRepo repo,
  required String path,
  Object? extra,
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = const Size(430, 900);
  addTearDown(tester.view.resetDevicePixelRatio);
  addTearDown(tester.view.resetPhysicalSize);
  final rules = rulesRoutes.single as GoRoute;
  final router = GoRouter(
    routes: [
      GoRoute(
        path: '/',
        builder: (_, _) => const Scaffold(body: Text('Home')),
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
      ],
      child: MaterialApp.router(
        theme: LockinTheme.dark(),
        routerConfig: router,
      ),
    ),
  );
  unawaited(router.push<Flow>(path, extra: extra));
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 300));
  await tester.pump();
}
