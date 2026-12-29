part of 'rule_assistant_edits.dart';

/// A bounded allowlist projection. Never serialize the editor model or policy.
String assistantDraftContext({BasicRuleModel? basic, RuleFlowGraph? graph}) =>
    _projection(basic, graph).json;

/// Formats [graph] as bounded Lock-In Flow DSL for the rule assistant,
/// excluding private local domains so they never leave the device.
String assistantCurrentDsl(RuleFlowGraph graph) {
  final sanitizedNodes = [
    for (final n in graph.nodes)
      if (n.kind == FlowNodeKind.appOrSite) _sanitizeDetectNodeForDsl(n) else n,
  ];
  final sanitized = graph.copyWith(
    nodes: sanitizedNodes,
    exceptions: [
      for (final t in graph.exceptions)
        if (!_isPrivateHost(t)) t,
    ],
  );
  final dsl = formatFlowDsl(sanitized).trim();
  if (utf8.encode(dsl).length > 16 * 1024) return '';
  return dsl;
}

bool _isPrivateHost(BasicTargetItem t) =>
    t.kind == 'host' &&
    _privateDomains.contains(t.id.toLowerCase().split('.').last);

FlowNode _sanitizeDetectNodeForDsl(FlowNode node) {
  final targets = _nodeTargets(node);
  final publicTargets = [
    for (final t in targets)
      if (!_isPrivateHost(t)) t,
  ];
  if (publicTargets.length == targets.length) return node;
  return node.copyWith(
    targets: [for (final t in publicTargets) t.label],
    params: {...node.params, ..._targetParams(node, publicTargets)},
  );
}

({String json, Set<Object?> handles}) _projection(
  BasicRuleModel? basic,
  RuleFlowGraph? graph,
) {
  if (basic != null && graph != null) _invalid('Choose one editor mode.');
  final model = basic ?? const BasicRuleModel();
  final title = graph?.title ?? model.title;
  final handles = <Map<String, Object?>>[
    {
      'handle': _rule,
      'title': String.fromCharCodes(title.runes.take(120)),
      'supported_changes': graph == null ? _basicChanges(model) : ['title'],
      if (graph == null) ...{
        'when': model.whenKind.name,
        'action': _basicAction(model.action) ?? 'other',
        'targets': _projectTargets(model.targets),
        'companion_kinds': [
          for (final n in model.companionConditions.take(16)) n.kind.name,
        ],
        if (model.whenKind == BasicWhenKind.window)
          'schedule': _schedule(
            model.startMinute,
            model.endMinute,
            model.days,
          ).json,
        if (_isQuota(model) && model.quotaMetric == 'minutes')
          'quota_minutes': model.limitMinutes,
        if (_isQuota(model) && model.quotaMetric == 'minutes')
          'quota_window': _windowName(model.quotaWindow),
      },
    },
  ];
  final connections = <Map<String, String>>[];
  if (graph != null) {
    final counts = <String, int>{};
    for (final node in graph.nodes) {
      counts.update(node.id, (count) => count + 1, ifAbsent: () => 1);
    }
    for (final n in graph.nodes) {
      final changes = _nodeChanges(n, graph);
      if (!_validHandle(n.id) || counts[n.id] != 1) continue;
      final entry = <String, Object?>{
        'handle': n.id,
        'kind': n.kind.name,
        'supported_changes': changes,
        if (changes.contains('quota_minutes')) ...{
          'quota_minutes': _quotaValue(n),
          'quota_window': _windowName(n.params['window']),
          'quota_direction': n.params['direction'] == 'goal' ? 'goal' : 'limit',
        },
        if (changes.contains('schedule')) 'schedule': _nodeSchedule(n).json,
        if (changes.contains('action')) 'action': _nodeAction(n),
        if (changes.contains('add_target'))
          'targets': _projectTargets(_nodeTargets(n)),
      };
      handles.add(entry);
      if (utf8.encode(_context(graph, handles, connections)).length >
          _limitContextBytes - 4096) {
        handles.removeLast();
        break;
      }
    }
    final included = {for (final item in handles) item['handle']};
    for (final edge in graph.edges) {
      if (edge.fromId == _rule ||
          edge.toId == _rule ||
          !included.contains(edge.fromId) ||
          !included.contains(edge.toId)) {
        continue;
      }
      connections.add({
        'from': edge.fromId,
        'to': edge.toId,
        'kind': edge.kind.name,
      });
      if (utf8.encode(_context(graph, handles, connections)).length >
          _limitContextBytes) {
        connections.removeLast();
        break;
      }
    }
  }
  return (
    json: _context(graph, handles, connections),
    handles: {for (final item in handles) item['handle']},
  );
}

