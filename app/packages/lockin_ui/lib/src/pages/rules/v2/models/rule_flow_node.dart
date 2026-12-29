import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../../../colors.dart';

/// Semantic category of a block on the Advanced Flow canvas.
enum FlowNodeCategory { detect, logic, condition, punish }

/// Concrete block kinds supported in Basic and Advanced modes.
enum FlowNodeKind {
  // Detection / triggers
  appOrSite,
  usageQuota,
  screenVision,
  keywords,
  drivingSpeed,
  downloadProtection,
  lychnikon,
  healthConnect,
  wearable,
  calendar,

  // Logic & conditions
  logicAll,
  logicAny,
  logicNot,
  schedule,
  cooldown,
  repeatHits,
  contextPlace,
  contextNetwork,
  contextBluetooth,
  profile,
  extensionSignal,

  // Punishments / actions
  blockScreen,
  closeApp,
  redirect,
  suspendApp,
  ringAlarm,
  mindfulPause,
  stopMedia,
  notifyBuddy,
  hideSurface,
  whyPrompt,
  timedDelay,
  displayFilter,
  periodicPing,
}

/// Destination for a `Redirect` action (an installed app, website, or social-app surface).
class RedirectTarget {
  const RedirectTarget({
    required this.id,
    required this.label,
    this.kind = 'app',
    this.extensionId = 'lockin.builtin.apps',
    this.iconBytes,
  });

  /// Package name (e.g. `com.amazon.kindle`), social surface key (`dms` / `back`), or host.
  final String id;
  final String label;

  /// `app`, `surface`, `host`, or `back`.
  final String kind;
  final String extensionId;
  final Uint8List? iconBytes;

  RedirectTarget copyWith({
    String? id,
    String? label,
    String? kind,
    String? extensionId,
    Uint8List? iconBytes,
  }) {
    return RedirectTarget(
      id: id ?? this.id,
      label: label ?? this.label,
      kind: kind ?? this.kind,
      extensionId: extensionId ?? this.extensionId,
      iconBytes: iconBytes ?? this.iconBytes,
    );
  }
}

/// How long an activated Punishment block stays active.
enum PunishmentDurationKind {
  whileTriggered,
  minutes,
  restOfDay,
  days,
  untilCleared,
}

/// Duration / clear condition attached to a Punishment block.
class PunishmentDuration {
  const PunishmentDuration({required this.kind, this.value = 0});

  const PunishmentDuration.whileTriggered()
    : kind = PunishmentDurationKind.whileTriggered,
      value = 0;

  const PunishmentDuration.minutes(int minutes)
    : kind = PunishmentDurationKind.minutes,
      value = minutes;

  const PunishmentDuration.restOfDay()
    : kind = PunishmentDurationKind.restOfDay,
      value = 0;

  const PunishmentDuration.days(int days)
    : kind = PunishmentDurationKind.days,
      value = days;

  const PunishmentDuration.untilCleared()
    : kind = PunishmentDurationKind.untilCleared,
      value = 0;

  final PunishmentDurationKind kind;
  final int value;

  String get shortLabel => switch (kind) {
    PunishmentDurationKind.whileTriggered => 'While triggered',
    PunishmentDurationKind.minutes when value >= 60 && value % 60 == 0 =>
      '${value ~/ 60}h',
    PunishmentDurationKind.minutes => '${value}m',
    PunishmentDurationKind.restOfDay => 'Rest of day',
    PunishmentDurationKind.days => '$value ${value == 1 ? 'day' : 'days'}',
    PunishmentDurationKind.untilCleared => 'Until cleared',
  };

  @override
  bool operator ==(Object other) =>
      other is PunishmentDuration && other.kind == kind && other.value == value;

  @override
  int get hashCode => Object.hash(kind, value);
}

/// Alarm audio configuration with tamper-protection state.
///
/// Changing the audio file or lowering volume is barrier-protected while
/// Device Protection is active so a user cannot swap in a silent tone.
class AlarmAudioConfig {
  const AlarmAudioConfig({
    this.toneId = 'morning_bell',
    this.toneLabel = 'Morning Bell (Default)',
    this.isProtected = true,
    this.volumePercent = 100,
    this.repeatIntervalMinutes = 5,
    this.vibrate = true,
  });

  final String toneId;
  final String toneLabel;
  final bool isProtected;
  final int volumePercent;
  final int repeatIntervalMinutes;
  final bool vibrate;

