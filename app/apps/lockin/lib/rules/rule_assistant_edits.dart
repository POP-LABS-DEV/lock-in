import 'dart:convert';

import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';
import 'package:protobuf/protobuf.dart';

import 'days.dart';
import 'save_flow.dart' show hostTargetKey;
import 'v2_bridge.dart';

part 'rule_assistant_projection.dart';
part 'rule_assistant_policy_delta.dart';

class AssistantDraftProposal {
  const AssistantDraftProposal._({
    this.basic,
    this.graph,
    required this.flow,
    required this.changes,
    this.proposedDsl,
  });

  final BasicRuleModel? basic;
  final RuleFlowGraph? graph;
  final Flow flow;
  final List<String> changes;
  final String? proposedDsl;
}

const _rule = 'rule';
const _targetChanges = ['add_target', 'remove_target'];
const _allDays = {0, 1, 2, 3, 4, 5, 6};
const _apps = 'lockin.builtin.apps';
const _web = 'lockin.builtin.web';
const _limitContextBytes = 24 * 1024;
final _appKey = RegExp(r'^[A-Za-z0-9][A-Za-z0-9_.-]*$');
final _hostLabel = RegExp(r'^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$');
final _hostSuffix = RegExp(r'[a-z]');
final _control = RegExp(r'[\x00-\x1f\x7f]');
final _handleShape = RegExp(r'^[A-Za-z0-9_:.~-]{1,120}$');
const _privateDomains = {
  'local',
  'localhost',
  'internal',
  'test',
  'invalid',
  'onion',
};