String _context(
  RuleFlowGraph? graph,
  List<Map<String, Object?>> handles,
  List<Map<String, String>> connections,
) => jsonEncode({
  'mode': graph == null ? 'basic' : 'advanced',
  'handles': handles,
  if (graph != null) 'connections': connections,
});

List<Map<String, String>> _projectTargets(List<BasicTargetItem> targets) => [
  for (final t
      in targets
          .where(
            (t) =>
                _simpleTarget(t) &&
                (t.kind != 'host' ||
                    !_privateDomains.contains(
                      t.id.toLowerCase().split('.').last,
                    )),
          )
          .take(16))
    {'kind': t.kind, 'key': t.id},
];

bool _isQuota(BasicRuleModel m) =>
    m.whenKind == BasicWhenKind.limit || m.whenKind == BasicWhenKind.goal;

String _basicWhenLabel(BasicRuleModel m) =>
    m.whenKind == BasicWhenKind.window ? m.formattedWindow : 'Always';

String? _basicAction(BasicActionKind action) => switch (action) {
  BasicActionKind.blockScreen => 'block',
  BasicActionKind.closeApp => 'close',
  _ => null,
};

bool _isBlankWindow(BasicRuleModel m) =>
    m.whenKind == BasicWhenKind.window &&
    m.title.trim().isEmpty &&
    m.targets.isEmpty &&
    m.startMinute == 1260 &&
    m.endMinute == 420 &&
    _same(m.days, _allDays) &&
    m.windowSummary.isEmpty &&
    m.companionConditions.isEmpty &&
    !m.everythingMode &&
    !m.screenWatch &&
    m.keywords.isEmpty;

List<String> _basicChanges(BasicRuleModel m, {bool? blank}) => [
  'title',
  if (!m.everythingMode) ..._targetChanges,
  if (m.whenKind == BasicWhenKind.always || m.whenKind == BasicWhenKind.window)
    'schedule',
  if (m.whenKind == BasicWhenKind.always ||
      (_isQuota(m) && m.quotaMetric == 'minutes') ||
      (blank ?? (m.id.isEmpty && _isBlankWindow(m))))
    'quota_minutes',
  if (_basicAction(m.action) != null) 'action',
];

bool _validHandle(String id) => id != _rule && _handleShape.hasMatch(id);

List<String> _nodeChanges(FlowNode n, RuleFlowGraph g) {
  if (!_validHandle(n.id)) return const [];
  return switch (n.kind) {
    FlowNodeKind.appOrSite
        when n.category == FlowNodeCategory.detect &&
            !g.domainAllowlistMode &&
            !g.nodes.any((node) => node.params['everythingMode'] == true) &&
            (n.targets.isEmpty ||
                n.params['targetMeta'] is List ||
                n.params['targetIds'] is List) =>
      _targetChanges,
    FlowNodeKind.usageQuota
        when (n.category == FlowNodeCategory.detect ||
                n.category == FlowNodeCategory.condition) &&
            (n.params['metric'] == null || n.params['metric'] == 'minutes') =>
      const ['quota_minutes'],
    FlowNodeKind.schedule
        when n.category == FlowNodeCategory.condition &&
            (n.params['windows'] is! List ||
                (n.params['windows'] as List).length <= 1) =>
      const ['schedule'],
    FlowNodeKind.blockScreen || FlowNodeKind.closeApp
        when n.category == FlowNodeCategory.punish =>
      const ['action'],
    _ => const [],
  };
}

String _nodeAction(FlowNode n) =>
    n.kind == FlowNodeKind.closeApp ? 'close' : 'block';

String _actionTitle(FlowNode n, {required bool close}) =>
    close && const {'Block', 'Block Screen', 'Block Apps'}.contains(n.title)
    ? 'Close App'
    : !close && const {'Close', 'Close App', 'Close Apps'}.contains(n.title)
    ? 'Block Apps'
    : n.title;

int _quotaValue(FlowNode n) => (n.params['limitMinutes'] as int?) ?? 30;
String _windowName(Object? value) => switch (value) {
  'hour' => 'hour',
  'rolling' => 'rolling',
  _ => 'day',
};

class _Schedule {
  const _Schedule(this.start, this.end, this.days);

  final int start;
  final int end;
  final Set<int> days;