  AlarmAudioConfig copyWith({
    String? toneId,
    String? toneLabel,
    bool? isProtected,
    int? volumePercent,
    int? repeatIntervalMinutes,
    bool? vibrate,
  }) {
    return AlarmAudioConfig(
      toneId: toneId ?? this.toneId,
      toneLabel: toneLabel ?? this.toneLabel,
      isProtected: isProtected ?? this.isProtected,
      volumePercent: volumePercent ?? this.volumePercent,
      repeatIntervalMinutes:
          repeatIntervalMinutes ?? this.repeatIntervalMinutes,
      vibrate: vibrate ?? this.vibrate,
    );
  }
}

/// One node in an Advanced Flow graph or a companion condition in Basic mode.
class FlowNode {
  const FlowNode({
    required this.id,
    required this.category,
    required this.kind,
    required this.title,
    required this.summary,
    this.extensionId,
    this.extensionLabel,
    this.matchDetectedTargets = false,
    this.targets = const [],
    this.surfaces = const [],
    this.duration = const PunishmentDuration.whileTriggered(),
    this.alarmConfig,
    this.redirectTarget,
    this.stopMedia = false,
    this.abandonAudioFocus = false,
    this.disableNotifications = false,
    this.notifyBuddy = false,
    this.intention = '',
    this.params = const {},
    this.warning = '',
    this.disabled = false,
  });

  final String id;
  final FlowNodeCategory category;
  final FlowNodeKind kind;
  final String title;
  final String summary;

  /// Null for core built-in blocks; set for extension-provided blocks.
  final String? extensionId;
  final String? extensionLabel;

  /// Punishment shortcut: mirror whatever apps/sites matched upstream detection.
  final bool matchDetectedTargets;
  final List<String> targets;

  /// Granular in-app surfaces (e.g. Instagram Reels, Explore, Stories, DMs).
  final List<String> surfaces;
  final PunishmentDuration duration;
  final AlarmAudioConfig? alarmConfig;
  final RedirectTarget? redirectTarget;
  final bool stopMedia;
  final bool abandonAudioFocus;
  final bool disableNotifications;
  final bool notifyBuddy;
  final String intention;
  final Map<String, Object?> params;
  final String warning;

  /// When true, the block stays on the canvas but is skipped on compile and Basic conversion.
  final bool disabled;

  bool get smartFilter =>
      kind == FlowNodeKind.keywords &&
      params['browserEnforcement'] == 'smart_filter';

  bool get isLogicPill =>
      kind == FlowNodeKind.logicAll ||
      kind == FlowNodeKind.logicAny ||
      kind == FlowNodeKind.logicNot;

  LockinTone get tone => switch (category) {
    FlowNodeCategory.detect => LockinTone.info,
    FlowNodeCategory.logic => LockinTone.accent,
    FlowNodeCategory.condition => LockinTone.accent,
    FlowNodeCategory.punish => LockinTone.danger,
  };

  String get categoryBadge => switch (category) {
    FlowNodeCategory.detect =>
      extensionLabel == null ? 'Detect' : 'Detect · $extensionLabel',
    FlowNodeCategory.logic => 'Logic',
    FlowNodeCategory.condition =>
      extensionLabel == null ? 'Condition' : 'Condition · $extensionLabel',
    FlowNodeCategory.punish => switch (kind) {
      FlowNodeKind.ringAlarm => 'Punish · Alarm',
      FlowNodeKind.notifyBuddy => 'Punish · Buddy',
      FlowNodeKind.redirect => 'Punish · Redirect',
      FlowNodeKind.mindfulPause => 'Punish · Pause',
      FlowNodeKind.closeApp => 'Punish · Close',
      FlowNodeKind.suspendApp => 'Punish · Suspend',
      FlowNodeKind.stopMedia => 'Punish · Media',
      FlowNodeKind.hideSurface => 'Punish · Hide',
      FlowNodeKind.whyPrompt => 'Punish · Why',
      FlowNodeKind.timedDelay => 'Punish · Delay',
      FlowNodeKind.displayFilter => 'Punish · Display',
      FlowNodeKind.periodicPing => 'Punish · Ping',
      _ => 'Punish · Block',
    },
  };