/// Applies a strict edit batch without mutating either supplied editor model or
/// the canonical policy. Compiler output is a delta, not the saved document.
AssistantDraftProposal buildAssistantProposal({
  required List<AssistFlowEdit> edits,
  BasicRuleModel? basic,
  RuleFlowGraph? graph,
  Flow? base,
  List<SocialAppPackOption> socialPacks = const [],
}) {
  if (basic != null && graph != null) _invalid('Choose one editor mode.');
  if (edits.isEmpty) _invalid('No rule changes were proposed.');
  if (edits.length > 12) _invalid('Too many changes were proposed at once.');
  if (base != null && hasMultipleKeywordLists(base) && basic == null) {
    graph ??= flowGraphFromProto(base, socialPacks: socialPacks);
  }
  final advanced = graph != null;
  BasicRuleModel? model = advanced
      ? null
      : (basic ??
            (base == null
                ? const BasicRuleModel()
                : basicModelFromFlow(base, socialPacks: socialPacks)));
  final offeredHandles = _projection(model, graph).handles;
  final id =
      [
        base?.id,
        graph?.id,
        model?.id,
      ].whereType<String>().where((s) => s.isNotEmpty).firstOrNull ??
      'rule-${DateTime.now().microsecondsSinceEpoch}';
  if (graph != null) graph = graph.copyWith(id: id);
  if (model != null) model = model.copyWith(id: id);
  final blank =
      base == null &&
      (basic?.id.isEmpty ?? true) &&
      model != null &&
      _isBlankWindow(model);

  Flow compile(BasicRuleModel? b, RuleFlowGraph? g) => g != null
      ? flowFromGraph(g, base: base, socialPacks: socialPacks)
      : flowFromBasicModel(b!, base: base, socialPacks: socialPacks);

  var compilerBefore = compile(model, graph);
  final Flow flow;
  if (base == null) {
    flow = compilerBefore.deepCopy();
  } else {
    flow = base.deepCopy()..id = id;
    final hydrated = advanced || hasMultipleKeywordLists(base)
        ? compile(null, flowGraphFromProto(base, socialPacks: socialPacks))
        : compile(basicModelFromFlow(base, socialPacks: socialPacks), null);
    _mergeFlow(flow, hydrated, compilerBefore);
  }

  final changes = <String>[];
  final edited = <(String, String, String)>{};
  var removedTarget = false;
  for (final edit in edits) {
    final kind = edit.whichChange();
    final field = _changeName(kind);
    final handle = edit.handle;
    if (!offeredHandles.contains(handle)) {
      _invalid('That rule block was not offered to the assistant.');
    }
    final node = handle == _rule ? null : graph?.nodeById(handle);
    final allowed = handle == _rule
        ? (model == null ? const ['title'] : _basicChanges(model, blank: blank))
        : node != null && graph!.nodes.where((n) => n.id == handle).length == 1
        ? _nodeChanges(node, graph)
        : const <String>[];
    if (!allowed.contains(field)) {
      _invalid('That change is not supported for this rule block.');
    }
    final adding = kind == AssistFlowEdit_Change.addTarget;
    final target = adding
        ? _readTarget(edit.addTarget)
        : kind == AssistFlowEdit_Change.removeTarget
        ? _readTarget(edit.removeTarget)
        : null;
    final slot = target != null
        ? (_rule, target.kind, target.id)
        : (
            handle,
            model != null && (field == 'schedule' || field == 'quota_minutes')
                ? 'condition'
                : field,
            '',
          );
    if (!edited.add(slot)) _invalid('A rule field was changed more than once.');

    final before = model;
    final currentGraph = graph;
    late final String change;
    switch (kind) {
      case AssistFlowEdit_Change.title:
        final title = edit.title.trim();
        if (title.isEmpty ||
            title.runes.length > 120 ||
            _control.hasMatch(title)) {
          _invalid('Enter a single-line rule title of up to 120 characters.');
        }
        final previous = (before?.title ?? currentGraph!.title).trim();
        if (previous == title) _noChange();
        model = before?.copyWith(title: title);
        graph = currentGraph?.copyWith(title: title);
        change =
            'Title: ${previous.isEmpty ? '(untitled)' : previous} → $title';
      case AssistFlowEdit_Change.quotaMinutes:
        final minutes = edit.quotaMinutes;
        if (minutes < 1 || minutes > 1440) {
          _invalid('Quota minutes must be between 1 and 1440.');
        }
        final old = before != null
            ? (_isQuota(before) ? before.limitMinutes : null)
            : _quotaValue(node!);
        if (old == minutes) _noChange();
        if (before != null) {
          model = _isQuota(before)
              ? before.copyWith(limitMinutes: minutes)
              : before.copyWith(
                  whenKind: BasicWhenKind.limit,
                  quotaMetric: 'minutes',
                  quotaWindow: 'day',
                  limitMinutes: minutes,
                );
        } else {
          final n = node!;
          final summary = BasicRuleModel(
            whenKind: n.params['direction'] == 'goal'
                ? BasicWhenKind.goal
                : BasicWhenKind.limit,
            limitMinutes: minutes,
            quotaWindow: _windowName(n.params['window']),
            rollingMinutes: (n.params['rollingMinutes'] as int?) ?? 60,
            countedTargets: countedTargetsFromParams(n.params),
          ).quotaNodeSummary;
          graph = currentGraph!.replaceNode(
            n.copyWith(
              params: {...n.params, 'limitMinutes': minutes},
              summary: summary,
            ),
          );
        }
        final previous = old == null ? _basicWhenLabel(before!) : '$old min';
        change = 'Usage quota: $previous → $minutes min';
      case AssistFlowEdit_Change.schedule:
        final value = _readSchedule(edit.schedule);
        final previous = before != null
            ? (before.whenKind == BasicWhenKind.window
                  ? _schedule(before.startMinute, before.endMinute, before.days)
                  : null)
            : _nodeSchedule(node!);
        if (previous?.label == value.label) _noChange();
        if (before != null) {
          model = before.copyWith(
            whenKind: BasicWhenKind.window,
            startMinute: value.start,
            endMinute: value.end,
            days: value.days,
            windowSummary: '',
          );
        } else {
          final n = node!;
          final available = n.params['windows'];
          final window = <String, Object?>{
            if (available is List && available.firstOrNull is Map)
              ...Map<String, Object?>.from(available.first as Map),
            'startMinute': value.start,
            'endMinute': value.end,
            'days': value.days.toList()..sort(),
          };
          graph = currentGraph!.replaceNode(
            n.copyWith(
              params: {
                ...n.params,
                'startMinute': window['startMinute'],
                'endMinute': window['endMinute'],
                'days': window['days'],
                'windows': [window],
              },
              summary: value.label,
            ),
          );
        }
        change =
            'Schedule: ${previous?.label ?? _basicWhenLabel(before!)} → ${value.label}';
      case AssistFlowEdit_Change.addTarget:
      case AssistFlowEdit_Change.removeTarget:
        if (flow.selectMode == SelectMode.SELECT_MODE_ALL_EXCEPT_LISTED) {
          _invalid('The assistant cannot change allowlist targets.');
        }
        final t = target!;
        final existing = before?.targets ?? _nodeTargets(node!);
        final targets = _editTargets(existing, t, adding: adding);
        removedTarget |= !adding;
        if (before != null) {
          model = before.copyWith(targets: targets);
        } else {
          final n = node!;
          final labels = [for (final item in targets) item.label];
          final defaultTitle =
              n.title == 'Select Trigger' ||
              n.title == existing.map((t) => t.label).join(', ');
          graph = currentGraph!.replaceNode(
            n.copyWith(
              title: !defaultTitle
                  ? n.title
                  : labels.isEmpty
                  ? 'Select Trigger'
                  : labels.join(', '),
              targets: labels,
              params: {...n.params, ..._targetParams(n, targets)},
            ),
          );
        }
        change = '${adding ? 'Add' : 'Remove'} ${t.kind}: ${t.id}';
      case AssistFlowEdit_Change.action:
        if (before != null && flow.punishments.isNotEmpty) _ambiguous();
        final close = switch (edit.action) {
          AssistFlowAction.ASSIST_FLOW_ACTION_BLOCK => false,
          AssistFlowAction.ASSIST_FLOW_ACTION_CLOSE => true,
          _ => _invalid('Choose Block or Close.'),
        };
        final previous = before != null
            ? _basicAction(before.action)
            : _nodeAction(node!);
        final next = close ? 'close' : 'block';
        if (next == previous) _noChange();
        if (before != null) {
          model = before.copyWith(
            action: close
                ? BasicActionKind.closeApp
                : BasicActionKind.blockScreen,
          );
        } else {
          final n = node!;
          graph = currentGraph!.replaceNode(
            n.copyWith(
              kind: close ? FlowNodeKind.closeApp : FlowNodeKind.blockScreen,
              title: _actionTitle(n, close: close),
            ),
          );
        }
        change =
            'Action: ${previous == 'close' ? 'Close' : 'Block'} → ${close ? 'Close' : 'Block'}';
      case AssistFlowEdit_Change.notSet:
        _invalid('No rule change was selected.');
    }
    final compilerAfter = compile(model, graph);
    _checkMeaning(kind, compilerBefore, compilerAfter, target, adding);
    final previous = flow.deepCopy();
    _mergeFlow(flow, compilerBefore, compilerAfter);
    _checkMeaning(kind, previous, flow, target, adding);
    if (flow == previous) _noChange();
    changes.add(node == null ? change : '${node.title}: $change');
    compilerBefore = compilerAfter;
  }
  if (removedTarget &&
      (model != null
          ? model.targets.isEmpty &&
                !model.targetsOptional &&
                model.companionConditions.isEmpty
          : !_hasGraphTargets(flow))) {
    _invalid('This rule needs at least one target.');
  }
  return AssistantDraftProposal._(
    basic: model,
    graph: graph,
    flow: flow,
    changes: List.unmodifiable(changes),
    proposedDsl: graph == null ? null : formatFlowDsl(graph),
  );
}

