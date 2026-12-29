import 'package:lockin_proto/lockin_proto.dart';

import 'health_connect_section.dart';
import 'context_draft.dart';
import 'rule_signal.dart';
import 'rule_target.dart';

/// Editable rule. The screen owns the copy the user is changing.
class RuleDraft {
  const RuleDraft({
    this.id = '',
    this.title = '',
    this.targets = const [],
    this.when = 1,
    this.days = const {0, 1, 2, 3, 4, 5, 6},
    this.action = 'launch',
    this.pause = false,
    this.buddy = true,
    this.enabled = true,
    this.startMinute = 21 * 60,
    this.endMinute = 7 * 60,
    this.limitMinutes = 20,
    this.pauseSeconds = 15,
    this.summary = '',
    this.tags = const [],
    this.profileId = '',
    this.redirectName = '',
    this.redirectSurfaceKey = '',
    this.redirectExtensionId = '',
    this.socialAppExceptions = const [],
    this.buddyTitle = 'Tell your buddy on a breach',
    this.buddySubtitle = 'Your buddy gets a notice',
    this.profileLine = '',
    this.overlap = '',
    this.pill,
    this.intention = '',
    this.lockoutMinutes = 0,
    this.stopMedia = false,
    this.abandonAudioFocus = false,
    this.laterAction = '',
    this.laterAfter = 3,
    this.useMinutes = 20,
    this.restMinutes = 10,
    this.sampleIntervalMs = 0,
    this.precision = 0,
    this.screenWatch = false,
    this.settleMs = 200,
    this.scrollSampleMs = 800,
    this.skipHashDistance = 0,
    this.ocrMargin = 0.05,
    this.falconsLine,
    this.fiveClassLine,
    this.visionCategories = const {'adult'},
    this.viceCutoff,
    this.visionAppWhitelist = const [],
    this.visionAppBlacklist = const [],
    this.keywords = const [],
    this.keywordScanScope =
        KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT,
    this.keywordScanApps = const [],
    this.keywordExemptApps = const [],
    this.domainExceptions = const [],
    this.domainAllowlistMode = false,
    this.everythingMode = false,
    this.appExclusions = const [],
    this.blockAtDns = true,
    this.suspendPackage = false,
    this.lockoutRestOfDay = false,
    this.lychnikonRoutines = const {},
    this.lychnikonPenaltyEnabled = false,
    this.lychnikonPenaltyDays = 3,
    this.lychnikonFailClosed = false,
    this.healthCalorieChecks = const [],
    this.healthMaxDaysSinceWorkout,
    this.healthFailClosed = false,
    this.wearableWindowMinutes = 60,
    this.wearableMinBpm,
    this.wearableFailClosed = false,
    this.drivingWarnHoldS,
    this.drivingPunishHoldS,
    this.drivingUseCap = true,
    this.drivingUseLimit = true,
    this.drivingFailClosed = false,
    this.calendarGapMinutes,
    this.calendarUnloggedMinutes,
    this.calendarFailClosed = false,
    this.locationPlaceIds = const {},
    this.locationMode = LocationRuleMode.insideAny,
    this.locationDwellMinutes = 30,
    this.locationFailClosed = false,
    this.networkIds = const {},
    this.networkIncludeUnknownWifi = false,
    this.networkIncludeOffline = false,
    this.networkMode = NetworkRuleMode.onAny,
    this.networkFailClosed = false,
    this.bluetoothDeviceIds = const {},
    this.bluetoothMode = BluetoothRuleMode.disconnectedAll,
    this.bluetoothFailClosed = true,
    this.quotaMetric = QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
    this.quotaWindow = QuotaWindow.QUOTA_WINDOW_DAY,
    this.quotaRollingMinutes = 60,
    this.quotaDirection = QuotaDirection.QUOTA_DIRECTION_REACHED,
    this.quotaPool = QuotaPool.QUOTA_POOL_UNSPECIFIED,
    this.quotaCountMedia = false,
    this.goalTargets = const [],
    this.signals = const [],
    this.duplicateQuota = false,
    this.childOrder = const [],
    this.removedChild = -1,
    this.additions = const [],
    this.wrapNotAt = -1,
  });

