import '../models/rule_flow_node.dart';

/// Immutable AST nodes for the Lock-In Flow DSL (`.lfl`).
class DslFlowAst {
  const DslFlowAst({
    this.id,
    required this.title,
    this.enabled = true,
    this.profile = '',
    this.deviceScopeMode = 'all',
    this.deviceScopeIds = const [],
    this.exceptions = const [],
    this.domainAllowlist = false,
    this.dnsBlock = true,
    this.missingInputPolicy = 'unspecified',
    this.missingInputMaxAgeMs = 0,
    this.notifyBuddy = false,
    this.explanationHeadline = '',
    this.explanationDetail = '',
    this.explanationNext = '',
    this.detects = const [],
    this.when,
    this.branches = const [],
  });

  final String? id;
  final String title;
  final bool enabled;
  final String profile;
  final String deviceScopeMode;
  final List<String> deviceScopeIds;
  final List<DslTargetAst> exceptions;
  final bool domainAllowlist;
  final bool dnsBlock;
  final String missingInputPolicy;
  final int missingInputMaxAgeMs;
  final bool notifyBuddy;
  final String explanationHeadline;
  final String explanationDetail;
  final String explanationNext;
  final List<DslDetectAst> detects;
  final DslExprAst? when;
  final List<DslThenBranchAst> branches;
}

class DslTargetAst {
  const DslTargetAst({
    required this.kind,
    required this.key,
    required this.label,
    this.extensionId,
    this.surfaces = const [],
  });

  final String kind;
  final String key;
  final String label;
  final String? extensionId;
  final List<String> surfaces;
}

sealed class DslDetectAst {
  const DslDetectAst();
}

class DslDetectTargets extends DslDetectAst {
  const DslDetectTargets(this.targets);
  final List<DslTargetAst> targets;
}

class DslDetectEveryApp extends DslDetectAst {
  const DslDetectEveryApp();
}

class DslDetectQuota extends DslDetectAst {
  const DslDetectQuota({
    required this.isGoal,
    required this.limit,
    required this.metric,
    required this.window,
    required this.rollingMinutes,
    this.perApp = false,
    this.countMedia = false,
    this.targets = const [],
    this.counted = const [],
  });

  final bool isGoal;
  final int limit;
  final String metric;
  final String window;
  final int rollingMinutes;
  final bool perApp;
  final bool countMedia;
  final List<DslTargetAst> targets;
  final List<DslTargetAst> counted;
}

class DslDetectVision extends DslDetectAst {
  const DslDetectVision({
    required this.categories,
    this.sampleMs = 0,
    this.settleMs = 200,
    this.marqo,
    this.freepik,
  });

  final List<String> categories;
  final int sampleMs;
  final int settleMs;
  final double? marqo;
  final double? freepik;
}

class DslDetectKeywords extends DslDetectAst {
  const DslDetectKeywords({
    required this.words,
    this.smartFilter = false,
    this.scope = 'allExceptExempt',
    this.scanPackages = const [],
    this.exemptPackages = const [],
  });

  final List<String> words;
  final bool smartFilter;
  final String scope;
  final List<String> scanPackages;
  final List<String> exemptPackages;
}

sealed class DslExprAst {
  const DslExprAst();
}

class DslExprAnd extends DslExprAst {
  const DslExprAnd(this.items);
  final List<DslExprAst> items;
}

class DslExprOr extends DslExprAst {
  const DslExprOr(this.items);
  final List<DslExprAst> items;
}

class DslExprNot extends DslExprAst {
  const DslExprNot(this.inner);
  final DslExprAst inner;
}

class DslExprCall extends DslExprAst {
  const DslExprCall({
    required this.name,
    required this.args,
    required this.line,
    required this.column,
    required this.offset,
    required this.length,
  });

  final String name;
  final List<DslArgAst> args;
  final int line;
  final int column;
  final int offset;
  final int length;
}

class DslArgAst {
  const DslArgAst({this.name, required this.value});
  final String? name;
  final Object? value;
}

class DslTimeRangeVal {
  const DslTimeRangeVal(this.startMinute, this.endMinute);
  final int startMinute;
  final int endMinute;
}

class DslDurationVal {
  const DslDurationVal(this.ms);
  final int ms;
}

class DslPercentVal {
  const DslPercentVal(this.percent);
  final int percent;
}

class DslNestedCallVal {
  const DslNestedCallVal(this.name, this.args);
  final String name;
  final List<DslArgAst> args;
}

class DslThenBranchAst {
  const DslThenBranchAst({
    this.title,
    this.when,
    required this.kind,
    this.matchDetected = true,
    this.targets = const [],
    this.duration = const PunishmentDuration.whileTriggered(),
    this.clearWhen,
    this.redirectTarget,
    this.alarmConfig,
    this.stopMedia = false,
    this.abandonAudioFocus = false,
    this.disableNotifications = false,
    this.notifyBuddy = false,
    this.instead = '',
    this.params = const {},
  });

  final String? title;
  final DslExprAst? when;
  final FlowNodeKind kind;
  final bool matchDetected;
  final List<DslTargetAst> targets;
  final PunishmentDuration duration;
  final DslExprAst? clearWhen;
  final DslTargetAst? redirectTarget;
  final AlarmAudioConfig? alarmConfig;
  final bool stopMedia;
  final bool abandonAudioFocus;
  final bool disableNotifications;
  final bool notifyBuddy;
  final String instead;
  final Map<String, Object?> params;
}
