import 'dart:typed_data';

import '../../minute_label.dart';
import 'rule_flow_node.dart';
import 'site_list_label.dart';

/// When mode in [BasicRuleModel].
enum BasicWhenKind { always, window, limit, goal, cooldown }

/// Primary action available in Basic Mode.
enum BasicActionKind {
  blockScreen,
  closeApp,
  redirect,
  ringAlarm,
  mindfulPause,
  suspendApp,
  warnNotify,
}

/// Target item inside Basic Mode (app, website, list, or social app with inline surfaces).
class BasicTargetItem {
  const BasicTargetItem({
    required this.id,
    required this.label,
    this.kind = 'app',
    this.subtitle = '',
    this.availableSurfaces = const [],
    this.selectedSurfaces = const [],
    bool inAppBlocking = false,
    this.badgeColor,
    this.extensionId,
    this.iconBytes,
    this.platformLabel = '',
    this.suspectedNsfw = false,
    // The public name stays `inAppBlocking` while selected surfaces force it on.
    // ignore: prefer_initializing_formals
  }) : _inAppBlocking = inAppBlocking;

  final String id;
  final String label;

  /// `app`, `host`, `list`, `app_list`, `surface`, or `everything`.
  final String kind;
  final String subtitle;
  final List<String> availableSurfaces;
  final List<String> selectedSurfaces;

  /// True when the user is choosing surfaces instead of blocking the whole app.
  ///
  /// Any selected surface forces this on, so a picked surface cannot be saved
  /// as a silent whole-app target.
  bool get inAppBlocking => _inAppBlocking || selectedSurfaces.isNotEmpty;

  /// A whole app, not a website, list, or in-app surface.
  ///
  /// Under Every App these stay open. Lock-In and system Settings stay open too.
  bool get wholeApp => !inAppBlocking && (kind.isEmpty || kind == 'app');
  final bool _inAppBlocking;
  final int? badgeColor;
  final String? extensionId;
  final Uint8List? iconBytes;
  final String platformLabel;
  final bool suspectedNsfw;

  BasicTargetItem copyWith({
    String? id,
    String? label,
    String? kind,
    String? subtitle,
    List<String>? availableSurfaces,
    List<String>? selectedSurfaces,
    bool? inAppBlocking,
    int? badgeColor,
    String? extensionId,
    Uint8List? iconBytes,
    bool clearIconBytes = false,
    String? platformLabel,
    bool? suspectedNsfw,
  }) {
    return BasicTargetItem(
      id: id ?? this.id,
      label: label ?? this.label,
      kind: kind ?? this.kind,
      subtitle: subtitle ?? this.subtitle,
      availableSurfaces: availableSurfaces ?? this.availableSurfaces,
      selectedSurfaces: selectedSurfaces ?? this.selectedSurfaces,
      inAppBlocking: inAppBlocking ?? _inAppBlocking,
      badgeColor: badgeColor ?? this.badgeColor,
      extensionId: extensionId ?? this.extensionId,
      iconBytes: clearIconBytes ? null : (iconBytes ?? this.iconBytes),
      platformLabel: platformLabel ?? this.platformLabel,
      suspectedNsfw: suspectedNsfw ?? this.suspectedNsfw,
    );
  }
}

/// Title-cases a surface key such as `comments` or `home_feed`.
String surfaceDisplayLabel(String raw) {
  final trimmed = raw.trim();
  if (trimmed.isEmpty) return trimmed;
  if (trimmed.contains(' ') || trimmed != trimmed.toLowerCase()) return trimmed;
  return trimmed
      .split('_')
      .where((part) => part.isNotEmpty)
      .map((part) => '${part[0].toUpperCase()}${part.substring(1)}')
      .join(' ');
}