  final String id;
  final String title;
  final List<RuleTarget> targets;

  /// 0 always, 1 time window, 2 daily limit, 3 cooldown after use.
  final int when;
  final Set<int> days;
  final String action;
  final bool pause;
  final bool buddy;
  final bool enabled;
  final int startMinute;
  final int endMinute;
  final int limitMinutes;
  final int pauseSeconds;
  final String summary;
  final List<String> tags;
  final String profileId;
  final String redirectName;
  final String redirectSurfaceKey;
  final String redirectExtensionId;
  final List<RuleTarget> socialAppExceptions;
  final String buddyTitle;
  final String buddySubtitle;
  final String profileLine;
  final String overlap;
  final String? pill;

  /// What the user will do instead when the rule fires.
  final String intention;

  /// Minutes a block stays up after the gate stops passing. 0 is none.
  final int lockoutMinutes;

  /// Also pause media playback when the block fires.
  final bool stopMedia;

  /// Also abandon audio focus (stronger, affects ducking for other apps).
  final bool abandonAudioFocus;

  /// A later ladder step. Empty means the first action is the only one.
  final String laterAction;

  /// Opens before [laterAction] starts. Counted from the first hit.
  final int laterAfter;

  /// Minutes of use before a cooldown gate passes.
  final int useMinutes;

  /// Minutes the cooldown then holds.
  final int restMinutes;

  /// 0 inherits the screen-watch interval.
  final int sampleIntervalMs;

  /// 0 inherits, 1 is fp16, 2 is fp8 stored and scored as fp16.
  /// The editor does not change this. Download chooses the precision.
  final int precision;

  /// This rule checks the screen of the apps it selects.
  final bool screenWatch;

  final int settleMs;
  final int scrollSampleMs;
  final int skipHashDistance;
  final double ocrMargin;

  /// Falcons nsfw hides at or above this. Null means "use catalog threshold".
  final double? falconsLine;

  /// Five-class hides above this. Null means "use catalog threshold".
  final double? fiveClassLine;

  /// Selected vice category IDs to monitor with vision models.
  final Set<String> visionCategories;

  /// Detection threshold for non-adult vice categories (0..1).
  /// Prefer [ViceCategoryInfo.defaultCutoff] from the session catalog.
  /// Null means "use catalog threshold".
  final double? viceCutoff;

  /// Explicit per-app inclusion filter (apps to monitor).
  final List<String> visionAppWhitelist;

  /// Explicit per-app exclusion filter (apps to bypass).
  final List<String> visionAppBlacklist;

  /// Keyword blocking: terms to match against on-screen text.
  final List<String> keywords;

  /// Where keyword scanning runs. Encoded via [KeywordSelectorParams].
  final KeywordScanScope keywordScanScope;

  /// Apps to scan when scope is [KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY].
  final List<String> keywordScanApps;

  /// Apps exempt from this rule's keyword scan (plus global exempt apps).
  final List<String> keywordExemptApps;

  /// Exempted domains, subdomains, or paths (stored as `host` exceptions).
  final List<RuleTarget> domainExceptions;

  /// Block all supported web origins except allowed domains/exceptions.
  final bool domainAllowlistMode;

  /// The rule applies to every installed app except [appExclusions].
  ///
  /// Lock-In and Settings stay open. Keywords on this rule scan that same set.
  final bool everythingMode;

  /// Apps left out of [everythingMode].
  final List<RuleTarget> appExclusions;

  /// Push host/list selects into VPN DNS. Off keeps browser/WebView only.
  final bool blockAtDns;

  /// Suspend the matched package via Device Owner when the block step fires.
  final bool suspendPackage;

