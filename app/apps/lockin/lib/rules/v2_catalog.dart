import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// Reads installed extension IDs from [bundle] so Rules v2 templates and block
/// pickers only surface options for extensions the user actually installed.
Set<String> installedExtensionIdsFor(PolicyBundle bundle) {
  return {
    for (final ext in bundle.extensions)
      if (ext.hasManifest() && ext.manifest.id.isNotEmpty) ext.manifest.id,
  };
}

/// Core + extension-owned starter templates dynamically filtered to [bundle],
/// plus a single consolidated Site Lists template when any site list extension
/// is installed.
List<RuleTemplate> templatesForBundle(PolicyBundle bundle) {
  final installed = installedExtensionIdsFor(bundle);
  final staticFiltered = filterTemplatesForExtensions(_allTemplates, installed);

  final siteLists = <({String id, String key, String label})>[];
  for (final ext in bundle.extensions) {
    if (!ext.hasManifest()) continue;
    final id = ext.manifest.id;
    if (!id.startsWith('lock-in.extension.list.')) continue;
    final key = id.substring('lock-in.extension.list.'.length);
    final label = ext.manifest.displayName.isNotEmpty
        ? ext.manifest.displayName
        : key;
    siteLists.add((id: id, key: key, label: label));
  }

  if (siteLists.isEmpty) return staticFiltered;

  final previewNames = siteLists.take(3).map((e) => e.label).join(', ');
  final extraCount = siteLists.length > 3
      ? ' +${siteLists.length - 3} more'
      : '';
  final consolidated = RuleTemplate(
    id: 'ext-site-lists',
    title: siteLists.length == 1
        ? 'Block ${siteLists.first.label}'
        : 'Block Restricted Site Lists',
    subtitle: 'Site Lists · $previewNames$extraCount across browsers and DNS.',
    mode: RuleTemplateMode.basic,
    icon: Icons.public_off_rounded,
    extensionId: siteLists.first.id,
    extensionLabel: 'Site Lists',
    tone: LockinTone.accent,
    basicSeed: BasicRuleModel(
      title: siteLists.length == 1
          ? 'Block ${siteLists.first.label}'
          : 'Restricted Site Lists',
      targets: [
        for (final s in siteLists)
          BasicTargetItem(
            id: s.key,
            label: s.label,
            kind: 'list',
            extensionId: s.id,
          ),
      ],
      whenKind: BasicWhenKind.always,
      action: BasicActionKind.blockScreen,
      duration: const PunishmentDuration.whileTriggered(),
    ),
  );

  return [...staticFiltered, consolidated];
}

/// Full block palette for Advanced Flow dynamically filtered to [bundle].
List<FlowBlockOption> blockPaletteForBundle(PolicyBundle bundle) {
  final installed = installedExtensionIdsFor(bundle);
  return filterBlocksForExtensions(_allBlockOptions, installed);
}

/// Companion & context condition options for Basic Mode's `+ Extension` picker.
List<FlowBlockOption> conditionBlocksForBundle(PolicyBundle bundle) {
  final installed = installedExtensionIdsFor(bundle);
  final all = filterBlocksForExtensions(_allBlockOptions, installed);
  const companionKinds = {
    FlowNodeKind.drivingSpeed,
    FlowNodeKind.downloadProtection,
    FlowNodeKind.lychnikon,
    FlowNodeKind.calendar,
    FlowNodeKind.healthConnect,
    FlowNodeKind.wearable,
    FlowNodeKind.contextPlace,
    FlowNodeKind.contextNetwork,
    FlowNodeKind.contextBluetooth,
  };
  return [
    for (final opt in all)
      if (companionKinds.contains(opt.kind)) opt,
  ];
}