/// Clean single-rule view model powering `BasicRuleEditorScreen`.
class BasicRuleModel {
  const BasicRuleModel({
    this.id = '',
    this.title = '',
    this.enabled = true,
    this.targets = const [],
    this.everythingMode = false,
    this.screenWatch = false,
    this.visionCategories = const {'adult'},
    this.keywords = const [],
    this.smartFilter = false,
    this.keywordScanScope = 'allExceptExempt',
    this.keywordScanPackages = const [],
    this.keywordExemptPackages = const [],
    this.whenKind = BasicWhenKind.window,
    this.startMinute = 21 * 60,
    this.endMinute = 7 * 60,
    this.days = const {0, 1, 2, 3, 4, 5, 6},
    this.windowSummary = '',
    this.limitMinutes = 30,
    this.quotaMetric = 'minutes',
    this.quotaWindow = 'day',
    this.rollingMinutes = 60,
    this.countMedia = false,
    this.perApp = false,
    this.countedTargets = const [],
    this.useMinutes = 20,
    this.restMinutes = 10,
    this.companionConditions = const [],
    this.action = BasicActionKind.blockScreen,
    this.redirectTarget,
    this.duration = const PunishmentDuration.minutes(15),
    this.pauseSeconds = 15,
    this.stopMedia = false,
    this.abandonAudioFocus = false,
    this.disableNotifications = false,
    this.alarmConfig = const AlarmAudioConfig(),
    this.alarmClearRule = 'Condition is satisfied',
    this.intention = '',
    this.notifyBuddy = true,
    this.escalationAction,
    this.escalationAfterHits = 3,
    this.profileId = '',
  });

  final String id;
  final String title;
  final bool enabled;

  /// Optional when [action] is [BasicActionKind.ringAlarm] or when [screenWatch] / [everythingMode] is on.
  final List<BasicTargetItem> targets;

  final bool everythingMode;
  final bool screenWatch;
  final Set<String> visionCategories;
  final List<String> keywords;

  /// Only the browser extension can hide an isolated match instead of blocking.
  final bool smartFilter;

  /// Edited in Advanced. Keep the scope with the list across mode switches.
  final String keywordScanScope;
  final List<String> keywordScanPackages;
  final List<String> keywordExemptPackages;
  final BasicWhenKind whenKind;
  final int startMinute;
  final int endMinute;
  final Set<int> days;
  final String windowSummary;
  final int limitMinutes;

  /// `minutes` or `opens`. Goal is always minutes.
  final String quotaMetric;

  /// `day`, `hour`, or `rolling`.
  final String quotaWindow;
  final int rollingMinutes;

  /// Background audio or video counts toward a time limit or goal.
  final bool countMedia;

  /// Each target gets its own copy of the amount. Day window only.
  final bool perApp;

  /// Apps whose usage finishes a goal. Empty counts the rule's own targets.
  final List<BasicTargetItem> countedTargets;
  final int useMinutes;
  final int restMinutes;

  /// Installed-extension conditions attached directly to this rule (no fine-tuning dump).
  final List<FlowNode> companionConditions;
  final BasicActionKind action;
  final RedirectTarget? redirectTarget;
  final PunishmentDuration duration;
  final int pauseSeconds;
  final bool stopMedia;
  final bool abandonAudioFocus;
  final bool disableNotifications;
  final AlarmAudioConfig alarmConfig;
  final String alarmClearRule;
  final String intention;
  final bool notifyBuddy;
  final BasicActionKind? escalationAction;
  final int escalationAfterHits;
  final String profileId;

  bool get targetsOptional =>
      action == BasicActionKind.ringAlarm ||
      screenWatch ||
      everythingMode ||
      keywords.isNotEmpty;

  String get formattedWindow => windowSummary.isNotEmpty
      ? windowSummary
      : '${minuteLabel(startMinute)} – ${minuteLabel(endMinute)}';