  /// Keep the block/suspension active until the current usage day rolls over.
  final bool lockoutRestOfDay;

  /// Lychnikon routines required by this rule (`morning`, `evening`, `readings`,
  /// `weekday_prayers`, `evening_plains`).
  final Set<String> lychnikonRoutines;

  /// Whether missed Lychnikon routines enforce a multi-day penalty.
  final bool lychnikonPenaltyEnabled;

  /// Number of days (1..14) to lock on a missed Lychnikon routine.
  final int lychnikonPenaltyDays;

  /// Block when Lychnikon data is unavailable (`whenMissing: true`).
  final bool lychnikonFailClosed;

  /// Calorie ranges that block when the reading is outside them.
  final List<CalorieRangeCheck> healthCalorieChecks;

  /// Block when the last workout is this many days ago, or there is none. Null is off.
  final int? healthMaxDaysSinceWorkout;

  /// Block when Health Connect data is unavailable (`whenMissing: true`).
  final bool healthFailClosed;

  /// 15 or 60. Used when [wearableMinBpm] is set.
  final int wearableWindowMinutes;

  /// Block while heart rate in the window stays under this. Null is off.
  final int? wearableMinBpm;

  /// Block when the watch window has no sample (`whenMissing: true`).
  final bool wearableFailClosed;

  /// Warn when over cap/limit for this many seconds. Null is off.
  final int? drivingWarnHoldS;

  /// Soft-punish when over cap/limit for this many seconds. Null is off.
  final int? drivingPunishHoldS;

  final bool drivingUseCap;
  final bool drivingUseLimit;

  /// Prefer fail open. True means missing GPS fails the gate closed.
  final bool drivingFailClosed;

  /// Block when any unlogged gap is at least this many minutes. Null is off.
  final int? calendarGapMinutes;

  /// Block when today's unlogged minutes reach this. Null is off.
  final int? calendarUnloggedMinutes;

  /// Block when the calendar log is missing (`whenMissing: true`).
  final bool calendarFailClosed;

  /// Saved place IDs for Location-based blocking (`lockin.builtin.context`).
  final Set<String> locationPlaceIds;
  final LocationRuleMode locationMode;
  final int locationDwellMinutes;
  final bool locationFailClosed;

  /// Saved network IDs (Wi-Fi / Cellular) for Network-based blocking.
  final Set<String> networkIds;
  final bool networkIncludeUnknownWifi;
  final bool networkIncludeOffline;
  final NetworkRuleMode networkMode;
  final bool networkFailClosed;

  /// Saved Bluetooth device IDs for Bluetooth-based blocking.
  final Set<String> bluetoothDeviceIds;
  final BluetoothRuleMode bluetoothMode;
  final bool bluetoothFailClosed;

  /// Expanded Quota & Goal Unlock fields (when [when] == 2).
  final QuotaMetric quotaMetric;
  final QuotaWindow quotaWindow;
  final int quotaRollingMinutes;
  final QuotaDirection quotaDirection;
  final QuotaPool quotaPool;
  final bool quotaCountMedia;
  final List<RuleTarget> goalTargets;

  /// Facts that also have to be true. Empty leaves the When gate alone.
  final List<RuleSignalClause> signals;

  /// Provisional. Save appends one deep copy of the stored quota as the next sibling.
  final bool duplicateQuota;

  /// Provisional. Empty leaves the stored order. Otherwise stored child indexes.
  final List<int> childOrder;

  /// Provisional. Negative leaves every child. Otherwise the stored index to drop.
  final int removedChild;

  /// Children appended to the stored group on save. Empty leaves the tree.
  final List<GateAddition> additions;

  /// Stored child index to wrap with NOT. Negative leaves that child.
  final int wrapNotAt;