const _allTemplates = <RuleTemplate>[
  // ── Core (always available) ──────────────────────────────────────────────
  RuleTemplate(
    id: 'core-night-social',
    title: 'Night Wind-Down',
    subtitle: 'Block distracting apps from 9:00 pm to 7:00 am.',
    mode: RuleTemplateMode.basic,
    icon: Icons.nightlight_outlined,
    tone: LockinTone.accent,
    basicSeed: BasicRuleModel(
      title: 'Night Wind-Down',
      whenKind: BasicWhenKind.window,
      startMinute: 21 * 60,
      endMinute: 7 * 60,
      action: BasicActionKind.blockScreen,
      duration: PunishmentDuration.restOfDay(),
    ),
  ),
  RuleTemplate(
    id: 'core-daily-limit',
    title: 'Daily Time Allowance',
    subtitle: 'Allow 30 minutes per day, then block for the rest of the day.',
    mode: RuleTemplateMode.basic,
    icon: Icons.hourglass_bottom_rounded,
    tone: LockinTone.accent,
    basicSeed: BasicRuleModel(
      title: 'Daily Limit',
      whenKind: BasicWhenKind.limit,
      limitMinutes: 30,
      action: BasicActionKind.blockScreen,
      duration: PunishmentDuration.restOfDay(),
    ),
  ),
  RuleTemplate(
    id: 'core-cooldown',
    title: 'Session Cooldown',
    subtitle: 'Allow 15 minutes of use, then enforce a 30-minute break.',
    mode: RuleTemplateMode.basic,
    icon: Icons.timer_outlined,
    tone: LockinTone.accent,
    basicSeed: BasicRuleModel(
      title: 'Session Cooldown',
      whenKind: BasicWhenKind.cooldown,
      useMinutes: 15,
      restMinutes: 30,
      action: BasicActionKind.blockScreen,
      duration: PunishmentDuration.minutes(30),
    ),
  ),
  RuleTemplate(
    id: 'core-redirect-focus',
    title: 'Redirect to Productive App',
    subtitle: 'When opening a distraction, automatically launch another app.',
    mode: RuleTemplateMode.basic,
    icon: Icons.turn_right_rounded,
    tone: LockinTone.accent,
    basicSeed: BasicRuleModel(
      title: 'Focus Redirect',
      whenKind: BasicWhenKind.always,
      action: BasicActionKind.redirect,
      duration: PunishmentDuration.whileTriggered(),
    ),
  ),
  RuleTemplate(
    id: 'core-protected-alarm',
    title: 'Wake-Up Alarm',
    subtitle: 'Ring an alarm on schedule until your condition is satisfied.',
    mode: RuleTemplateMode.basic,
    icon: Icons.alarm_rounded,
    tone: LockinTone.danger,
    basicSeed: BasicRuleModel(
      title: 'Wake-Up Alarm',
      whenKind: BasicWhenKind.window,
      startMinute: 7 * 60,
      endMinute: 8 * 60,
      action: BasicActionKind.ringAlarm,
      duration: PunishmentDuration.untilCleared(),
    ),
  ),

  // ── Instagram ────────────────────────────────────────────────────────────
  RuleTemplate(
    id: 'ext-instagram-reels',
    title: 'Redirect Reels to DMs',
    subtitle: 'Instagram · Redirect Reels & Explore to Direct Messages.',
    mode: RuleTemplateMode.basic,
    icon: Icons.camera_alt_outlined,
    extensionId: 'lock-in.extension.social.instagram',
    extensionLabel: 'Instagram',
    tone: LockinTone.accent,
    basicSeed: BasicRuleModel(
      title: 'Instagram Reels Guard',
      targets: [
        BasicTargetItem(
          id: 'com.instagram.android',
          label: 'Instagram',
          availableSurfaces: [
            'Reels',
            'Explore',
            'Stories',
            'Home Feed',
            'DMs',
          ],
          selectedSurfaces: ['Reels', 'Explore'],
          badgeColor: 0xFFDC2743,
          extensionId: 'lock-in.extension.social.instagram',
        ),
      ],
      whenKind: BasicWhenKind.always,
      action: BasicActionKind.redirect,
      redirectTarget: RedirectTarget(
        id: 'dms',
        label: 'Direct Messages',
        kind: 'surface',
        extensionId: 'lock-in.extension.social.instagram',
      ),
    ),
  ),
  RuleTemplate(
    id: 'ext-instagram-flow',
    title: 'Reels Quota + Alarm Escalation',
    subtitle: 'Instagram · After 15m Reels, lock Instagram (2h) + Ring Alarm.',
    mode: RuleTemplateMode.flow,
    icon: Icons.camera_alt_outlined,
    extensionId: 'lock-in.extension.social.instagram',
    extensionLabel: 'Instagram',
    tone: LockinTone.info,
    flowSeed: RuleFlowGraph(
      title: 'Instagram Doomscroll Guard',
      nodes: [
        FlowNode(
          id: 'd1',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.usageQuota,
          title: 'Instagram',
          summary: 'Used > 15m today',
          targets: ['Instagram'],
          surfaces: ['Reels', 'Explore'],
          params: {
            'limitMinutes': 15,
            'metric': 'minutes',
            'targetIds': ['com.instagram.android'],
          },
        ),
        FlowNode(
          id: 'p1',
          category: FlowNodeCategory.punish,
          kind: FlowNodeKind.blockScreen,
          title: 'Block Instagram',
          summary: 'Instagram · 2h',
          matchDetectedTargets: true,
          targets: ['Instagram'],
          duration: PunishmentDuration.minutes(120),
        ),
        FlowNode(
          id: 'p2',
          category: FlowNodeCategory.punish,
          kind: FlowNodeKind.ringAlarm,
          title: 'Ring Alarm',
          summary: 'Morning Bell · Until cleared',
          duration: PunishmentDuration.untilCleared(),
          alarmConfig: AlarmAudioConfig(isProtected: true),
        ),
      ],
      edges: [
        FlowEdge(fromId: 'd1', toId: 'p1'),
        FlowEdge(fromId: 'd1', toId: 'p2'),
      ],
    ),
  ),

  // ── Driving ──────────────────────────────────────────────────────────────
  RuleTemplate(
    id: 'ext-driving-lockout',
    title: 'Speeding Lockout',
    subtitle:
        'Driving · Over limit 15s · Block distractions (1h) + Ring Alarm.',
    mode: RuleTemplateMode.flow,
    icon: Icons.directions_car_outlined,
    extensionId: 'lock-in.extension.driving',
    extensionLabel: 'Driving',
    tone: LockinTone.info,
    flowSeed: RuleFlowGraph(
      title: 'Speeding Lockout',
      nodes: [
        FlowNode(
          id: 'd1',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.drivingSpeed,
          title: 'Driving Speed',
          summary: 'Over road limit · speed cap · 15s',
          extensionId: 'lock-in.extension.driving',
          extensionLabel: 'Driving',
          params: {
            'useCap': true,
            'useLimit': true,
            'punishHoldS': 15,
            'failClosed': false,
          },
        ),
        FlowNode(
          id: 'p1',
          category: FlowNodeCategory.punish,
          kind: FlowNodeKind.blockScreen,
          title: 'Block Distractions',
          summary: 'Pick apps · 1h',
          targets: [],
          duration: PunishmentDuration.minutes(60),
        ),
        FlowNode(
          id: 'p2',
          category: FlowNodeCategory.punish,
          kind: FlowNodeKind.ringAlarm,
          title: 'Ring Alarm',
          summary: 'Morning Bell · Until cleared',
          duration: PunishmentDuration.untilCleared(),
          alarmConfig: AlarmAudioConfig(isProtected: true),
        ),
      ],
      edges: [
        FlowEdge(fromId: 'd1', toId: 'p1'),
        FlowEdge(fromId: 'd1', toId: 'p2'),
      ],
    ),
  ),

  // ── Lychnikon ────────────────────────────────────────────────────────────
  RuleTemplate(
    id: 'ext-lychnikon-alarm',
    title: 'Wake-Up Prayer Alarm',
    subtitle: 'Lychnikon · Ring protected alarm until morning prayers done.',
    mode: RuleTemplateMode.basic,
    icon: Icons.local_fire_department_outlined,
    extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
    extensionLabel: 'Lychnikon',
    tone: LockinTone.ok,
    basicSeed: BasicRuleModel(
      title: 'Wake-Up Prayer Alarm',
      whenKind: BasicWhenKind.window,
      startMinute: 7 * 60,
      endMinute: 9 * 60,
      companionConditions: [
        FlowNode(
          id: 'comp_lych',
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.lychnikon,
          title: 'Lychnikon',
          summary: 'Morning prayers incomplete',
          extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
          extensionLabel: 'Lychnikon',
          params: {
            'routines': ['morning'],
          },
        ),
      ],
      action: BasicActionKind.ringAlarm,
      duration: PunishmentDuration.untilCleared(),
      alarmConfig: AlarmAudioConfig(isProtected: true),
      alarmClearRule: 'Morning prayers are completed',
    ),
  ),
  RuleTemplate(
    id: 'ext-lychnikon-lockout',
    title: 'Prayers Before Distractions',
    subtitle: 'Lychnikon · Redirect distracting apps to Lychnikon until done.',
    mode: RuleTemplateMode.basic,
    icon: Icons.local_fire_department_outlined,
    extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
    extensionLabel: 'Lychnikon',
    tone: LockinTone.ok,
    basicSeed: BasicRuleModel(
      title: 'Prayers First',
      whenKind: BasicWhenKind.always,
      companionConditions: [
        FlowNode(
          id: 'comp_lych',
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.lychnikon,
          title: 'Lychnikon',
          summary: 'Morning prayers, Daily readings incomplete',
          extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
          extensionLabel: 'Lychnikon',
          params: {
            'routines': ['morning', 'readings'],
          },
        ),
      ],
      action: BasicActionKind.blockScreen,
      duration: PunishmentDuration.whileTriggered(),
    ),
  ),

  // ── Download Protection ──────────────────────────────────────────────────
  RuleTemplate(
    id: 'ext-downloads-guard',
    title: 'Risky Download Guard',
    subtitle: 'Downloads · Flagged file · Block browsers until reviewed.',
    mode: RuleTemplateMode.flow,
    icon: Icons.download_for_offline_outlined,
    extensionId: 'lock-in.extension.download_protection',
    extensionLabel: 'Downloads',
    tone: LockinTone.info,
    flowSeed: RuleFlowGraph(
      title: 'Risky Download Guard',
      nodes: [
        FlowNode(
          id: 'd1',
          category: FlowNodeCategory.detect,
          kind: FlowNodeKind.downloadProtection,
          title: 'Download Protection',
          summary: 'Flagged/risky file · ≥ 1 unreviewed',
          extensionId: 'lock-in.extension.download_protection',
          extensionLabel: 'Downloads',
          params: {'riskyPresent': true, 'unreviewedMin': 1},
        ),
        FlowNode(
          id: 'p1',
          category: FlowNodeCategory.punish,
          kind: FlowNodeKind.blockScreen,
          title: 'Block Browsers',
          summary: 'Pick apps · Until cleared',
          targets: [],
          duration: PunishmentDuration.untilCleared(),
          params: {
            'clearGate': {
              'extensionId': 'lock-in.extension.download_protection',
              'signalId': 'unreviewed_count',
              'valueType': 'int',
              'op': 'eq',
              'value': 0,
            },
          },
        ),
      ],
      edges: [FlowEdge(fromId: 'd1', toId: 'p1')],
    ),
  ),

  // ── Calendar ─────────────────────────────────────────────────────────────
  RuleTemplate(
    id: 'ext-calendar-gaps',
    title: 'Log Calendar Gaps First',
    subtitle: 'Calendar · Block distractions when an unlogged gap ≥ 30m.',
    mode: RuleTemplateMode.basic,
    icon: Icons.calendar_today_outlined,
    extensionId: 'lock-in.extension.calendar',
    extensionLabel: 'Calendar',
    tone: LockinTone.accent,
    basicSeed: BasicRuleModel(
      title: 'Calendar Gap Guard',
      whenKind: BasicWhenKind.always,
      companionConditions: [
        FlowNode(
          id: 'comp_cal',
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.calendar,
          title: 'Calendar',
          summary: 'Gap ≥ 30m',
          extensionId: 'lock-in.extension.calendar',
          extensionLabel: 'Calendar',
          params: {'gapMinutes': 30},
        ),
      ],
      action: BasicActionKind.blockScreen,
      duration: PunishmentDuration.whileTriggered(),
    ),
  ),

  // ── Health Connect ───────────────────────────────────────────────────────
  RuleTemplate(
    id: 'ext-health-workout',
    title: 'Workout Streak Gate',
    subtitle: 'Health Connect · Block entertainment if > 2 days since workout.',
    mode: RuleTemplateMode.basic,
    icon: Icons.favorite_border_rounded,
    extensionId: 'lock-in.extension.health_connect',
    extensionLabel: 'Health',
    tone: LockinTone.ok,
    basicSeed: BasicRuleModel(
      title: 'Workout Gate',
      whenKind: BasicWhenKind.always,
      companionConditions: [
        FlowNode(
          id: 'comp_health',
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.healthConnect,
          title: 'Health Connect',
          summary: 'No workout > 2d',
          extensionId: 'lock-in.extension.health_connect',
          extensionLabel: 'Health',
          params: {'maxDaysSinceWorkout': 2},
        ),
      ],
      action: BasicActionKind.blockScreen,
      duration: PunishmentDuration.whileTriggered(),
    ),
  ),

  // ── Wearable ─────────────────────────────────────────────────────────────
  RuleTemplate(
    id: 'ext-wearable-hr',
    title: 'Heart-Rate Zone Unlock',
    subtitle: 'Wearable · Block distractions until HR reaches 120 BPM.',
    mode: RuleTemplateMode.basic,
    icon: Icons.watch_outlined,
    extensionId: 'lock-in.extension.wearable',
    extensionLabel: 'Wearable',
    tone: LockinTone.info,
    basicSeed: BasicRuleModel(
      title: 'Heart-Rate Gate',
      whenKind: BasicWhenKind.always,
      companionConditions: [
        FlowNode(
          id: 'comp_wear',
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.wearable,
          title: 'Wearable',
          summary: 'HR < 120 BPM (60m)',
          extensionId: 'lock-in.extension.wearable',
          extensionLabel: 'Wearable',
          params: {'minBpm': 120, 'windowMinutes': 60},
        ),
      ],
      action: BasicActionKind.blockScreen,
      duration: PunishmentDuration.whileTriggered(),
    ),
  ),

  // ── Adult Screen Check (Vision) ──────────────────────────────────────────
  RuleTemplate(
    id: 'ext-vision-adult',
    title: 'Always-On Adult Screen Guard',
    subtitle: 'Vision · On-device screen check · Close & lockout 30m.',
    mode: RuleTemplateMode.basic,
    icon: Icons.visibility_outlined,
    extensionId: 'lock-in.extension.vision.adult',
    extensionLabel: 'Vision',
    tone: LockinTone.danger,
    basicSeed: BasicRuleModel(
      title: 'Adult Screen Guard',
      screenWatch: true,
      visionCategories: {'adult'},
      whenKind: BasicWhenKind.always,
      action: BasicActionKind.closeApp,
      duration: PunishmentDuration.minutes(30),
      stopMedia: true,
      notifyBuddy: true,
    ),
  ),

  // ── Firefox / Browser Keywords ───────────────────────────────────────────
  RuleTemplate(
    id: 'ext-firefox-keywords',
    title: 'Browser Keyword Guard',
    subtitle: 'Firefox · Close & lock browser when restricted keywords appear.',
    mode: RuleTemplateMode.basic,
    icon: Icons.text_fields_rounded,
    extensionId: 'lockin.user.browser.firefox',
    extensionLabel: 'Firefox',
    tone: LockinTone.info,
    basicSeed: BasicRuleModel(
      title: 'Browser Keyword Guard',
      keywords: ['shorts', 'reels'],
      whenKind: BasicWhenKind.always,
      action: BasicActionKind.closeApp,
      duration: PunishmentDuration.minutes(15),
    ),
  ),
];