  String get plainEnglishSummary {
    final actionVerb = switch (action) {
      BasicActionKind.blockScreen => 'Blocks',
      BasicActionKind.closeApp => 'Closes',
      BasicActionKind.redirect =>
        redirectTarget != null
            ? 'Redirects to ${redirectTarget!.label} from'
            : 'Redirects',
      BasicActionKind.ringAlarm => 'Rings alarm',
      BasicActionKind.mindfulPause => 'Pauses (${pauseSeconds}s)',
      BasicActionKind.suspendApp => 'Suspends',
      BasicActionKind.warnNotify => 'Warns on',
    };
    final targetText = _targetSummary();
    final whenText = switch (whenKind) {
      BasicWhenKind.always => 'always',
      BasicWhenKind.window => 'during $formattedWindow',
      BasicWhenKind.limit => _limitPhrase,
      BasicWhenKind.goal => _goalPhrase,
      BasicWhenKind.cooldown => 'for ${restMinutes}m after ${useMinutes}m use',
    };
    final compText = companionConditions.isEmpty
        ? ''
        : ' while ${companionConditions.map((c) {
            final s = c.summary.trim().toLowerCase();
            final cleaned = s.startsWith('while ') ? s.substring(6) : s;
            return '${c.title} $cleaned';
          }).join(' and ')}';
    if (action == BasicActionKind.ringAlarm && targetText.isEmpty) {
      return '$actionVerb $whenText$compText until ${alarmClearRule.toLowerCase()}.';
    }
    if (action == BasicActionKind.ringAlarm) {
      return 'Rings alarm on $targetText $whenText$compText.';
    }
    final who = targetText.isEmpty ? 'selected apps' : targetText;
    return '$actionVerb $who $whenText$compText.';
  }

  String get _quotaSpan => switch (quotaWindow) {
    'hour' => 'an hour',
    'rolling' => 'in a ${rollingMinutes.clamp(15, 360)}m rolling window',
    _ => 'a day',
  };

  String get _limitPhrase => quotaMetric == 'opens'
      ? 'after $limitMinutes ${limitMinutes == 1 ? 'open' : 'opens'} $_quotaSpan'
      : 'after $limitMinutes min $_quotaSpan';

  String get _goalPhrase {
    final names = _dedupeDisplayNames([
      for (final target in countedTargets) target.label,
    ]).join(', ');
    final who = names.isEmpty ? '' : ' in $names';
    return 'until $limitMinutes min$who $_quotaSpan';
  }

  /// Secondary line for a usage-quota block on the flow canvas.
  String get quotaNodeSummary =>
      whenKind == BasicWhenKind.goal ? _goalPhrase : _limitPhrase;

  String _targetSummary() {
    final parts = <String>[];
    if (everythingMode) {
      final leftOut = _dedupeDisplayNames([
        for (final target in targets)
          if (target.wholeApp) target.label,
      ]);
      parts.add(
        leftOut.isEmpty
            ? 'Every app'
            : 'Every app except ${leftOut.join(', ')}',
      );
    }
    final targetNames = <String>[];
    for (final t in targets) {
      if (everythingMode && t.wholeApp) continue;
      if (t.inAppBlocking && t.selectedSurfaces.isNotEmpty) {
        final names = _dedupeDisplayNames(
          t.selectedSurfaces.map(surfaceDisplayLabel),
        ).join(', ');
        targetNames.add('${t.label} ($names)');
      } else {
        targetNames.add(
          targetDisplayName(
            kind: t.kind,
            id: t.id,
            label: t.label,
            extensionId: t.extensionId,
          ),
        );
      }
    }
    parts.addAll(_dedupeDisplayNames(targetNames));
    if (screenWatch) parts.add('Screen check');
    if (keywords.isNotEmpty) {
      parts.add(
        keywords.length == 1
            ? 'keyword "${keywords.first}"'
            : '${keywords.length} keywords',
      );
    }
    return parts.join(', ');
  }

  static List<String> _dedupeDisplayNames(Iterable<String> names) {
    final seen = <String>{};
    final out = <String>[];
    for (final raw in names) {
      final trimmed = raw.trim();
      if (trimmed.isNotEmpty && seen.add(trimmed.toLowerCase())) {
        out.add(trimmed);
      }
    }
    return out;
  }

  BasicRuleModel copyWith({
    String? id,
    String? title,
    bool? enabled,
    List<BasicTargetItem>? targets,
    bool? everythingMode,
    bool? screenWatch,
    Set<String>? visionCategories,
    List<String>? keywords,
    bool? smartFilter,
    String? keywordScanScope,
    List<String>? keywordScanPackages,
    List<String>? keywordExemptPackages,
    BasicWhenKind? whenKind,
    int? startMinute,
    int? endMinute,
    Set<int>? days,
    String? windowSummary,
    int? limitMinutes,
    String? quotaMetric,
    String? quotaWindow,
    int? rollingMinutes,
    bool? countMedia,
    bool? perApp,
    List<BasicTargetItem>? countedTargets,
    int? useMinutes,
    int? restMinutes,
    List<FlowNode>? companionConditions,
    BasicActionKind? action,
    RedirectTarget? redirectTarget,
    bool clearRedirectTarget = false,
    PunishmentDuration? duration,
    int? pauseSeconds,
    bool? stopMedia,
    bool? abandonAudioFocus,
    bool? disableNotifications,
    AlarmAudioConfig? alarmConfig,
    String? alarmClearRule,
    String? intention,
    bool? notifyBuddy,
    BasicActionKind? escalationAction,
    bool clearEscalation = false,
    int? escalationAfterHits,
    String? profileId,
  }) {
    return BasicRuleModel(
      id: id ?? this.id,
      title: title ?? this.title,
      enabled: enabled ?? this.enabled,
      targets: targets ?? this.targets,
      everythingMode: everythingMode ?? this.everythingMode,
      screenWatch: screenWatch ?? this.screenWatch,
      visionCategories: visionCategories ?? this.visionCategories,
      keywords: keywords ?? this.keywords,
      smartFilter: smartFilter ?? this.smartFilter,
      keywordScanScope: keywordScanScope ?? this.keywordScanScope,
      keywordScanPackages: keywordScanPackages ?? this.keywordScanPackages,
      keywordExemptPackages:
          keywordExemptPackages ?? this.keywordExemptPackages,
      whenKind: whenKind ?? this.whenKind,
      startMinute: startMinute ?? this.startMinute,
      endMinute: endMinute ?? this.endMinute,
      days: days ?? this.days,
      windowSummary: windowSummary ?? this.windowSummary,
      limitMinutes: limitMinutes ?? this.limitMinutes,
      quotaMetric: quotaMetric ?? this.quotaMetric,
      quotaWindow: quotaWindow ?? this.quotaWindow,
      rollingMinutes: rollingMinutes ?? this.rollingMinutes,
      countMedia: countMedia ?? this.countMedia,
      perApp: perApp ?? this.perApp,
      countedTargets: countedTargets ?? this.countedTargets,
      useMinutes: useMinutes ?? this.useMinutes,
      restMinutes: restMinutes ?? this.restMinutes,
      companionConditions: companionConditions ?? this.companionConditions,
      action: action ?? this.action,
      redirectTarget: clearRedirectTarget
          ? null
          : (redirectTarget ?? this.redirectTarget),
      duration: duration ?? this.duration,
      pauseSeconds: pauseSeconds ?? this.pauseSeconds,
      stopMedia: stopMedia ?? this.stopMedia,
      abandonAudioFocus: abandonAudioFocus ?? this.abandonAudioFocus,
      disableNotifications: disableNotifications ?? this.disableNotifications,
      alarmConfig: alarmConfig ?? this.alarmConfig,
      alarmClearRule: alarmClearRule ?? this.alarmClearRule,
      intention: intention ?? this.intention,
      notifyBuddy: notifyBuddy ?? this.notifyBuddy,
      escalationAction: clearEscalation
          ? null
          : (escalationAction ?? this.escalationAction),
      escalationAfterHits: escalationAfterHits ?? this.escalationAfterHits,
      profileId: profileId ?? this.profileId,
    );
  }
}