  RuleDraft copyWithTargets(List<RuleTarget> next) {
    return RuleDraft(
      id: id,
      title: title,
      targets: next,
      when: when,
      days: days,
      action: action,
      pause: pause,
      buddy: buddy,
      enabled: enabled,
      startMinute: startMinute,
      endMinute: endMinute,
      limitMinutes: limitMinutes,
      pauseSeconds: pauseSeconds,
      summary: summary,
      tags: tags,
      profileId: profileId,
      redirectName: redirectName,
      redirectSurfaceKey: redirectSurfaceKey,
      redirectExtensionId: redirectExtensionId,
      socialAppExceptions: socialAppExceptions,
      buddyTitle: buddyTitle,
      buddySubtitle: buddySubtitle,
      profileLine: profileLine,
      overlap: overlap,
      pill: pill,
      intention: intention,
      lockoutMinutes: lockoutMinutes,
      stopMedia: stopMedia,
      abandonAudioFocus: abandonAudioFocus,
      laterAction: laterAction,
      laterAfter: laterAfter,
      useMinutes: useMinutes,
      restMinutes: restMinutes,
      sampleIntervalMs: sampleIntervalMs,
      precision: precision,
      screenWatch: screenWatch,
      settleMs: settleMs,
      scrollSampleMs: scrollSampleMs,
      skipHashDistance: skipHashDistance,
      ocrMargin: ocrMargin,
      falconsLine: falconsLine,
      fiveClassLine: fiveClassLine,
      visionCategories: visionCategories,
      viceCutoff: viceCutoff,
      visionAppWhitelist: visionAppWhitelist,
      visionAppBlacklist: visionAppBlacklist,
      keywords: keywords,
      keywordScanScope: keywordScanScope,
      keywordScanApps: keywordScanApps,
      keywordExemptApps: keywordExemptApps,
      domainExceptions: domainExceptions,
      domainAllowlistMode: domainAllowlistMode,
      everythingMode: everythingMode,
      appExclusions: appExclusions,
      blockAtDns: blockAtDns,
      suspendPackage: suspendPackage,
      lockoutRestOfDay: lockoutRestOfDay,
      lychnikonRoutines: lychnikonRoutines,
      lychnikonPenaltyEnabled: lychnikonPenaltyEnabled,
      lychnikonPenaltyDays: lychnikonPenaltyDays,
      lychnikonFailClosed: lychnikonFailClosed,
      healthCalorieChecks: healthCalorieChecks,
      healthMaxDaysSinceWorkout: healthMaxDaysSinceWorkout,
      healthFailClosed: healthFailClosed,
      wearableWindowMinutes: wearableWindowMinutes,
      wearableMinBpm: wearableMinBpm,
      wearableFailClosed: wearableFailClosed,
      drivingWarnHoldS: drivingWarnHoldS,
      drivingPunishHoldS: drivingPunishHoldS,
      drivingUseCap: drivingUseCap,
      drivingUseLimit: drivingUseLimit,
      drivingFailClosed: drivingFailClosed,
      calendarGapMinutes: calendarGapMinutes,
      calendarUnloggedMinutes: calendarUnloggedMinutes,
      calendarFailClosed: calendarFailClosed,
      locationPlaceIds: locationPlaceIds,
      locationMode: locationMode,
      locationDwellMinutes: locationDwellMinutes,
      locationFailClosed: locationFailClosed,
      networkIds: networkIds,
      networkIncludeUnknownWifi: networkIncludeUnknownWifi,
      networkIncludeOffline: networkIncludeOffline,
      networkMode: networkMode,
      networkFailClosed: networkFailClosed,
      bluetoothDeviceIds: bluetoothDeviceIds,
      bluetoothMode: bluetoothMode,
      bluetoothFailClosed: bluetoothFailClosed,
      quotaMetric: quotaMetric,
      quotaWindow: quotaWindow,
      quotaRollingMinutes: quotaRollingMinutes,
      quotaDirection: quotaDirection,
      quotaPool: quotaPool,
      quotaCountMedia: quotaCountMedia,
      goalTargets: goalTargets,
      signals: signals,
      duplicateQuota: duplicateQuota,
      childOrder: childOrder,
      removedChild: removedChild,
      additions: additions,
      wrapNotAt: wrapNotAt,
    );
  }
}