  IconData get icon => switch (kind) {
    FlowNodeKind.appOrSite => Icons.apps_rounded,
    FlowNodeKind.usageQuota => Icons.hourglass_bottom_rounded,
    FlowNodeKind.screenVision => Icons.visibility_outlined,
    FlowNodeKind.keywords => Icons.text_fields_rounded,
    FlowNodeKind.drivingSpeed => Icons.directions_car_outlined,
    FlowNodeKind.downloadProtection => Icons.download_for_offline_outlined,
    FlowNodeKind.lychnikon => Icons.local_fire_department_outlined,
    FlowNodeKind.healthConnect => Icons.favorite_border_rounded,
    FlowNodeKind.wearable => Icons.watch_outlined,
    FlowNodeKind.calendar => Icons.calendar_today_outlined,
    FlowNodeKind.logicAll => Icons.join_inner_outlined,
    FlowNodeKind.logicAny => Icons.join_full_outlined,
    FlowNodeKind.logicNot => Icons.do_not_disturb_on_outlined,
    FlowNodeKind.schedule => Icons.schedule_rounded,
    FlowNodeKind.cooldown => Icons.timer_outlined,
    FlowNodeKind.repeatHits => Icons.repeat_rounded,
    FlowNodeKind.contextPlace => Icons.place_outlined,
    FlowNodeKind.contextNetwork => Icons.wifi_rounded,
    FlowNodeKind.contextBluetooth => Icons.bluetooth_rounded,
    FlowNodeKind.profile => Icons.layers_outlined,
    FlowNodeKind.extensionSignal => Icons.sensors_rounded,
    FlowNodeKind.blockScreen => Icons.block_rounded,
    FlowNodeKind.closeApp => Icons.close_rounded,
    FlowNodeKind.redirect => Icons.turn_right_rounded,
    FlowNodeKind.suspendApp => Icons.pause_circle_outline_rounded,
    FlowNodeKind.ringAlarm => Icons.alarm_rounded,
    FlowNodeKind.mindfulPause => Icons.self_improvement_rounded,
    FlowNodeKind.stopMedia => Icons.music_off_rounded,
    FlowNodeKind.notifyBuddy => Icons.people_outline_rounded,
    FlowNodeKind.hideSurface => Icons.visibility_off_outlined,
    FlowNodeKind.whyPrompt => Icons.edit_note_rounded,
    FlowNodeKind.timedDelay => Icons.hourglass_top_rounded,
    FlowNodeKind.displayFilter => Icons.contrast_rounded,
    FlowNodeKind.periodicPing => Icons.notifications_active_outlined,
  };

  FlowNode copyWith({
    String? id,
    FlowNodeCategory? category,
    FlowNodeKind? kind,
    String? title,
    String? summary,
    String? extensionId,
    String? extensionLabel,
    bool? matchDetectedTargets,
    List<String>? targets,
    List<String>? surfaces,
    PunishmentDuration? duration,
    AlarmAudioConfig? alarmConfig,
    RedirectTarget? redirectTarget,
    bool clearRedirectTarget = false,
    bool? stopMedia,
    bool? abandonAudioFocus,
    bool? disableNotifications,
    bool? notifyBuddy,
    String? intention,
    Map<String, Object?>? params,
    String? warning,
    bool? disabled,
  }) {
    return FlowNode(
      id: id ?? this.id,
      category: category ?? this.category,
      kind: kind ?? this.kind,
      title: title ?? this.title,
      summary: summary ?? this.summary,
      extensionId: extensionId ?? this.extensionId,
      extensionLabel: extensionLabel ?? this.extensionLabel,
      matchDetectedTargets: matchDetectedTargets ?? this.matchDetectedTargets,
      targets: targets ?? this.targets,
      surfaces: surfaces ?? this.surfaces,
      duration: duration ?? this.duration,
      alarmConfig: alarmConfig ?? this.alarmConfig,
      redirectTarget: clearRedirectTarget
          ? null
          : (redirectTarget ?? this.redirectTarget),
      stopMedia: stopMedia ?? this.stopMedia,
      abandonAudioFocus: abandonAudioFocus ?? this.abandonAudioFocus,
      disableNotifications: disableNotifications ?? this.disableNotifications,
      notifyBuddy: notifyBuddy ?? this.notifyBuddy,
      intention: intention ?? this.intention,
      params: params ?? this.params,
      warning: warning ?? this.warning,
      disabled: disabled ?? this.disabled,
    );
  }
}