  String get label =>
      '${minuteLabel(start)} – ${minuteLabel(end)} (${daySpan(days)})';
  Map<String, Object?> get json => {
    'start_minute': start,
    'end_minute': end,
    'weekdays': days.length == 7
        ? []
        : [for (final i in days.toList()..sort()) i + 1],
  };
}

_Schedule _schedule(int start, int end, Set<int> days) =>
    _Schedule(start, end, days.isEmpty ? _allDays : days);

_Schedule _nodeSchedule(FlowNode n) {
  final raw = n.params['windows'];
  final first = raw is List ? raw.firstOrNull : null;
  final source = first is Map ? first : n.params;
  return _schedule(
    (source['startMinute'] as int?) ?? 1260,
    (source['endMinute'] as int?) ?? 420,
    (source['days'] as List?)?.cast<int>().toSet() ?? _allDays,
  );
}

_Schedule _readSchedule(AssistFlowSchedule s) {
  if (s.startMinute < 0 ||
      s.startMinute > 1439 ||
      s.endMinute < 1 ||
      s.endMinute > 1440 ||
      s.weekdays.any((d) => d < 1 || d > 7) ||
      s.weekdays.toSet().length != s.weekdays.length) {
    _invalid('Use valid schedule times and distinct weekdays from 1 to 7.');
  }
  return _schedule(s.startMinute, s.endMinute, {
    for (final d in s.weekdays) d - 1,
  });
}

bool _validKey(String kind, String key) {
  if (key.length > 253 || key.isEmpty || _control.hasMatch(key)) return false;
  if (kind == 'app') return _appKey.hasMatch(key) && !key.contains('..');
  if (kind != 'host') return false;
  final parts = key.toLowerCase().split('.');
  return parts.length >= 2 &&
      parts.every(_hostLabel.hasMatch) &&
      _hostSuffix.hasMatch(parts.last);
}

bool _simpleTarget(BasicTargetItem target) =>
    !target.inAppBlocking &&
    _validKey(target.kind, target.id) &&
    (target.extensionId == null ||
        target.extensionId!.isEmpty ||
        target.extensionId == (target.kind == 'host' ? _web : _apps));

BasicTargetItem _readTarget(AssistFlowTarget t) {
  final kind = switch (t.kind) {
    AssistFlowTargetKind.ASSIST_FLOW_TARGET_KIND_APP => 'app',
    AssistFlowTargetKind.ASSIST_FLOW_TARGET_KIND_HOST => 'host',
    _ => _invalid('Choose an app package or website hostname.'),
  };
  final key = kind == 'host' ? t.key.trim().toLowerCase() : t.key.trim();
  if (!_validKey(kind, key)) {
    _invalid('Use an app package or a bare website hostname.');
  }
  return BasicTargetItem(
    id: key,
    label: key,
    kind: kind,
    extensionId: kind == 'host' ? _web : _apps,
  );
}

List<BasicTargetItem> _nodeTargets(FlowNode n) =>
    targetMetaFromParams(n.params, fallbackLabels: n.targets);

bool _targetMatches(String kind, String key, BasicTargetItem target) =>
    kind == target.kind &&
    (kind == 'host' ? key.toLowerCase() : key) == target.id;

List<BasicTargetItem> _editTargets(
  List<BasicTargetItem> existing,
  BasicTargetItem t, {
  required bool adding,
}) {
  final matches = existing
      .where((item) => _targetMatches(item.kind, item.id, t))
      .toList();
  if (adding) {
    if (matches.isNotEmpty) {
      _invalid('That target is already on this rule block.');
    }
    return [...existing, t];
  }
  if (matches.length != 1 || !_simpleTarget(matches.single)) {
    _invalid(
      'That app or hostname is not an unambiguous target of this block.',
    );
  }
  return existing.where((item) => !identical(item, matches.single)).toList();
}

Map<String, Object?> _targetParams(
  FlowNode node,
  List<BasicTargetItem> targets,
) {
  final params = targetMetaParams(targets);
  final prior = node.params['targetMeta'];
  if (prior is List) {
    params['targetMeta'] = [
      for (final raw in params['targetMeta'] as List<Map<String, Object?>>)
        prior
                .whereType<Map<Object?, Object?>>()
                .where(
                  (m) =>
                      m['id'] == raw['id'] &&
                      (m['kind'] ?? 'app') == raw['kind'],
                )
                .firstOrNull ??
            raw,
    ];
  }
  return params;
}