/// Parses and validates an assistant-proposed Flow DSL snippet against the
/// current advanced flow graph, producing a reviewable [AssistantDraftProposal].
AssistantDraftProposal buildAssistantDslProposal({
  required String proposedDsl,
  required RuleFlowGraph currentGraph,
  Flow? base,
  List<SocialAppPackOption> socialPacks = const [],
}) {
  final trimmed = proposedDsl.trim();
  if (trimmed.isEmpty) _invalid('No flow code was proposed.');
  if (utf8.encode(trimmed).length > 16 * 1024) {
    _invalid('The proposed flow code is too large.');
  }
  final id =
      [
        base?.id,
        currentGraph.id,
      ].whereType<String>().where((s) => s.isNotEmpty).firstOrNull ??
      'rule-${DateTime.now().microsecondsSinceEpoch}';
  final parsed = parseFlowDsl(trimmed, preserveId: id);
  if (!parsed.isValid || parsed.graph == null) {
    final first = parsed.diagnostics.firstOrNull;
    _invalid(
      first == null
          ? 'The proposed flow code could not be parsed.'
          : 'Proposed flow code error (line ${first.line}): ${first.message}',
    );
  }
  final nextGraph = parsed.graph!.copyWith(
    id: id,
    enabled: currentGraph.enabled,
  );
  final beforeFlow = flowFromGraph(
    currentGraph.copyWith(id: id),
    base: base,
    socialPacks: socialPacks,
  );
  final afterFlow = flowFromGraph(
    nextGraph,
    base: base,
    socialPacks: socialPacks,
  );
  if (afterFlow == beforeFlow) _noChange();
  if (!_hasGraphTargets(afterFlow) && _hasGraphTargets(beforeFlow)) {
    _invalid('This rule needs at least one target.');
  }
  final changes = _summarizeGraphDiff(currentGraph, nextGraph);
  final previousLists = beforeFlow.selects.where(isKeywordSelector).toList();
  final nextLists = afterFlow.selects.where(isKeywordSelector).toList();
  if (!_same(previousLists, nextLists)) {
    final responses = [
      for (final list in nextLists)
        keywordParamsOf(list).browserEnforcement.isSmartFilter
            ? 'Smart Filter'
            : 'Strict Block',
    ];
    changes.add(
      responses.isEmpty
          ? 'Removed keyword blocking'
          : 'Browser response for keywords: ${responses.join(', ')}',
    );
  }
  if (changes.isEmpty) changes.add('Updated flow code');
  return AssistantDraftProposal._(
    graph: nextGraph,
    flow: afterFlow,
    changes: List.unmodifiable(changes),
    proposedDsl: formatFlowDsl(nextGraph),
  );
}