/// A child the Add picker appends. This is editor state, not a proto field.
/// `always` is a no-op marker: it adds an empty [Gate], which reads as unset
/// and therefore always true.
enum GateAddKind { schedule, quota, cooldown, signal, always, all, any }

class GateAddition {
  const GateAddition({
    required this.kind,
    this.nodeId = '',
    this.path = const [],
    this.limitMinutes = 20,
    this.startMinute = 10 * 60,
    this.endMinute = 12 * 60,
    this.days = const {0},
    this.useMinutes = 20,
    this.restMinutes = 10,
    this.children = const [],
    this.negated = false,
    this.clause,
  });

  final GateAddKind kind;

  /// Stable editor identity for this addition and its group children.
  final String nodeId;

  /// Path of parent gate indexes inside the stored group, for nested adds.
  final List<int> path;
  final int limitMinutes;
  final int startMinute;
  final int endMinute;
  final Set<int> days;
  final int useMinutes;
  final int restMinutes;
  final List<GateAddition> children;
  final bool negated;

  /// The fact on a signal card. Null until RuleSignalSection picks one.
  final RuleSignalClause? clause;

  bool get isGroup => kind == GateAddKind.all || kind == GateAddKind.any;

  bool get unfinished =>
      (isGroup && children.isEmpty) ||
      (kind == GateAddKind.signal && clause == null) ||
      children.any((child) => child.unfinished);

  String get label => switch (kind) {
    GateAddKind.schedule => 'Schedule',
    GateAddKind.quota => 'Quota',
    GateAddKind.cooldown => 'After use',
    GateAddKind.signal => 'Signal',
    GateAddKind.always => 'Always',
    GateAddKind.all => 'All group',
    GateAddKind.any => 'Any group',
  };

  GateAddition copyWith({
    int? limitMinutes,
    int? endMinute,
    int? useMinutes,
    List<GateAddition>? children,
    bool? negated,
    RuleSignalClause? clause,
    bool clearClause = false,
    String? nodeId,
    List<int>? path,
  }) {
    return GateAddition(
      kind: kind,
      nodeId: nodeId ?? this.nodeId,
      path: path ?? this.path,
      limitMinutes: limitMinutes ?? this.limitMinutes,
      startMinute: startMinute,
      endMinute: endMinute ?? this.endMinute,
      days: days,
      useMinutes: useMinutes ?? this.useMinutes,
      restMinutes: restMinutes,
      children: children ?? this.children,
      negated: negated ?? this.negated,
      clause: clearClause ? null : (clause ?? this.clause),
    );
  }
}

/// A vice category that can be monitored by the vision subsystem.
/// Built from [PolicyBundle] categories / detect catalog, not a Dart table.
class ViceCategoryInfo {
  const ViceCategoryInfo({
    required this.id,
    required this.displayName,
    required this.description,
    required this.defaultCutoff,
    this.isAdult = false,
    this.cutoffVariesByApp = false,
  });

  final String id;
  final String displayName;
  final String description;
  final double defaultCutoff;
  final bool isAdult;
  final bool cutoffVariesByApp;
}

/// Lowest non-adult catalog cutoff, or null when the catalog has none.
double? catalogViceCutoff(Iterable<ViceCategoryInfo> categories) {
  double? lowest;
  for (final cat in categories) {
    if (cat.isAdult) continue;
    final next = cat.defaultCutoff;
    if (lowest == null || next < lowest) lowest = next;
  }
  return lowest;
}

/// Adult catalog cutoff, or null when adult is missing.
double? catalogAdultCutoff(Iterable<ViceCategoryInfo> categories) {
  for (final cat in categories) {
    if (cat.isAdult) return cat.defaultCutoff;
  }
  return null;
}
