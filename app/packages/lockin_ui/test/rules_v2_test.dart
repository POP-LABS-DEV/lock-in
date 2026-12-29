import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  group('RuleFlowGraph & BasicRuleModel', () {
    test('upgrades BasicRuleModel into a valid flow graph and round-trips', () {
      const basic = BasicRuleModel(
        id: 'ig-limit',
        title: 'Instagram Limit',
        targets: [
          BasicTargetItem(
            id: 'com.instagram.android',
            label: 'Instagram',
            selectedSurfaces: ['Reels'],
          ),
        ],
        whenKind: BasicWhenKind.limit,
        limitMinutes: 25,
        action: BasicActionKind.blockScreen,
        duration: PunishmentDuration.minutes(60),
        disableNotifications: true,
      );

      final flow = RuleFlowGraph.fromBasicModel(basic);
      expect(flow.nodes.length, 2);
      expect(flow.edges.length, 1);
      expect(flow.canConvertToBasic(), isTrue);

      final roundTripped = flow.toBasicModel();
      expect(roundTripped.title, 'Instagram Limit');
      expect(roundTripped.whenKind, BasicWhenKind.limit);
      expect(roundTripped.limitMinutes, 25);
      expect(roundTripped.targets.single.label, 'Instagram');
      expect(roundTripped.duration, const PunishmentDuration.minutes(60));
      expect(roundTripped.disableNotifications, isTrue);
    });

    test('Every App names the apps that stay open', () {
      const basic = BasicRuleModel(
        everythingMode: true,
        action: BasicActionKind.suspendApp,
        startMinute: 23 * 60,
        endMinute: 23 * 60 + 20,
        targets: [
          BasicTargetItem(
            id: 'com.chrisalexanderpop.lychnikon',
            label: 'Lychnikon',
          ),
        ],
      );

      expect(
        basic.plainEnglishSummary,
        'Suspends Every app except Lychnikon during 11:00 pm – 11:20 pm.',
      );
    });

    testWidgets('Every App row says the listed app stays open', (tester) async {
      const model = BasicRuleModel(
        everythingMode: true,
        targets: [
          BasicTargetItem(
            id: 'com.chrisalexanderpop.lychnikon',
            label: 'Lychnikon',
          ),
        ],
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: Scaffold(
            body: BasicTargetsCard(
              model: model,
              metadata: const RuleEditorMetadata(),
              onRemoveTarget: (_) {},
              onToggleSurface: (_, _) {},
              onModelChanged: (_) {},
            ),
          ),
        ),
      );

      expect(
        find.text(
          'Except Lychnikon. Lock-In and system Settings stay reachable',
        ),
        findsOneWidget,
      );
      expect(find.text('Stays open'), findsOneWidget);
    });

    testWidgets('a site list is named Adult', (tester) async {
      const model = BasicRuleModel(
        whenKind: BasicWhenKind.always,
        targets: [
          BasicTargetItem(
            id: 'porn',
            label: 'Block site list',
            kind: 'list',
            extensionId: 'lock-in.extension.list.porn',
          ),
        ],
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: Scaffold(
            body: BasicTargetsCard(
              model: model,
              metadata: const RuleEditorMetadata(),
              onRemoveTarget: (_) {},
              onToggleSurface: (_, _) {},
              onModelChanged: (_) {},
            ),
          ),
        ),
      );

      expect(find.text('Adult'), findsOneWidget);
      expect(find.text('Site list'), findsOneWidget);
      expect(find.text('EXCEPT'), findsNothing);
    });

    test('a goal keeps its counted apps, window, and budget', () {
      const basic = BasicRuleModel(
        id: 'anki-goal',
        title: 'Anki Before YouTube',
        targets: [
          BasicTargetItem(id: 'com.google.android.youtube', label: 'YouTube'),
        ],
        whenKind: BasicWhenKind.goal,
        limitMinutes: 30,
        quotaWindow: 'rolling',
        rollingMinutes: 90,
        countedTargets: [BasicTargetItem(id: 'com.ichi2.anki', label: 'Anki')],
      );

      expect(
        basic.plainEnglishSummary,
        contains('until 30 min in Anki in a 90m rolling window'),
      );
      expect(
        goalCountNotice(
          counted: basic.countedTargets,
          blocked: basic.targets,
          everythingMode: false,
        ),
        isNull,
      );
      expect(
        goalCountNotice(
          counted: const [
            BasicTargetItem(id: 'com.google.android.youtube', label: 'YouTube'),
          ],
          blocked: basic.targets,
          everythingMode: false,
        ),
        contains('YouTube is in both lists'),
      );

      final roundTripped = RuleFlowGraph.fromBasicModel(basic).toBasicModel();
      expect(roundTripped.whenKind, BasicWhenKind.goal);
      expect(roundTripped.quotaWindow, 'rolling');
      expect(roundTripped.rollingMinutes, 90);
      expect(roundTripped.countedTargets.single.label, 'Anki');
      expect(roundTripped.targets.single.label, 'YouTube');
    });

    test(
      'multi-punishment or cross-target flow reports cannot convert to Basic',
      () {
        const flow = RuleFlowGraph(
          id: 'driving-guard',
          title: 'Driving Guard',
          nodes: [
            FlowNode(
              id: 'd1',
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.drivingSpeed,
              title: 'Driving Speed',
              summary: 'Over limit +10',
            ),
            FlowNode(
              id: 'p1',
              category: FlowNodeCategory.punish,
              kind: FlowNodeKind.blockScreen,
              title: 'Block Social',
              summary: 'Instagram · 2h',
              targets: ['Instagram'],
              duration: PunishmentDuration.minutes(120),
            ),
          ],
          edges: [FlowEdge(fromId: 'd1', toId: 'p1')],
        );

        expect(flow.canConvertToBasic(), isFalse);
        expect(flow.plainEnglishSummary(), 'Driving Speed → Block Social (2h)');
      },
    );

    test('a disconnected condition cannot become active through Basic', () {
      final flow = RuleFlowGraph.fromBasicModel(
        const BasicRuleModel(
          title: 'Evening Prayers',
          whenKind: BasicWhenKind.window,
          targets: [
            BasicTargetItem(id: 'example.com', label: 'Site', kind: 'host'),
          ],
        ),
      );
      expect(flow.canConvertToBasic(), isTrue);
      expect(flow.toBasicModel().targets.single.kind, 'host');
      final detached = flow.copyWith(
        edges: [
          FlowEdge(fromId: flow.nodes.first.id, toId: flow.nodes.last.id),
        ],
      );
      expect(detached.canConvertToBasic(), isFalse);
    });

    test('targets with the same label can still be different selectors', () {
      const target = BasicTargetItem(
        id: 'example.com',
        label: 'Example',
        kind: 'host',
      );
      final flow = RuleFlowGraph.fromBasicModel(
        const BasicRuleModel(targets: [target]),
      );
      final detect = flow.nodes.first;
      final punish = flow.nodes.last;
      final matching = flow.replaceNode(
        punish.copyWith(
          matchDetectedTargets: false,
          params: targetMetaParams([target]),
        ),
      );
      expect(matching.canConvertToBasic(), isTrue);
      expect(
        matching
            .replaceNode(
              detect.copyWith(
                params: targetMetaParams([
                  const BasicTargetItem(id: 'example.app', label: 'Example'),
                ]),
              ),
            )
            .canConvertToBasic(),
        isFalse,
      );
    });

    test(
      'a single Advanced schedule uses the actual saved window in Basic',
      () {
        final flow = RuleFlowGraph.fromBasicModel(
          const BasicRuleModel(
            whenKind: BasicWhenKind.window,
            targets: [BasicTargetItem(id: 'com.discord', label: 'Discord')],
          ),
        );
        final schedule = flow.nodes.singleWhere(
          (node) => node.kind == FlowNodeKind.schedule,
        );
        final updated = flow.replaceNode(
          schedule.copyWith(
            params: {
              'windows': [
                {
                  'startMinute': 1200,
                  'endMinute': 360,
                  'days': [3],
                },
              ],
            },
          ),
        );
        expect(updated.canConvertToBasic(), isTrue);
        final basic = updated.toBasicModel();
        expect(basic.startMinute, 1200);
        expect(basic.endMinute, 360);
        expect(basic.days, {3});
      },
    );

    test(
      'pure condition-driven Ring Alarm in Basic marks targets optional',
      () {
        const alarmRule = BasicRuleModel(
          title: 'Wake-Up Routine',
          whenKind: BasicWhenKind.window,
          windowSummary: '7:00 am',
          action: BasicActionKind.ringAlarm,
          alarmClearRule: 'Morning prayers done',
        );

        expect(alarmRule.targetsOptional, isTrue);
        expect(
          alarmRule.plainEnglishSummary,
          contains('Rings alarm during 7:00 am until morning prayers done.'),
        );
      },
    );

    test('a basic schedule with no apps can return from Advanced', () {
      const basic = BasicRuleModel(title: 'Night');
      final flow = RuleFlowGraph.fromBasicModel(basic);
      expect(flow.nodes.map((node) => node.kind).toList(), [
        FlowNodeKind.schedule,
        FlowNodeKind.blockScreen,
      ]);
      expect(flow.canConvertToBasic(), isTrue);

      final back = flow.toBasicModel();
      expect(back.whenKind, BasicWhenKind.window);
      expect(back.targets, isEmpty);
      expect(back.action, BasicActionKind.blockScreen);
      expect(back.startMinute, 21 * 60);
      expect(back.endMinute, 7 * 60);
      expect(back.duration, const PunishmentDuration.minutes(15));
    });

    test('screen check, keywords, and Every App still return to Basic', () {
      const basic = BasicRuleModel(
        title: 'Checked',
        everythingMode: true,
        screenWatch: true,
        keywords: ['spoiler'],
        whenKind: BasicWhenKind.always,
        targets: [BasicTargetItem(id: 'com.discord', label: 'Discord')],
      );
      final flow = RuleFlowGraph.fromBasicModel(basic);
      expect(flow.canConvertToBasic(), isTrue);

      final back = flow.toBasicModel();
      expect(back.everythingMode, isTrue);
      expect(back.screenWatch, isTrue);
      expect(back.keywords, ['spoiler']);
      expect(back.whenKind, BasicWhenKind.always);
      expect(back.targets.single.label, 'Discord');
    });

    test('a limit with no apps yet can return to Basic', () {
      const basic = BasicRuleModel(
        whenKind: BasicWhenKind.limit,
        limitMinutes: 20,
      );
      final flow = RuleFlowGraph.fromBasicModel(basic);
      expect(flow.canConvertToBasic(), isTrue);
      final back = flow.toBasicModel();
      expect(back.whenKind, BasicWhenKind.limit);
      expect(back.limitMinutes, 20);
      expect(back.targets, isEmpty);
    });

    test('a punishment that matches detected apps needs a detect block', () {
      const flow = RuleFlowGraph(
        nodes: [
          FlowNode(
            id: 'p1',
            category: FlowNodeCategory.punish,
            kind: FlowNodeKind.blockScreen,
            title: 'Block Apps',
            summary: 'Discord',
            matchDetectedTargets: true,
            targets: ['Discord'],
            params: {
              'targetIds': ['com.discord'],
            },
          ),
        ],
      );
      expect(flow.canConvertToBasic(), isFalse);
    });

    test(
      'a site list names itself Adult and a host exception stays Advanced',
      () {
        const basic = BasicRuleModel(
          title: 'Site Blocks',
          whenKind: BasicWhenKind.always,
          targets: [
            BasicTargetItem(
              id: 'porn',
              label: 'Block site list',
              kind: 'list',
              extensionId: 'lock-in.extension.list.porn',
            ),
          ],
        );
        expect(basic.plainEnglishSummary, contains('Adult'));
        expect(basic.plainEnglishSummary, isNot(contains('except')));
        expect(
          normalizeExceptionHost('https://www.thp.ca/MYCHART/Authentication'),
          'thp.ca',
        );

        final flow = RuleFlowGraph.fromBasicModel(basic);
        expect(flow.exceptions, isEmpty);
        expect(flow.canConvertToBasic(), isTrue);
        expect(
          flow
              .copyWith(
                exceptions: const [
                  BasicTargetItem(id: 'thp.ca', label: 'thp.ca', kind: 'host'),
                ],
              )
              .canConvertToBasic(),
          isFalse,
        );
      },
    );

    test('cross-device copies of one app deduplicate in plain English summary and flow node title', () {
      const basic = BasicRuleModel(
        whenKind: BasicWhenKind.limit,
        limitMinutes: 90,
        action: BasicActionKind.closeApp,
        targets: [
          BasicTargetItem(id: 'com.discord', label: 'Discord', kind: 'app'),
          BasicTargetItem(id: 'discord', label: 'Discord', kind: 'app'),
        ],
      );
      expect(basic.plainEnglishSummary, 'Closes Discord after 90 min a day.');
      final flow = RuleFlowGraph.fromBasicModel(basic);
      expect(flow.nodes.first.title, 'Discord');
      expect(flow.nodes.first.params['targetIds'], ['com.discord', 'discord']);
      final roundTripped = flow.toBasicModel();
      expect(roundTripped.targets.map((t) => t.id), ['com.discord', 'discord']);
    });
  });

  group('Extension filtering', () {
    test('hides templates and blocks for uninstalled extensions', () {
      const templates = [
        RuleTemplate(
          id: 'core',
          title: 'Core Rule',
          subtitle: 'Always shown',
          mode: RuleTemplateMode.basic,
          icon: Icons.shield_outlined,
        ),
        RuleTemplate(
          id: 'driving',
          title: 'Driving Guard',
          subtitle: 'Only when driving installed',
          mode: RuleTemplateMode.flow,
          icon: Icons.directions_car_outlined,
          extensionId: 'lock-in.extension.driving',
        ),
      ];
      final onlyCore = filterTemplatesForExtensions(templates, const {});
      expect(onlyCore.map((t) => t.id), ['core']);

      final withDriving = filterTemplatesForExtensions(templates, const {
        'lock-in.extension.driving',
      });
      expect(withDriving.map((t) => t.id), ['core', 'driving']);
    });
  });

  group('FlowLayoutEngine', () {
    test(
      'lays out branching graph top-to-bottom without overlapping nodes',
      () {
        const graph = RuleFlowGraph(
          nodes: [
            FlowNode(
              id: 'd1',
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.drivingSpeed,
              title: 'Driving',
              summary: '> 120 km/h',
            ),
            FlowNode(
              id: 'd2',
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.usageQuota,
              title: 'YouTube',
              summary: '> 30m',
            ),
            FlowNode(
              id: 'l1',
              category: FlowNodeCategory.logic,
              kind: FlowNodeKind.logicAny,
              title: 'ANY (OR)',
              summary: '',
            ),
            FlowNode(
              id: 'p1',
              category: FlowNodeCategory.punish,
              kind: FlowNodeKind.blockScreen,
              title: 'Block Social',
              summary: '2h',
            ),
            FlowNode(
              id: 'p2',
              category: FlowNodeCategory.punish,
              kind: FlowNodeKind.ringAlarm,
              title: 'Ring Alarm',
              summary: 'Protected',
            ),
          ],
          edges: [
            FlowEdge(fromId: 'd1', toId: 'l1'),
            FlowEdge(fromId: 'd2', toId: 'l1'),
            FlowEdge(fromId: 'l1', toId: 'p1'),
            FlowEdge(fromId: 'l1', toId: 'p2'),
          ],
        );

        final layout = FlowLayoutEngine.compute(graph, viewportWidth: 390);
        final rects = layout.nodeRects.values.toList();
        expect(rects.length, 5);
        for (var i = 0; i < rects.length; i++) {
          for (var j = i + 1; j < rects.length; j++) {
            expect(rects[i].overlaps(rects[j]), isFalse);
          }
        }
        expect(
          layout.nodeRects['d1']!.top,
          lessThan(layout.nodeRects['l1']!.top),
        );
        expect(
          layout.nodeRects['l1']!.top,
          lessThan(layout.nodeRects['p1']!.top),
        );
      },
    );
  });

  group('Widget interactions', () {
    for (final (label, size, saveLabel) in [
      ('phone', const Size(390, 844), 'Save'),
      ('desktop', const Size(1280, 800), 'Save Rule'),
    ]) {
      testWidgets('$label can reset a flow-wide model threshold', (
        tester,
      ) async {
        await tester.binding.setSurfaceSize(size);
        addTearDown(() => tester.binding.setSurfaceSize(null));
        const node = FlowNode(
          id: 'vision',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.screenVision,
          title: 'Adult Screen Check',
          summary: 'Adult content and gambling',
          params: {
            'categories': ['adult', 'gambling'],
            'falconsLine': 0.62,
            'fiveClassLine': 0.82,
          },
        );
        RuleFlowGraph? saved;
        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: AdvancedFlowEditorScreen(
              initialGraph: RuleFlowGraph(
                title: 'Screen Check',
                nodes: [
                  node,
                  node.copyWith(id: 'vision-2'),
                  const FlowNode(
                    id: 'block',
                    category: FlowNodeCategory.punish,
                    kind: FlowNodeKind.blockScreen,
                    title: 'Block',
                    summary: 'Block detected app',
                    matchDetectedTargets: true,
                  ),
                ],
                edges: const [
                  FlowEdge(fromId: 'vision', toId: 'block'),
                  FlowEdge(fromId: 'vision-2', toId: 'block'),
                ],
              ),
              initialSelectedNodeId: 'vision',
              initiallyShowInspector: true,
              metadata: const RuleEditorMetadata(
                viceCategories: [
                  ViceCategoryInfo(
                    id: 'adult',
                    displayName: 'Adult content',
                    description: '',
                    defaultCutoff: 0.53,
                    isAdult: true,
                  ),
                  ViceCategoryInfo(
                    id: 'gambling',
                    displayName: 'Gambling',
                    description: '',
                    defaultCutoff: 0.02,
                  ),
                ],
              ),
              onSave: (value) => saved = value,
            ),
          ),
        );
        await tester.pump();
        final reset = find.byKey(const ValueKey('vision-default-adult'));
        await tester.ensureVisible(reset);
        expect(find.text('Marqo NSFW'), findsOneWidget);
        expect(find.text('Freepik High'), findsOneWidget);
        await tester.tap(reset);
        await tester.pump();
        expect(find.text('Default · 53%'), findsOneWidget);
        expect(reset, findsNothing);

        final adult = find.text('Adult content');
        await tester.ensureVisible(adult);
        await tester.tap(adult);
        await tester.pump();
        expect(find.text('Marqo NSFW'), findsNothing);
        if (label == 'phone') await _tap(tester, 'inspector-close');
        await tester.tap(find.text(saveLabel));
        expect(saved, isNotNull);
        for (final id in ['vision', 'vision-2']) {
          expect(saved?.nodeById(id)?.params['falconsLine'], isNull);
          expect(saved?.nodeById(id)?.params['fiveClassLine'], 0.82);
        }
      });
    }

    for (final (label, size) in [
      ('phone', const Size(390, 844)),
      ('desktop', const Size(1280, 800)),
    ]) {
      testWidgets('$label disables Basic for an OR flow', (tester) async {
        await tester.binding.setSurfaceSize(size);
        addTearDown(() => tester.binding.setSurfaceSize(null));
        final simple = RuleFlowGraph.fromBasicModel(
          const BasicRuleModel(
            title: 'Evening Prayers',
            targets: [BasicTargetItem(id: 'com.discord', label: 'Discord')],
            whenKind: BasicWhenKind.window,
          ),
        );
        final graph = simple.insertNodeOnEdge(
          simple.edges.last,
          const FlowNode(
            id: 'alternate',
            category: FlowNodeCategory.logic,
            kind: FlowNodeKind.logicAny,
            title: 'Any',
            summary: 'Either branch may trigger',
          ),
        );
        RuleFlowGraph? converted;
        Widget editor(RuleFlowGraph input) => MaterialApp(
          home: AdvancedFlowEditorScreen(
            key: ValueKey(input.nodes.length),
            initialGraph: input,
            onSwitchToBasic: (value) => converted = value,
          ),
        );

        await tester.pumpWidget(editor(graph));
        await _tap(tester, 'v2-mode-basic');
        expect(converted, isNull);
        expect(find.byKey(const Key('flow-node-alternate')), findsOneWidget);

        await tester.pumpWidget(editor(simple));
        await _tap(tester, 'v2-mode-basic');
        expect(converted, same(simple));
      });
    }

    testWidgets('Basic stays tappable for a schedule with no apps yet', (
      tester,
    ) async {
      final graph = RuleFlowGraph.fromBasicModel(const BasicRuleModel());
      RuleFlowGraph? converted;
      await tester.pumpWidget(
        MaterialApp(
          home: AdvancedFlowEditorScreen(
            initialGraph: graph,
            onSwitchToBasic: (value) => converted = value,
          ),
        ),
      );
      await _tap(tester, 'v2-mode-basic');
      expect(converted, same(graph));
    });

    testWidgets('Advanced Flow label stays whole beside the header actions', (
      tester,
    ) async {
      await tester.binding.setSurfaceSize(const Size(1280, 800));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      await tester.pumpWidget(
        MediaQuery(
          data: const MediaQueryData(textScaler: TextScaler.linear(1.25)),
          child: MaterialApp(
            home: AdvancedFlowEditorScreen(
              initialGraph: const RuleFlowGraph(title: 'Lock-In'),
              onAskAi: (_) {},
              onSimulate: (_) {},
              onSave: (_) {},
              onSwitchToBasic: (_) {},
            ),
          ),
        ),
      );
      await tester.pump();

      final flowLabel = tester.renderObject<RenderParagraph>(find.text('Flow'));
      final codeLabel = tester.renderObject<RenderParagraph>(find.text('Code'));
      expect(flowLabel.didExceedMaxLines, isFalse);
      expect(codeLabel.didExceedMaxLines, isFalse);
      expect(tester.takeException(), isNull);
    });

    testWidgets(
      'mobile selection stays on canvas; Edit opens the block inspector',
      (tester) async {
        await tester.binding.setSurfaceSize(const Size(390, 844));
        addTearDown(() => tester.binding.setSurfaceSize(null));

        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: const AdvancedFlowEditorScreen(
              initialGraph: RuleFlowGraph(
                title: 'Test Flow',
                nodes: [
                  FlowNode(
                    id: 'd1',
                    category: FlowNodeCategory.detect,
                    kind: FlowNodeKind.drivingSpeed,
                    title: 'Driving Speed',
                    summary: 'Over limit',
                  ),
                  FlowNode(
                    id: 'p1',
                    category: FlowNodeCategory.punish,
                    kind: FlowNodeKind.blockScreen,
                    title: 'Block Social',
                    summary: 'Instagram · 2h',
                    targets: ['Instagram'],
                  ),
                ],
                edges: [FlowEdge(fromId: 'd1', toId: 'p1')],
              ),
            ),
          ),
        );

        expect(find.byType(BlockInspectorSheet), findsNothing);
        await tester.tap(find.byKey(const Key('flow-node-p1')));
        await tester.pump();
        expect(find.byType(BlockInspectorSheet), findsNothing);
        await tester.tap(find.byKey(const Key('flow-edit-block')));
        await tester.pump();

        expect(find.byType(BlockInspectorSheet), findsOneWidget);
        expect(find.text('Match Detected Targets'), findsOneWidget);
        expect(find.text('Instagram'), findsOneWidget);

        await tester.tap(find.byKey(const Key('inspector-match-detected')));
        await tester.pump();
        expect(find.text('Instagram'), findsNothing);

        await tester.tap(find.byKey(const Key('inspector-close')));
        await tester.pump();
        expect(find.byType(BlockInspectorSheet), findsNothing);
      },
    );

    for (final (label, size, saveLabel) in [
      ('phone', const Size(390, 844), 'Save'),
      ('desktop', const Size(1280, 800), 'Save Rule'),
    ]) {
      testWidgets('$label connects only after a valid destination tap', (
        tester,
      ) async {
        RuleFlowGraph? saved;
        await _pumpConnectionEditor(tester, size, (graph) => saved = graph);

        await _tap(tester, 'flow-node-d1');
        await _tap(tester, 'flow-node-c1');
        expect(find.byType(BlockInspectorSheet), findsNothing);
        await _tap(tester, 'flow-connect');
        expect(find.text('Choose where to connect Schedule'), findsOneWidget);
        expect(find.byKey(const Key('flow-kind-trigger')), findsOneWidget);

        await _tap(tester, 'flow-node-d1'); // Cycle.
        await _tap(tester, 'flow-node-c1'); // Self-link.
        await _tap(tester, 'flow-node-p1'); // Duplicate trigger.
        expect(find.byKey(const Key('flow-cancel-connect')), findsOneWidget);
        await tester.tap(find.text(saveLabel));
        expect(saved!.edges, _connectionGraph.edges);

        await _tap(tester, 'flow-cancel-connect');
        expect(find.byKey(const Key('flow-cancel-connect')), findsNothing);
        await tester.tap(find.text(saveLabel));
        expect(saved!.edges, _connectionGraph.edges);

        await _tap(tester, 'flow-connect');
        final viewer = tester.widget<InteractiveViewer>(
          find.byType(InteractiveViewer),
        );
        final transform = viewer.transformationController!;
        await tester.tap(find.byTooltip('Zoom out'));
        await tester.pump();
        expect(transform.value.getMaxScaleOnAxis(), lessThan(1));
        final beforePan = transform.value.clone();
        await tester.dragFrom(
          tester.getTopLeft(find.byType(InteractiveViewer)) +
              const Offset(45, 50),
          const Offset(12, -38),
        );
        await tester.pump(const Duration(milliseconds: 300));
        expect(transform.value, isNot(beforePan));

        await _tap(tester, 'flow-node-p2');
        expect(find.byKey(const Key('flow-cancel-connect')), findsNothing);
        await tester.tap(find.text(saveLabel));
        expect(saved!.edges, [..._connectionGraph.edges, _addedTrigger]);

        await _tap(tester, 'flow-node-p2');
        expect(find.text('Notify'), findsWidgets);
        expect(find.byType(BlockInspectorSheet), findsNothing);
      });
    }

    testWidgets('Clear pick and removal leave the same-pair Trigger intact', (
      tester,
    ) async {
      RuleFlowGraph? saved;
      await _pumpConnectionEditor(
        tester,
        const Size(1280, 800),
        (graph) => saved = graph,
      );
      await _tap(tester, 'flow-node-c1');
      await _tap(tester, 'flow-connect');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(find.byKey(const Key('flow-cancel-connect')), findsNothing);

      await _tap(tester, 'flow-connect');
      await _tap(tester, 'flow-kind-clear');
      expect(find.text('Ends the action early'), findsOneWidget);
      await _tap(tester, 'flow-node-c1');
      expect(find.byKey(const Key('flow-cancel-connect')), findsOneWidget);
      await _tap(tester, 'flow-node-p1');
      await tester.tap(find.text('Save Rule'));
      expect(saved!.edges, [..._connectionGraph.edges, _clearEdge]);

      final clearChip = find.byKey(const ValueKey(_clearEdge));
      await tester.ensureVisible(clearChip);
      await tester.tap(clearChip);
      await tester.pump();
      await tester.tap(find.text('Save Rule'));
      expect(saved!.edges, _connectionGraph.edges);
    });

    testWidgets('inserting on a narrow desktop preserves its Clear link', (
      tester,
    ) async {
      RuleFlowGraph? saved;
      final paired = _connectionGraph.addEdge(
        'c1',
        'p1',
        kind: FlowEdgeKind.clear,
      );
      await _pumpConnectionEditor(
        tester,
        const Size(900, 800),
        (graph) => saved = graph,
        initialGraph: paired,
        availableBlocks: const [
          FlowBlockOption(
            kind: FlowNodeKind.schedule,
            category: FlowNodeCategory.condition,
            title: 'Extra Schedule',
            subtitle: 'A new condition',
            defaultSummary: 'Weekdays',
            icon: Icons.schedule_rounded,
          ),
        ],
      );
      final trigger = _connectionGraph.edges.last;
      final port = find.byKey(ValueKey(('insert', trigger)));
      expect(port.hitTestable(), findsOneWidget);
      expect(find.byKey(const ValueKey(('insert', _clearEdge))), findsNothing);
      await tester.tap(port);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 350));
      await tester.tap(find.text('Extra Schedule'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 350));
      await tester.tap(find.text('Save Rule'));
      final inserted = saved!.nodes.singleWhere(
        (n) => n.title == 'Extra Schedule',
      );
      expect(saved!.edges, [
        _connectionGraph.edges.first,
        _clearEdge,
        FlowEdge(fromId: 'c1', toId: inserted.id),
        FlowEdge(fromId: inserted.id, toId: 'p1'),
      ]);
    });

    test('paired links use separate lanes and only Trigger can be split', () {
      final trigger = _connectionGraph.edges.last;
      final paired = _connectionGraph.addEdge(
        'c1',
        'p1',
        kind: FlowEdgeKind.clear,
      );
      final layout = FlowLayoutEngine.compute(paired, viewportWidth: 390);
      final wires = layout.edges.where((e) => e.edge.fromId == 'c1').toList();
      expect(wires.length, 2);
      expect(wires.first.start.dx, isNot(wires.last.start.dx));
      expect(wires.first.end.dx, isNot(wires.last.end.dx));
      expect(
        layout.insertPorts.every((p) => p.edge.kind == FlowEdgeKind.trigger),
        isTrue,
      );
      expect(layout.insertPorts.where((p) => p.edge == trigger), hasLength(1));

      final node = paired.nodeById('c1')!.copyWith(id: 'inserted');
      expect(paired.insertNodeOnEdge(_clearEdge, node), same(paired));
      expect(paired.insertNodeOnEdge(trigger, node).edges, [
        _connectionGraph.edges.first,
        _clearEdge,
        const FlowEdge(fromId: 'c1', toId: 'inserted'),
        const FlowEdge(fromId: 'inserted', toId: 'p1'),
      ]);
      expect(paired.removeEdge(trigger).removeNode('c1').edges, isEmpty);
    });

    test(
      'typed eligibility rejects invalid endpoints and exact duplicates',
      () {
        final graph = _connectionGraph;
        expect(graph.canAddEdge('missing', 'c1'), isFalse);
        expect(graph.canAddEdge('c1', 'missing'), isFalse);
        expect(graph.canAddEdge('c1', 'd1'), isFalse);
        expect(graph.canAddEdge('p1', 'p2'), isFalse);
        expect(graph.canAddEdge('d1', 'p1', kind: FlowEdgeKind.clear), isFalse);
        expect(graph.canAddEdge('c1', 'd1', kind: FlowEdgeKind.clear), isFalse);
        expect(graph.canAddEdge('c1', 'p1', kind: FlowEdgeKind.clear), isTrue);
        final clearFirst = graph
            .removeEdge(graph.edges.last)
            .addEdge('c1', 'p1', kind: FlowEdgeKind.clear);
        expect(
          clearFirst.addEdge('c1', 'p1', kind: FlowEdgeKind.clear),
          same(clearFirst),
        );
        expect(clearFirst.canAddEdge('c1', 'p1'), isTrue);
        expect(clearFirst.wouldCreateCycle('p1', 'd1'), isTrue);
      },
    );

    testWidgets(
      'SimulateImpactSheet displays projected total, delta, and diff charts',
      (tester) async {
        await tester.binding.setSurfaceSize(const Size(390, 844));
        addTearDown(() => tester.binding.setSurfaceSize(null));
        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: SimulateImpactSheet(
              onClose: () {},
              onApply: () {},
              data: const SimulateImpactData(
                ruleTitle: 'Night Social',
                actualTotalMs: 600 * 60000,
                projectedTotalMs: 360 * 60000,
                newDailyAvgMs: 51 * 60000,
                blocksTriggered: 12,
                alarmsRung: 2,
                dailyBars: [
                  DailyDiffBarDatum(
                    label: 'Mon',
                    actualMs: 90 * 60000,
                    projectedMs: 50 * 60000,
                    triggers: 2,
                  ),
                  DailyDiffBarDatum(
                    label: 'Tue',
                    actualMs: 110 * 60000,
                    projectedMs: 60 * 60000,
                    triggers: 3,
                  ),
                ],
                hourlyPoints: [
                  HourlyDiffDatum(
                    hour: 0,
                    actualMinutes: 5,
                    projectedMinutes: 1,
                  ),
                  HourlyDiffDatum(
                    hour: 21,
                    actualMinutes: 40,
                    projectedMinutes: 4,
                  ),
                ],
              ),
            ),
          ),
        );

        expect(find.text('Simulate Impact'), findsOneWidget);
        expect(find.byType(DailyDiffBarChart), findsOneWidget);
        expect(find.byType(HourlyDiffRhythmChart), findsOneWidget);
        expect(find.text('Save & Apply Rule'), findsOneWidget);
      },
    );

    test(
      'RuleFlowGraph DAG helpers prevent cycles and wire parallel branches',
      () {
        const g = RuleFlowGraph(
          nodes: [
            FlowNode(
              id: 'd1',
              category: FlowNodeCategory.detect,
              kind: FlowNodeKind.appOrSite,
              title: 'Discord',
              summary: 'Discord',
            ),
            FlowNode(
              id: 'c1',
              category: FlowNodeCategory.condition,
              kind: FlowNodeKind.schedule,
              title: 'Schedule',
              summary: '8pm–6am',
            ),
            FlowNode(
              id: 'p1',
              category: FlowNodeCategory.punish,
              kind: FlowNodeKind.closeApp,
              title: 'Close',
              summary: 'Detected',
            ),
          ],
          edges: [
            FlowEdge(fromId: 'd1', toId: 'c1'),
            FlowEdge(fromId: 'c1', toId: 'p1'),
          ],
        );

        expect(g.wouldCreateCycle('p1', 'd1'), isTrue);
        expect(g.wouldCreateCycle('d1', 'p1'), isFalse);
        expect(g.addEdge('p1', 'd1').edges.length, 2);

        final branched = g.addParallelBranch(
          const FlowNode(
            id: 'c2',
            category: FlowNodeCategory.condition,
            kind: FlowNodeKind.lychnikon,
            title: 'Missed Penalty',
            summary: '1d',
          ),
          siblingId: 'c1',
        );
        expect(branched.nodes.length, 4);
        expect(
          branched.edges.any((e) => e.fromId == 'd1' && e.toId == 'c2'),
          isTrue,
        );
        expect(
          branched.edges.any((e) => e.fromId == 'c2' && e.toId == 'p1'),
          isTrue,
        );
      },
    );

    testWidgets(
      'LychnikonSection switches between Incomplete, Missed penalty, and Both',
      (tester) async {
        LychnikonMatchMode selected = LychnikonMatchMode.incompleteOnly;
        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: Scaffold(
              body: StatefulBuilder(
                builder: (context, setState) => SingleChildScrollView(
                  child: LychnikonSection(
                    routines: const {'evening'},
                    penaltyEnabled:
                        selected != LychnikonMatchMode.incompleteOnly,
                    penaltyDays: 1,
                    failClosed: false,
                    onRoutinesChanged: (_) {},
                    onPenaltyEnabledChanged: (_) {},
                    onPenaltyDaysChanged: (_) {},
                    onFailClosedChanged: (_) {},
                    matchMode: selected,
                    onMatchModeChanged: (m) => setState(() => selected = m),
                  ),
                ),
              ),
            ),
          ),
        );

        expect(find.text('Missed penalty'), findsOneWidget);
        await tester.tap(find.text('Missed penalty'));
        await tester.pump();
        expect(selected, LychnikonMatchMode.missedOnly);
        expect(find.text('Penalty days'), findsOneWidget);

        await tester.tap(find.text('Both'));
        await tester.pump();
        expect(selected, LychnikonMatchMode.both);
      },
    );

    testWidgets(
      'PunishmentDurationPicker exposes Days mode when allowDays is true',
      (tester) async {
        PunishmentDuration current = const PunishmentDuration.minutes(30);
        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: Scaffold(
              body: StatefulBuilder(
                builder: (context, setState) => PunishmentDurationPicker(
                  duration: current,
                  allowDays: true,
                  onChanged: (d) => setState(() => current = d),
                ),
              ),
            ),
          ),
        );

        expect(find.text('Days'), findsOneWidget);
        await tester.tap(find.text('Days'));
        await tester.pump();
        expect(current.kind, PunishmentDurationKind.days);
        expect(current.value, 1);
      },
    );

    testWidgets(
      'FlowSettingsSheet edits flow title, DNS block, and missing-input policy',
      (tester) async {
        RuleFlowGraph saved = const RuleFlowGraph(title: 'Evening Prayers');
        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: Scaffold(
              body: FlowSettingsSheet(
                graph: saved,
                metadata: const RuleEditorMetadata(),
                onChanged: (g) => saved = g,
              ),
            ),
          ),
        );

        expect(find.text('Flow Settings'), findsOneWidget);
        await tester.scrollUntilVisible(
          find.text('Hold affected'),
          150,
          scrollable: find.byType(Scrollable).first,
        );
        await tester.tap(find.text('Hold affected'));
        await tester.pump();
        expect(saved.missingInputPolicy, 'hold');
      },
    );

    testWidgets(
      'narrow desktop hides inspector until a block is selected and closes cleanly',
      (tester) async {
        await tester.binding.setSurfaceSize(const Size(920, 800));
        addTearDown(() => tester.binding.setSurfaceSize(null));

        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: AdvancedFlowEditorScreen(
              initialGraph: _connectionGraph,
              onBack: () {},
              onSave: (_) {},
              onSwitchToBasic: (_) {},
            ),
          ),
        );
        await tester.pump();

        expect(find.text('Select a block to inspect it.'), findsNothing);
        expect(find.byKey(const Key('desktop-inspector-close')), findsNothing);

        await _tap(tester, 'flow-node-p1');
        expect(
          find.byKey(const Key('desktop-inspector-close')),
          findsOneWidget,
        );
        expect(find.text('Punishment Block'), findsOneWidget);

        await _tap(tester, 'desktop-inspector-close');
        expect(find.byKey(const Key('desktop-inspector-close')), findsNothing);
      },
    );

    testWidgets(
      'wide desktop Flow, Code, and Split modes stay synced with live edits',
      (tester) async {
        await tester.binding.setSurfaceSize(const Size(1280, 800));
        addTearDown(() => tester.binding.setSurfaceSize(null));
        RuleFlowGraph? saved;

        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: AdvancedFlowEditorScreen(
              initialGraph: _connectionGraph,
              onBack: () {},
              onSave: (g) => saved = g,
              onSwitchToBasic: (_) {},
            ),
          ),
        );
        await tester.pump();

        // Switch to Code mode.
        await _tap(tester, 'v2-mode-code');
        expect(find.byKey(const Key('flow-code-textfield')), findsOneWidget);
        expect(find.text('Flow DSL · Synced'), findsOneWidget);

        // Toggle Split view on wide desktop (shows both canvas & code).
        await _tap(tester, 'v2-mode-split');
        expect(find.byKey(const Key('flow-code-textfield')), findsOneWidget);
        expect(find.byType(InteractiveViewer), findsOneWidget);

        // Edit Flow DSL live in Split view and save.
        await tester.enterText(
          find.byKey(const Key('flow-code-textfield')),
          'flow "Synced From Code" {\n  detect apps [app "com.discord" as "Discord"]\n  then {\n    close detected for 20m\n  }\n}',
        );
        await tester.pump();
        expect(find.text('Synced From Code'), findsOneWidget);

        await tester.tap(find.text('Save Rule'));
        expect(saved, isNotNull);
        expect(saved!.title, 'Synced From Code');
        expect(
          saved!.nodes.any((n) => n.kind == FlowNodeKind.closeApp),
          isTrue,
        );
      },
    );

    testWidgets(
      'PunishmentDurationPicker wraps all 5 modes cleanly at narrow width',
      (tester) async {
        await tester.binding.setSurfaceSize(const Size(320, 600));
        addTearDown(() => tester.binding.setSurfaceSize(null));
        var current = const PunishmentDuration.minutes(30);
        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: Scaffold(
              body: Padding(
                padding: const EdgeInsets.all(16),
                child: PunishmentDurationPicker(
                  duration: current,
                  allowDays: true,
                  allowUntilCleared: true,
                  onChanged: (d) => current = d,
                ),
              ),
            ),
          ),
        );
        await tester.pump();
        for (final label in [
          'While active',
          'Set time',
          'Rest of day',
          'Days',
          'Until cleared',
        ]) {
          expect(find.text(label), findsOneWidget);
        }
        expect(tester.takeException(), isNull);
      },
    );

    test('disabled unwired block does not block Basic conversion and re-enables on Trigger wire', () {
      final base = RuleFlowGraph.fromBasicModel(
        const BasicRuleModel(
          title: 'Simple',
          whenKind: BasicWhenKind.always,
          targets: [BasicTargetItem(id: 'com.discord', label: 'Discord')],
        ),
      );
      const orphan = FlowNode(
        id: 'orphan_vision',
        category: FlowNodeCategory.detect,
        kind: FlowNodeKind.screenVision,
        title: 'Screen Check',
        summary: 'Adult',
      );
      final withOrphan = base.copyWith(nodes: [...base.nodes, orphan]);
      expect(withOrphan.canConvertToBasic(), isFalse);

      final withDisabled = base.copyWith(
        nodes: [...base.nodes, orphan.copyWith(disabled: true)],
      );
      expect(withDisabled.canConvertToBasic(), isTrue);
      expect(withDisabled.toBasicModel().screenWatch, isFalse);
      expect(
        withDisabled.plainEnglishSummary(),
        isNot(contains('Screen Check')),
      );

      final rewired = withDisabled.addEdge('orphan_vision', 'punish_1');
      expect(rewired.nodeById('orphan_vision')?.disabled, isTrue);

      final targetWired = withDisabled.addEdge('detect_1', 'orphan_vision');
      expect(targetWired.nodeById('orphan_vision')?.disabled, isFalse);
    });

    testWidgets(
      'Basic rule editor target and profile chips use comfortable >= 44px tap targets',
      (tester) async {
        await tester.binding.setSurfaceSize(const Size(390, 900));
        addTearDown(() => tester.binding.setSurfaceSize(null));
        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: BasicRuleEditorScreen(
              initialModel: const BasicRuleModel(id: 'r1', title: 'Test'),
              metadata: const RuleEditorMetadata(
                profiles: {'safety': 'Safety', 'media': 'Media'},
                installedExtensionIds: {'lock-in.extension.vision.adult'},
              ),
              onSave: (_) {},
            ),
          ),
        );
        await tester.pump();

        for (final label in [
          'Always on',
          'Safety',
          'Media',
          'Every App',
          'Screen Check',
          'Keywords',
        ]) {
          final chip = find.ancestor(
            of: find.text(label),
            matching: find.byType(LockinChip),
          );
          expect(chip, findsOneWidget);
          expect(
            tester.getSize(chip).height,
            greaterThanOrEqualTo(44),
            reason: '$label chip should be >= 44px tall',
          );
        }
      },
    );

    testWidgets(
      'Advanced Flow locks disable toggle while wired and allows disabling once unwired',
      (tester) async {
        await tester.binding.setSurfaceSize(const Size(1280, 800));
        addTearDown(() => tester.binding.setSurfaceSize(null));
        RuleFlowGraph? saved;
        await tester.pumpWidget(
          MaterialApp(
            theme: LockinTheme.dark(),
            home: AdvancedFlowEditorScreen(
              initialGraph: const RuleFlowGraph(
                title: 'Disable Test',
                nodes: [
                  FlowNode(
                    id: 'd1',
                    category: FlowNodeCategory.detect,
                    kind: FlowNodeKind.appOrSite,
                    title: 'Apps',
                    summary: 'Discord',
                  ),
                  FlowNode(
                    id: 'c1',
                    category: FlowNodeCategory.condition,
                    kind: FlowNodeKind.schedule,
                    title: 'Schedule',
                    summary: '9 pm - 7 am',
                  ),
                  FlowNode(
                    id: 'p1',
                    category: FlowNodeCategory.punish,
                    kind: FlowNodeKind.blockScreen,
                    title: 'Block',
                    summary: 'Discord',
                  ),
                ],
                edges: [
                  FlowEdge(fromId: 'd1', toId: 'c1'),
                  FlowEdge(fromId: 'c1', toId: 'p1'),
                ],
              ),
              initialSelectedNodeId: 'c1',
              onSave: (g) => saved = g,
            ),
          ),
        );
        await tester.pump();

        // Wired node cannot be disabled.
        final sw = tester.widget<LockinSwitch>(
          find.byKey(const Key('inspector-disable-block')),
        );
        expect(sw.value, isTrue);
        expect(sw.onChanged, isNull);
        expect(
          find.text('Remove incoming Trigger arrows to disable this block.'),
          findsOneWidget,
        );

        // Remove the incoming Trigger wire d1 -> c1.
        await tester.tap(
          find.byKey(const ValueKey(FlowEdge(fromId: 'd1', toId: 'c1'))),
        );
        await tester.pump();

        // Now c1 can be disabled.
        final unlocked = tester.widget<LockinSwitch>(
          find.byKey(const Key('inspector-disable-block')),
        );
        expect(unlocked.onChanged, isNotNull);
        await tester.tap(find.byKey(const Key('inspector-disable-block')));
        await tester.pump();

        expect(find.text('Disabled'), findsOneWidget);
        expect(find.text('Block disabled'), findsOneWidget);

        await tester.tap(find.text('Save Rule'));
        expect(saved?.nodeById('c1')?.disabled, isTrue);
      },
    );
  });
}