/// Apps-to-count list stored on a usage-quota flow node.
List<BasicTargetItem> countedTargetsFromParams(Map<String, Object?> params) {
  final ids = _paramStrings(params['countedIds']);
  final labels = _paramStrings(params['countedLabels']);
  final kinds = _paramStrings(params['countedKinds']);
  final extensions = _paramStrings(params['countedExtensions']);
  return [
    for (var i = 0; i < ids.length; i++)
      BasicTargetItem(
        id: ids[i],
        label: i < labels.length && labels[i].isNotEmpty ? labels[i] : ids[i],
        kind: i < kinds.length && kinds[i].isNotEmpty ? kinds[i] : 'app',
        extensionId: i < extensions.length && extensions[i].isNotEmpty
            ? extensions[i]
            : null,
      ),
  ];
}

/// Writes [targets] into the keys [countedTargetsFromParams] reads.
Map<String, Object?> countedTargetParams(List<BasicTargetItem> targets) => {
  'countedIds': [for (final target in targets) target.id],
  'countedLabels': [for (final target in targets) target.label],
  'countedKinds': [for (final target in targets) target.kind],
  'countedExtensions': [for (final target in targets) target.extensionId ?? ''],
};

/// Full target metadata stored on a flow detect or punish node so `kind`,
/// `extensionId`, and social surfaces round-trip without guessing.
List<BasicTargetItem> targetMetaFromParams(
  Map<String, Object?> params, {
  List<String> fallbackLabels = const [],
}) {
  final raw = params['targetMeta'];
  if (raw is List && raw.isNotEmpty) {
    final out = <BasicTargetItem>[];
    for (final item in raw) {
      if (item is! Map) continue;
      final id = '${item['id'] ?? ''}';
      final label = '${item['label'] ?? id}';
      if (id.isEmpty && label.isEmpty) continue;
      final kind = '${item['kind'] ?? 'app'}';
      final ext = '${item['extensionId'] ?? ''}';
      final surfaces = _paramStrings(item['surfaces']);
      final inApp = item['inApp'] == true || surfaces.isNotEmpty;
      out.add(
        BasicTargetItem(
          id: id.isNotEmpty ? id : label,
          label: label.isNotEmpty ? label : id,
          kind: kind.isNotEmpty ? kind : 'app',
          extensionId: ext.isNotEmpty ? ext : null,
          selectedSurfaces: surfaces,
          inAppBlocking: inApp,
        ),
      );
    }
    if (out.isNotEmpty) return out;
  }
  final ids = _paramStrings(params['targetIds']);
  final exts = _paramStrings(params['targetExtensions']);
  final kinds = _paramStrings(params['targetKinds']);
  final count = fallbackLabels.isNotEmpty ? fallbackLabels.length : ids.length;
  return [
    for (var i = 0; i < count; i++)
      BasicTargetItem(
        id: i < ids.length && ids[i].isNotEmpty
            ? ids[i]
            : (i < fallbackLabels.length ? fallbackLabels[i] : ''),
        label: i < fallbackLabels.length && fallbackLabels[i].isNotEmpty
            ? fallbackLabels[i]
            : (i < ids.length ? ids[i] : ''),
        kind: i < kinds.length && kinds[i].isNotEmpty ? kinds[i] : 'app',
        extensionId: i < exts.length && exts[i].isNotEmpty ? exts[i] : null,
      ),
  ];
}

/// Writes [targets] into `targetMeta` + backwards-compatible `targetIds`.
Map<String, Object?> targetMetaParams(List<BasicTargetItem> targets) => {
  'targetIds': [for (final t in targets) t.id],
  'targetKinds': [for (final t in targets) t.kind],
  'targetExtensions': [for (final t in targets) t.extensionId ?? ''],
  'targetMeta': [
    for (final t in targets)
      {
        'id': t.id,
        'label': t.label,
        'kind': t.kind,
        'extensionId': t.extensionId ?? '',
        'surfaces': t.selectedSurfaces,
        'inApp': t.inAppBlocking,
      },
  ],
};

List<String> _paramStrings(Object? raw) {
  if (raw is! List) return const [];
  return [for (final item in raw) '$item'];
}