const _allBlockOptions = <FlowBlockOption>[
  // ── Detection ────────────────────────────────────────────────────────────
  FlowBlockOption(
    category: FlowNodeCategory.detect,
    kind: FlowNodeKind.appOrSite,
    title: 'App or Website',
    subtitle: 'Trigger when selected apps, sites, or lists open',
    icon: Icons.apps_rounded,
    defaultSummary: 'Tap to pick apps or sites',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.detect,
    kind: FlowNodeKind.usageQuota,
    title: 'Usage Quota',
    subtitle: 'Trigger after daily minutes or app opens limit',
    icon: Icons.hourglass_bottom_rounded,
    defaultSummary: 'Used > 30m today',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.detect,
    kind: FlowNodeKind.keywords,
    title: 'Keywords',
    subtitle: 'Trigger when words match in browsers or app UI',
    icon: Icons.text_fields_rounded,
    defaultSummary: 'Tap to add keywords',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.detect,
    kind: FlowNodeKind.screenVision,
    title: 'Adult Screen Check',
    subtitle: 'On-device vision detection across apps',
    icon: Icons.visibility_outlined,
    defaultSummary: 'Adult content · Immediate',
    extensionId: 'lock-in.extension.vision.adult',
    extensionLabel: 'Vision',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.detect,
    kind: FlowNodeKind.drivingSpeed,
    title: 'Driving Speed',
    subtitle: 'Trigger when exceeding speed cap or road limit',
    icon: Icons.directions_car_outlined,
    defaultSummary: 'Over road limit · speed cap · 15s',
    extensionId: 'lock-in.extension.driving',
    extensionLabel: 'Driving',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.detect,
    kind: FlowNodeKind.downloadProtection,
    title: 'Download Protection',
    subtitle: 'Trigger on flagged or unreviewed downloads',
    icon: Icons.download_for_offline_outlined,
    defaultSummary: 'Flagged/risky file · ≥ 1 unreviewed',
    extensionId: 'lock-in.extension.download_protection',
    extensionLabel: 'Downloads',
  ),

  // ── Companion & Context Conditions ───────────────────────────────────────
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.lychnikon,
    title: 'Lychnikon',
    subtitle: 'Require daily prayers or readings completion',
    icon: Icons.local_fire_department_outlined,
    defaultSummary: 'Morning prayers incomplete',
    extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
    extensionLabel: 'Lychnikon',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.calendar,
    title: 'Calendar',
    subtitle: 'Require logging calendar gaps and unlogged time',
    icon: Icons.calendar_today_outlined,
    defaultSummary: 'Gap ≥ 30m',
    extensionId: 'lock-in.extension.calendar',
    extensionLabel: 'Calendar',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.healthConnect,
    title: 'Health Connect',
    subtitle: 'Require workout streak or calorie targets',
    icon: Icons.favorite_border_rounded,
    defaultSummary: 'No workout > 2d',
    extensionId: 'lock-in.extension.health_connect',
    extensionLabel: 'Health',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.wearable,
    title: 'Wearable',
    subtitle: 'Require watch heart-rate threshold in window',
    icon: Icons.watch_outlined,
    defaultSummary: 'HR < 120 BPM (60m)',
    extensionId: 'lock-in.extension.wearable',
    extensionLabel: 'Wearable',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.schedule,
    title: 'Schedule',
    subtitle: 'Restrict to specific hours and days of week',
    icon: Icons.schedule_rounded,
    defaultSummary: '9:00 pm – 7:00 am',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.cooldown,
    title: 'Cooldown',
    subtitle: 'Enforce a rest period after continuous use',
    icon: Icons.timer_outlined,
    defaultSummary: '10m rest after 20m use',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.contextPlace,
    title: 'Location / Places',
    subtitle: 'Require being inside or outside saved places',
    icon: Icons.place_outlined,
    defaultSummary: 'Configure places',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.contextNetwork,
    title: 'Wi-Fi / Network',
    subtitle: 'Match specific Wi-Fi, unknown Wi-Fi, or offline',
    icon: Icons.wifi_rounded,
    defaultSummary: 'Configure networks',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.contextBluetooth,
    title: 'Bluetooth Device',
    subtitle: 'Require a Bluetooth device connected or disconnected',
    icon: Icons.bluetooth_rounded,
    defaultSummary: 'Configure Bluetooth',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.profile,
    title: 'Profile Active',
    subtitle: 'Match only while a chosen profile is active',
    icon: Icons.layers_outlined,
    defaultSummary: 'Pick a profile',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.repeatHits,
    title: 'Repeat Attempts',
    subtitle: 'Trigger starting at attempt #N with daily/rolling reset',
    icon: Icons.repeat_rounded,
    defaultSummary: 'Attempt ≥ 2 · resets daily',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.condition,
    kind: FlowNodeKind.extensionSignal,
    title: 'Extension Signal',
    subtitle: 'Match any raw live signal from installed extensions',
    icon: Icons.sensors_rounded,
    defaultSummary: 'Pick an extension signal',
  ),

  // ── Logic ────────────────────────────────────────────────────────────────
  FlowBlockOption(
    category: FlowNodeCategory.logic,
    kind: FlowNodeKind.logicAll,
    title: 'ALL (AND)',
    subtitle: 'Require every upstream block to match',
    icon: Icons.join_inner_outlined,
    defaultSummary: 'Every upstream must match',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.logic,
    kind: FlowNodeKind.logicAny,
    title: 'ANY (OR)',
    subtitle: 'Fire when any single upstream trigger matches',
    icon: Icons.join_full_outlined,
    defaultSummary: 'Any upstream triggers',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.logic,
    kind: FlowNodeKind.logicNot,
    title: 'NOT (Invert)',
    subtitle: 'Invert an upstream condition result',
    icon: Icons.do_not_disturb_on_outlined,
    defaultSummary: 'Inverts upstream condition',
  ),

  // ── Punishments ──────────────────────────────────────────────────────────
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.blockScreen,
    title: 'Block Apps',
    subtitle: 'Show block cover on chosen or detected targets',
    icon: Icons.block_rounded,
    defaultSummary: 'Detected items · 1h',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.redirect,
    title: 'Redirect to App',
    subtitle: 'Send user to a productive app or in-app surface',
    icon: Icons.turn_right_rounded,
    defaultSummary: 'Tap to pick redirect app',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.ringAlarm,
    title: 'Ring Alarm',
    subtitle: 'Play alarm tone repeatedly until cleared',
    icon: Icons.alarm_rounded,
    defaultSummary: 'Morning Bell · Until cleared',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.mindfulPause,
    title: 'Mindful Pause',
    subtitle: 'Hold screen with a countdown before opening',
    icon: Icons.self_improvement_rounded,
    defaultSummary: '15s countdown',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.closeApp,
    title: 'Close App',
    subtitle: 'Dismiss the app immediately on trigger',
    icon: Icons.close_rounded,
    defaultSummary: 'Detected items · 15m',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.suspendApp,
    title: 'Suspend App',
    subtitle: 'Freeze app icon via Device Owner',
    icon: Icons.pause_circle_outline_rounded,
    defaultSummary: 'Detected items · 1h',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.stopMedia,
    title: 'Stop Media',
    subtitle: 'Pause background media playback immediately',
    icon: Icons.music_off_rounded,
    defaultSummary: 'Detected items · While triggered',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.hideSurface,
    title: 'Hide Surface',
    subtitle: 'Hide matched in-app feeds or tabs without blocking the app',
    icon: Icons.visibility_off_outlined,
    defaultSummary: 'Detected items · While triggered',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.whyPrompt,
    title: 'Why Prompt',
    subtitle: 'Require typing a reason before continuing',
    icon: Icons.edit_note_rounded,
    defaultSummary: 'Min 15 chars',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.timedDelay,
    title: 'Timed Delay',
    subtitle: 'Wait countdown before opening (restart or keep on leave)',
    icon: Icons.hourglass_top_rounded,
    defaultSummary: '15s delay',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.displayFilter,
    title: 'Display Filter',
    subtitle: 'Apply grayscale, screen dimming, or mute notifications',
    icon: Icons.contrast_rounded,
    defaultSummary: 'Grayscale',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.periodicPing,
    title: 'Periodic Ping',
    subtitle: 'Nudge at a fixed interval while the app stays open',
    icon: Icons.notifications_active_outlined,
    defaultSummary: 'Every 5m',
  ),
  FlowBlockOption(
    category: FlowNodeCategory.punish,
    kind: FlowNodeKind.notifyBuddy,
    title: 'Notify Buddy',
    subtitle: 'Send accountability notice to your buddy',
    icon: Icons.people_outline_rounded,
    defaultSummary: 'Immediate notice',
  ),
];
