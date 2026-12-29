import 'dart:convert';

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/rule_assistant_edits.dart';
import 'package:lockin/rules/v2_bridge.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _app = AssistFlowTargetKind.ASSIST_FLOW_TARGET_KIND_APP;
const _host = AssistFlowTargetKind.ASSIST_FLOW_TARGET_KIND_HOST;
const _close = AssistFlowAction.ASSIST_FLOW_ACTION_CLOSE;

AssistFlowEdit _quota(String handle, int minutes) =>
    AssistFlowEdit(handle: handle, quotaMinutes: minutes);

AssistFlowEdit _add(
  AssistFlowTargetKind kind,
  String key, {
  String handle = 'rule',
}) => AssistFlowEdit(
  handle: handle,
  addTarget: AssistFlowTarget(kind: kind, key: key),
);

AssistFlowEdit _remove(
  AssistFlowTargetKind kind,
  String key, {
  String handle = 'rule',
}) => AssistFlowEdit(
  handle: handle,
  removeTarget: AssistFlowTarget(kind: kind, key: key),
);

AssistFlowEdit _schedule(
  String handle,
  int start,
  int end, [
  List<int> days = const [],
]) => AssistFlowEdit(
  handle: handle,
  schedule: AssistFlowSchedule(
    startMinute: start,
    endMinute: end,
    weekdays: days,
  ),
);

const _signal = FlowNode(
  id: 'secret-condition',
  category: FlowNodeCategory.condition,
  kind: FlowNodeKind.extensionSignal,
  title: 'Private label',
  summary: 'private operand or value',
  params: {
    'extensionId': 'example.fixture',
    'signalId': 'privateSignal',
    'key': 'private key',
    'valueType': 'string',
    'value': 'private operand or value',
  },
);

const _graph = RuleFlowGraph(
  id: 'deep-rule',
  title: 'Complex Rule',
  deviceScopeMode: 'devices',
  deviceScopeIds: ['private device id'],
  explanationDetail: 'Private explanation',
  nodes: [
    FlowNode(
      id: 'apps-1',
      category: FlowNodeCategory.detect,
      kind: FlowNodeKind.appOrSite,
      title: 'Private target label',
      summary: 'Opened',
      targets: ['Private target label'],
      params: {
        'targetMeta': [
          {
            'id': 'com.example.video',
            'kind': 'app',
            'label': 'Private target label',
          },
        ],
      },
    ),
    FlowNode(
      id: 'nested-quota',
      category: FlowNodeCategory.detect,
      kind: FlowNodeKind.usageQuota,
      title: 'Quota',
      summary: '30m',
      params: {'limitMinutes': 30, 'metric': 'minutes'},
    ),
    FlowNode(
      id: 'clear-window',
      category: FlowNodeCategory.condition,
      kind: FlowNodeKind.schedule,
      title: 'Schedule',
      summary: 'Default window',
    ),
    _signal,
    FlowNode(
      id: 'punish-1',
      category: FlowNodeCategory.punish,
      kind: FlowNodeKind.blockScreen,
      title: 'Block Apps',
      summary: 'Detected items',
      matchDetectedTargets: true,
      duration: PunishmentDuration.minutes(60),
      stopMedia: true,
      params: {
        'escalationSteps': [
          {'action': 'warn', 'fromAttempt': 4},
        ],
      },
    ),
    FlowNode(
      id: 'punish-2',
      category: FlowNodeCategory.punish,
      kind: FlowNodeKind.blockScreen,
      title: 'Custom punishment',
      summary: 'Detected items',
      matchDetectedTargets: true,
    ),
  ],
  edges: [
    FlowEdge(fromId: 'apps-1', toId: 'nested-quota'),
    FlowEdge(fromId: 'nested-quota', toId: 'punish-1'),
    FlowEdge(fromId: 'secret-condition', toId: 'punish-1'),
    FlowEdge(
      fromId: 'clear-window',
      toId: 'punish-1',
      kind: FlowEdgeKind.clear,
    ),
    FlowEdge(fromId: 'secret-condition', toId: 'punish-2'),
  ],
);