const _clearEdge = FlowEdge(fromId: 'c1', toId: 'p1', kind: FlowEdgeKind.clear);
const _addedTrigger = FlowEdge(fromId: 'c1', toId: 'p2');
const _connectionGraph = RuleFlowGraph(
  title: 'Link Test',
  nodes: [
    FlowNode(
      id: 'd1',
      title: 'Apps',
      summary: 'Detect apps',
      category: FlowNodeCategory.detect,
      kind: FlowNodeKind.appOrSite,
    ),
    FlowNode(
      id: 'c1',
      title: 'Schedule',
      summary: 'Weekdays',
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.schedule,
    ),
    FlowNode(
      id: 'p1',
      title: 'Block',
      summary: 'Block apps',
      category: FlowNodeCategory.punish,
      kind: FlowNodeKind.blockScreen,
    ),
    FlowNode(
      id: 'p2',
      title: 'Notify',
      summary: 'Send a notification',
      category: FlowNodeCategory.punish,
      kind: FlowNodeKind.notifyBuddy,
    ),
  ],
  edges: [
    FlowEdge(fromId: 'd1', toId: 'c1'),
    FlowEdge(fromId: 'c1', toId: 'p1'),
  ],
);

Future<void> _pumpConnectionEditor(
  WidgetTester tester,
  Size size,
  ValueChanged<RuleFlowGraph> onSave, {
  RuleFlowGraph initialGraph = _connectionGraph,
  List<FlowBlockOption> availableBlocks = const [],
}) async {
  await tester.binding.setSurfaceSize(size);
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    MaterialApp(
      theme: LockinTheme.dark(),
      home: AdvancedFlowEditorScreen(
        initialGraph: initialGraph,
        availableBlocks: availableBlocks,
        onBack: () {},
        onSimulate: (_) {},
        onSave: onSave,
      ),
    ),
  );
}

Future<void> _tap(WidgetTester tester, String key) async {
  await tester.tap(find.byKey(Key(key)));
  await tester.pump();
}