List<String> _summarizeGraphDiff(RuleFlowGraph before, RuleFlowGraph after) {
  final changes = <String>[];
  if (before.title.trim() != after.title.trim()) {
    final prev = before.title.trim().isEmpty
        ? '(untitled)'
        : before.title.trim();
    changes.add('Title: $prev → ${after.title.trim()}');
  }
  final beforeTargets = {
    for (final n in before.nodes)
      if (n.category == FlowNodeCategory.detect)
        ..._nodeTargets(n).map((t) => t.id),
  };
  final afterTargets = {
    for (final n in after.nodes)
      if (n.category == FlowNodeCategory.detect)
        ..._nodeTargets(n).map((t) => t.id),
  };
  for (final added in afterTargets.difference(beforeTargets)) {
    changes.add('Add target: $added');
  }
  for (final removed in beforeTargets.difference(afterTargets)) {
    changes.add('Remove target: $removed');
  }
  final beforeConds = [
    for (final n in before.nodes)
      if (n.category == FlowNodeCategory.condition) '${n.title}: ${n.summary}',
  ];
  final afterConds = [
    for (final n in after.nodes)
      if (n.category == FlowNodeCategory.condition) '${n.title}: ${n.summary}',
  ];
  if (beforeConds.join('|') != afterConds.join('|')) {
    changes.add(
      afterConds.isEmpty
          ? 'Removed conditions'
          : 'Conditions: ${afterConds.join(' · ')}',
    );
  }
  final beforePunish = [
    for (final n in before.nodes)
      if (n.category == FlowNodeCategory.punish)
        '${n.title} (${n.duration.shortLabel})',
  ];
  final afterPunish = [
    for (final n in after.nodes)
      if (n.category == FlowNodeCategory.punish)
        '${n.title} (${n.duration.shortLabel})',
  ];
  if (beforePunish.join('|') != afterPunish.join('|')) {
    changes.add(
      afterPunish.isEmpty
          ? 'Updated enforcement'
          : 'Enforcement: ${afterPunish.join(' · ')}',
    );
  }
  return changes;
}

bool _hasGraphTargets(Flow flow) =>
    flow.selects.isNotEmpty ||
    flow.screenWatch ||
    flow.respond.steps.any((step) => step.hasAlarm()) ||
    flow.punishments.any(
      (b) =>
          (!b.matchDetectedTargets && b.targets.isNotEmpty) ||
          b.respond.steps.any((step) => step.hasAlarm()),
    );

String _changeName(AssistFlowEdit_Change kind) => switch (kind) {
  AssistFlowEdit_Change.title => 'title',
  AssistFlowEdit_Change.quotaMinutes => 'quota_minutes',
  AssistFlowEdit_Change.schedule => 'schedule',
  AssistFlowEdit_Change.addTarget => 'add_target',
  AssistFlowEdit_Change.removeTarget => 'remove_target',
  AssistFlowEdit_Change.action => 'action',
  AssistFlowEdit_Change.notSet => '',
};

Never _invalid(String message) => throw FormatException(message);
Never _ambiguous() =>
    _invalid('This change does not map unambiguously to the saved rule.');
Never _noChange() => _invalid('The proposal does not change the rule.');