void main() {
  test('projects editable handles and a value-free graph outline', () {
    final json = assistantDraftContext(graph: _graph);
    final context = jsonDecode(json) as Map<String, Object?>;
    final handles = (context['handles'] as List<Object?>)
        .cast<Map<String, Object?>>();
    final byId = {for (final entry in handles) entry['handle']: entry};
    expect(context['mode'], 'advanced');
    expect(byId['rule']!['supported_changes'], ['title']);
    expect(byId['apps-1']!['targets'], [
      {'kind': 'app', 'key': 'com.example.video'},
    ]);
    expect(byId['nested-quota']!['quota_minutes'], 30);
    expect(byId['secret-condition']!['supported_changes'], isEmpty);
    expect(byId['secret-condition']!['kind'], 'extensionSignal');
    expect(
      context['connections'],
      contains(
        equals({'from': 'clear-window', 'to': 'punish-1', 'kind': 'clear'}),
      ),
    );
    for (final sensitive in [
      'Private target label',
      'private operand or value',
      'private key',
      'privateSignal',
      'private device id',
      'Private explanation',
      'params',
    ]) {
      expect(json, isNot(contains(sensitive)));
    }

    final basic = assistantDraftContext(
      basic: const BasicRuleModel(
        companionConditions: [_signal],
        keywords: ['private keywords'],
        intention: 'private intention',
        targets: [
          BasicTargetItem(
            id: 'example.com/private-path',
            label: 'Path',
            kind: 'host',
          ),
          BasicTargetItem(
            id: 'private.internal',
            label: 'Private',
            kind: 'host',
          ),
        ],
      ),
    );
    expect(basic, contains('"companion_kinds":["extensionSignal"]'));
    expect(basic, isNot(contains('private')));
  });

  test('builds a blank draft in any edit order without changing defaults', () {
    final proposal = buildAssistantProposal(
      edits: [
        AssistFlowEdit(handle: 'rule', title: ' Video limit '),
        _add(_app, 'com.example.video'),
        _add(_host, ' EXAMPLE.NET '),
        _quota('rule', 35),
        AssistFlowEdit(handle: 'rule', action: _close),
      ],
    );
    expect(proposal.graph, isNull);
    expect(proposal.basic!.id, proposal.flow.id);
    expect(proposal.flow.id, isNotEmpty);
    expect(proposal.flow.title, 'Video limit');
    expect(proposal.flow.enabled, isTrue);
    expect(proposal.flow.selects.map((s) => (s.kind, s.key)), [
      ('app', 'com.example.video'),
      ('host', 'example.net'),
    ]);
    expect(proposal.flow.gate.quota.limit, Int64(35));
    expect(proposal.flow.gate.quota.window, QuotaWindow.QUOTA_WINDOW_DAY);
    expect(proposal.flow.gate.hasSchedule(), isFalse);
    final block = proposal.flow.respond.steps.single.block;
    expect(block.dismiss, isTrue);
    expect(block.lockoutMinutes, 15);
    expect(proposal.flow.buddyVisible, isTrue);
    expect(proposal.changes, [
      'Title: (untitled) → Video limit',
      'Add app: com.example.video',
      'Add host: example.net',
      startsWith('Usage quota: '),
      'Action: Block → Close',
    ]);
  });

  test('patches a Basic quota and carries manually edited targets without normalizing saved fields', () {
    final base = Flow(
      id: 'stable-rule',
      title: 'Weekly budget',
      summary: 'My manually written summary',
      tags: ['old'],
      selects: [
        SelectorRef(
          extensionId: 'lockin.builtin.apps',
          kind: 'app',
          key: 'com.example.video',
          params: [const MapEntry('opaque', 'value')],
        ),
      ],
      gate: Gate(
        nodeId: 'canonical-quota',
        quota: QuotaGate(
          metric: QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
          window: QuotaWindow.QUOTA_WINDOW_DAY,
          direction: QuotaDirection.QUOTA_DIRECTION_REACHED,
          limit: Int64(30),
          pool: QuotaPool.QUOTA_POOL_COMBINED,
          counted: [SelectorRef(kind: 'app', key: 'org.example.counted')],
        ),
      ),
      respond: ResponseLadder(
        reset: LadderReset.LADDER_RESET_NEVER,
        steps: [
          ResponseStep(
            nodeId: 'canonical-step',
            fromAttempt: 1,
            block: BlockAction(),
          ),
        ],
      ),
    );
    final original = base.deepCopy();
    final basic = basicModelFromFlow(base);
    final proposal = buildAssistantProposal(
      basic: basic.copyWith(
        targets: [
          ...basic.targets,
          const BasicTargetItem(id: 'org.example.manual', label: 'Manual'),
        ],
      ),
      base: base,
      edits: [_quota('rule', 55)],
    );
    expect(proposal.basic!.id, base.id);
    expect(proposal.changes, ['Usage quota: 30 min → 55 min']);
    final expected = original.deepCopy()..gate.quota.limit = Int64(55);
    expected.selects.add(
      SelectorRef(
        extensionId: 'lockin.builtin.apps',
        kind: 'app',
        key: 'org.example.manual',
        label: 'Manual',
      ),
    );
    expect(proposal.flow, expected);
    expect(base, original);
  });

  test('uses the single schedule window and writes explicit all-days', () {
    final base = Flow(
      id: 'schedule',
      title: 'Existing weekdays',
      gate: Gate(
        nodeId: 'canonical-schedule',
        schedule: ScheduleGate(
          windows: [
            WeeklyWindow(
              startMinute: 1260,
              endMinute: 420,
              days: [DayOfWeek.DAY_OF_WEEK_MONDAY],
            ),
          ],
        ),
      ),
    );
    final proposal = buildAssistantProposal(
      base: base,
      basic: basicModelFromFlow(base),
      edits: [_schedule('rule', 600, 1440)],
    );
    expect(proposal.flow.gate.nodeId, 'canonical-schedule');
    final window = proposal.flow.gate.schedule.windows.single;
    expect(window.endMinute, 1440);
    expect(window.days.map((d) => d.value), List.generate(7, (i) => i + 1));
    expect(
      proposal.changes.single,
      'Schedule: 9:00 pm – 7:00 am (Mon) → 10:00 am – 12:00 am (Every day)',
    );
  });

  test('Advanced patches canonical leaf fields and preserves topology and unrelated response data', () {
    final base = flowFromGraph(_graph);
    base.punishments.first.triggerGate.all.gates
            .singleWhere((g) => g.hasQuota())
            .nodeId =
        'persisted-quota-id';
    base.punishments.first.respond.steps.first
      ..nodeId = 'persisted-step-id'
      ..follow = 'next'
      ..explanation = Explanation(detail: 'private response text');
    base.punishments.first.respond.steps[1].warn = WarnAction();
    base.respond.steps.first.explanation = Explanation(
      detail: 'distinct fallback',
    );
    final layout = jsonDecode(base.flowLayoutJson) as Map<String, Object?>;
    layout['future_layout_field'] = {'carry': 'opaque'};
    final layoutNodes = (layout['nodes'] as List<Object?>)
        .cast<Map<String, Object?>>();
    layoutNodes.singleWhere(
      (n) => n['id'] == 'nested-quota',
    )['future_node_field'] = 'opaque';
    base.flowLayoutJson = jsonEncode(layout);
    final original = base.deepCopy();

    final proposal = buildAssistantProposal(
      graph: _graph,
      base: base,
      edits: [
        _quota('nested-quota', 42),
        _schedule('clear-window', 80, 980, [6, 7]),
        AssistFlowEdit(handle: 'punish-1', action: _close),
        AssistFlowEdit(handle: 'punish-2', action: _close),
      ],
    );
    expect(proposal.basic, isNull);
    expect(proposal.graph!.edges, _graph.edges);
    expect(proposal.graph!.nodeById('secret-condition'), same(_signal));
    expect(proposal.graph!.nodeById('punish-1')!.title, 'Close App');
    expect(proposal.graph!.nodeById('punish-2')!.title, 'Custom punishment');
    expect(proposal.flow.deviceScope, base.deviceScope);
    expect(proposal.flow.respond, base.respond);
    final expected = original.punishments.first.deepCopy()..title = 'Close App';
    expected.triggerGate.all.gates
        .singleWhere((g) => g.hasQuota())
        .quota
        .limit = Int64(
      42,
    );
    expected.clearGate.schedule.windows.single
      ..startMinute = 80
      ..endMinute = 980
      ..days.clear()
      ..days.addAll([
        DayOfWeek.DAY_OF_WEEK_SATURDAY,
        DayOfWeek.DAY_OF_WEEK_SUNDAY,
      ]);
    expected.respond.steps.first.block.dismiss = true;
    expect(proposal.flow.punishments.first, expected);
    final nextLayout =
        jsonDecode(proposal.flow.flowLayoutJson) as Map<String, Object?>;
    expect(nextLayout['future_layout_field'], {'carry': 'opaque'});
    expect(
      (nextLayout['nodes'] as List<Object?>)
          .cast<Map<String, Object?>>()
          .singleWhere((n) => n['id'] == 'nested-quota')['future_node_field'],
      'opaque',
    );
    expect(base, original);
  });

  test('rejects invalid batches and does not change originals', () {
    final basic = const BasicRuleModel(
      title: 'Custom schedule',
      targets: [BasicTargetItem(id: 'com.example.app', label: 'App')],
      startMinute: 700,
      endMinute: 800,
    );
    for (final edits in [
      <AssistFlowEdit>[],
      [AssistFlowEdit(handle: 'rule', title: basic.title)],
      [_quota('rule', 30)],
      [_remove(_app, 'com.example.app')],
      [
        _add(_host, 'https://example.com'),
        AssistFlowEdit(handle: 'rule', action: _close),
      ],
      [
        _schedule('rule', 600, 600, [8]),
      ],
      [_schedule('rule', 600, 0)],
      [_schedule('rule', 1500, 1440)],
      [
        _schedule('rule', 600, 900, [2, 2]),
      ],
      [_add(_app, 'com.example.new'), _remove(_app, 'com.example.new')],
      [AssistFlowEdit(handle: 'rule')],
    ]) {
      expect(
        () => buildAssistantProposal(basic: basic, edits: edits),
        throwsFormatException,
      );
    }
    expect(basic.targets.single.id, 'com.example.app');

    for (final edit in [
      _quota('rule', 42),
      _quota('missing', 42),
      _quota('nested-quota', 1441),
      _quota('clear-window', 30),
      _schedule('secret-condition', 600, 1000),
      _remove(_app, 'com.example.video', handle: 'apps-1'),
      AssistFlowEdit(handle: 'nested-quota', action: _close),
    ]) {
      expect(
        () => buildAssistantProposal(graph: _graph, edits: [edit]),
        throwsFormatException,
      );
    }
    final detached = _graph.copyWith(
      edges: _graph.edges.where((e) => e.fromId != 'nested-quota').toList(),
    );
    expect(
      () => buildAssistantProposal(
        graph: detached,
        edits: [_quota('nested-quota', 45)],
      ),
      throwsFormatException,
    );
  });

  test('rejects a node edit when layout disagrees with canonical policy', () {
    for (final (mutate, edit) in <(void Function(Flow), AssistFlowEdit)>[
      (
        (flow) =>
            flow.punishments.first.triggerGate.all.gates
                .singleWhere((g) => g.hasQuota())
                .quota
                .limit = Int64(
              90,
            ),
        _quota('nested-quota', 45),
      ),
      (
        (flow) =>
            flow.punishments.first.triggerGate.all.gates
                    .singleWhere((g) => g.hasQuota())
                    .quota
                    .metric =
                QuotaMetric.QUOTA_METRIC_OPENS,
        _quota('nested-quota', 45),
      ),
      (
        (flow) =>
            flow
                    .punishments
                    .first
                    .clearGate
                    .schedule
                    .windows
                    .single
                    .startMinute =
                40,
        _schedule('clear-window', 1260, 600),
      ),
      (
        (flow) =>
            flow.punishments.first.respond.steps.first.block.suspendPackage =
                true,
        AssistFlowEdit(handle: 'punish-1', action: _close),
      ),
    ]) {
      final base = flowFromGraph(_graph);
      mutate(base);
      expect(
        () => buildAssistantProposal(graph: _graph, base: base, edits: [edit]),
        throwsFormatException,
      );
    }
  });

  test(
    'Advanced can edit a legacy unbranched block without creating a branch',
    () {
      final base = Flow(
        id: 'legacy',
        title: 'Legacy',
        selects: [
          SelectorRef(
            extensionId: 'lockin.builtin.apps',
            kind: 'app',
            key: 'org.example.old',
          ),
        ],
        respond: ResponseLadder(
          reset: LadderReset.LADDER_RESET_NEVER,
          steps: [
            ResponseStep(
              nodeId: 'saved-block',
              fromAttempt: 1,
              block: BlockAction(stopMedia: true),
            ),
          ],
        ),
      );
      final graph = flowGraphFromProto(base);
      final block = graph.nodes.singleWhere(
        (node) => node.category == FlowNodeCategory.punish,
      );
      final proposal = buildAssistantProposal(
        graph: graph,
        base: base,
        edits: [AssistFlowEdit(handle: block.id, action: _close)],
      );
      expect(proposal.flow.punishments, isEmpty);
      expect(proposal.flow.gate, base.gate);
      final expected = base.respond.deepCopy()
        ..steps.single.block.dismiss = true;
      expect(proposal.flow.respond, expected);
      expect(proposal.graph!.nodeById(block.id)!.kind, FlowNodeKind.closeApp);
    },
  );

  test('remove-then-add can replace the last target within one proposal', () {
    final proposal = buildAssistantProposal(
      graph: _graph,
      edits: [
        _remove(_app, 'com.example.video', handle: 'apps-1'),
        _add(_host, 'video.example.test', handle: 'apps-1'),
      ],
    );
    expect(proposal.flow.selects.single.key, 'video.example.test');
    expect(proposal.graph!.edges, _graph.edges);
    expect(proposal.graph!.nodeById('apps-1')!.title, 'video.example.test');
  });

  test('assistantCurrentDsl strips private domains and buildAssistantDslProposal parses edits', () {
    final withPrivate = RuleFlowGraph.fromBasicModel(
      const BasicRuleModel(
        id: 'evening-guard',
        title: 'Evening Guard',
        targets: [
          BasicTargetItem(id: 'com.discord', label: 'Discord'),
          BasicTargetItem(id: 'router.local', label: 'Router', kind: 'host'),
        ],
        whenKind: BasicWhenKind.window,
      ),
    );
    final currentDsl = assistantCurrentDsl(withPrivate);
    expect(currentDsl, contains('com.discord'));
    expect(currentDsl, isNot(contains('router.local')));

    final proposal = buildAssistantDslProposal(
      currentGraph: withPrivate,
      proposedDsl: '''
flow "Evening Guard Strict" {
  detect apps [app "com.discord" as "Discord", host "reddit.com" as "Reddit"]
  when schedule(20:00..06:00, days: weekdays)
  then {
    close detected for 1h
  }
}
''',
    );
    expect(proposal.graph!.id, 'evening-guard');
    expect(proposal.graph!.title, 'Evening Guard Strict');
    expect(proposal.proposedDsl, contains('flow "Evening Guard Strict"'));
    expect(proposal.changes, isNotEmpty);
    expect(
      proposal.flow.selects.map((s) => s.key),
      containsAll(['com.discord', 'reddit.com']),
    );

    expect(
      () => buildAssistantDslProposal(
        currentGraph: withPrivate,
        proposedDsl: 'flow "Broken" {',
      ),
      throwsFormatException,
    );
  });
}
