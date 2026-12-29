import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../deck_page.dart';
import '../gallery_chrome.dart';
import 'active_blocks_slide.dart';
import 'review_slide.dart';

/// Gallery deck for the redesigned Rules v2 UI-first screens.
final rulesV2Deck = <DeckPage>[
  DeckPage('rules_v2_home', 'Rules Home v2', (nav) => buildRulesV2Home(nav)),
  DeckPage(
    'rules_v2_active_blocks',
    'Active Blocks',
    (_) => buildActiveBlocksHome(),
  ),
  DeckPage(
    'rules_v2_active_blocks_screen',
    'Active Blocks Screen',
    (_) => buildActiveBlocksScreen(),
  ),
  DeckPage(
    'rules_v2_new_hub',
    'New Rule Hub v2',
    (nav) => buildNewRuleHub(nav),
  ),
  DeckPage(
    'rules_v2_pick_target',
    'Pick Targets (Redesigned)',
    (nav) => buildPickTargetV2(nav),
  ),
  DeckPage(
    'rules_v2_basic_editor',
    'Basic Rule Editor v2',
    (nav) => buildBasicRuleEditor(nav),
  ),
  DeckPage(
    'rules_v2_basic_sliders_actions',
    'Basic Actions & Sliders',
    (nav) => buildBasicSlidersAndAlarm(nav),
  ),
  DeckPage(
    'rules_v2_add_block_sheet',
    'Add Block Picker Sheet',
    (nav) => buildAddBlockSheetPreview(nav),
  ),
  DeckPage(
    'rules_v2_advanced_mobile',
    'Advanced Flow Canvas (Mobile)',
    (nav) => buildAdvancedMobileCanvas(nav),
  ),
  DeckPage(
    'rules_v2_connect_blocks',
    'Advanced Flow: Connect Blocks',
    (nav) => buildAdvancedConnectBlocks(nav),
  ),
  DeckPage(
    'rules_v2_mobile_inspector',
    'Mobile 75% Frosted Block Inspector',
    (nav) => buildAdvancedMobileInspector(nav),
  ),
  DeckPage(
    'rules_v2_inspector_condition',
    'Condition Block Inspector (Quota)',
    (nav) => buildAdvancedConditionInspector(nav),
  ),
  DeckPage(
    'rules_v2_vision_thresholds',
    'Adult Screen Check Thresholds',
    (nav) => buildAdvancedVisionInspector(nav),
  ),
  DeckPage(
    'rules_v2_advanced_desktop',
    'Advanced Flow Editor (Desktop)',
    (nav) => buildAdvancedDesktopEditor(nav),
    height: 800,
  ),
  DeckPage(
    'rules_v2_advanced_desktop_narrow',
    'Advanced Flow Desktop (Narrow · No Selection)',
    (nav) => buildAdvancedDesktopNarrow(nav),
    height: 800,
  ),
  DeckPage(
    'rules_v2_advanced_desktop_slideover',
    'Advanced Flow Desktop (Narrow · Slide-Over)',
    (nav) => buildAdvancedDesktopSlideOver(nav),
    height: 800,
  ),
  DeckPage(
    'rules_v2_advanced_code_desktop',
    'Advanced Flow Code Editor (Desktop)',
    (nav) => buildAdvancedDesktopCodeEditor(nav),
    height: 800,
  ),
  DeckPage(
    'rules_v2_advanced_split_desktop',
    'Advanced Flow Split View (Desktop)',
    (nav) => buildAdvancedDesktopSplitEditor(nav),
    height: 800,
  ),
  DeckPage(
    'rules_v2_advanced_code_mobile',
    'Advanced Flow Code Editor (Mobile)',
    (nav) => buildAdvancedMobileCodeEditor(nav),
  ),
  DeckPage(
    'rules_v2_simulate_diff',
    'Simulate Impact Diff',
    (nav) => buildSimulateImpactSheet(nav),
  ),
  DeckPage(
    'rules_v2_simulate_screen_watch',
    'Simulate Impact (Screen Check)',
    (nav) => buildScreenWatchSimulation(nav),
  ),
  DeckPage(
    'rules_v2_alarm_sounds',
    'Settings · Alarm Sounds',
    (nav) => buildAlarmSoundsScreen(nav),
  ),
];

const mockInstalledExtensions = <String>{
  'lock-in.extension.social.instagram',
  'lock-in.extension.driving',
  'lock-in.extension.chrisalexanderpop.lychnikon',
  'lock-in.extension.download_protection',
};

Widget buildRulesV2Home([GalleryNav? nav]) {
  return RulesHomeScreen(
    onTab: nav?.onTab,
    usageSummary: UsageSnapshotCard(data: mockUsageSnapshot(), onTap: () {}),
    profiles: const {'work': 'Work', 'weekend': 'Weekend'},
    onCreate: () {},
    onNight: () {},
    onProfiles: () {},
    onOpen: (_) {},
    onEnabled: (_, _) {},
    onExtensions: () {},
    rules: const [
      RuleCardView(
        id: 'night-social',
        tag: 'Enforced',
        tone: LockinTone.accent,
        status: 'Scheduled',
        title: 'Night Social',
        summary: 'Instagram and TikTok are blocked from 9:00 pm to 7:00 am.',
        details: [
          RuleDetail(
            icon: Icons.nightlight_outlined,
            text: 'Nightly, 9:00 pm to 7:00 am',
          ),
        ],
        enabled: true,
        night: true,
      ),
      RuleCardView(
        id: 'morning-prayer-guard',
        tag: 'Flow',
        tone: LockinTone.info,
        status: 'Live',
        title: 'Morning Prayer Guard',
        summary: 'Lychnikon missed · Block Social (2h) + Ring Alarm.',
        details: [
          RuleDetail(
            icon: Icons.account_tree_outlined,
            text: 'Flow · 2 punishments',
          ),
        ],
        enabled: true,
      ),
      RuleCardView(
        id: 'wake-up-alarm',
        tag: 'Alarm',
        tone: LockinTone.danger,
        status: 'Protected',
        title: 'Wake-Up Routine',
        summary:
            'Rings protected alarm at 7:00 am until morning prayers are done.',
        details: [
          RuleDetail(icon: Icons.alarm_rounded, text: 'Daily, 7:00 am'),
        ],
        enabled: true,
      ),
    ],
  );
}

Widget buildNewRuleHub([GalleryNav? nav]) {
  return NewRuleHubScreen(
    onBack: nav?.onBack ?? () {},
    onCreateBasic: () {},
    onCreateFlow: () {},
    onDraftFromSentence: () {},
    onSelectTemplate: (_) {},
    installedExtensionIds: mockInstalledExtensions,
    templates: const [
      RuleTemplate(
        id: 'tpl-ig-reels',
        title: 'Hide Reels & Explore',
        subtitle: 'Instagram · Redirect Reels to DMs, keep messages open.',
        mode: RuleTemplateMode.basic,
        icon: Icons.camera_alt_outlined,
        extensionId: 'lock-in.extension.social.instagram',
        extensionLabel: 'Instagram',
        tone: LockinTone.accent,
      ),
      RuleTemplate(
        id: 'tpl-driving',
        title: 'Speeding Lockout',
        subtitle:
            'Driving · Over limit 15s · Block distractions (1h) + Ring Alarm.',
        mode: RuleTemplateMode.flow,
        icon: Icons.directions_car_outlined,
        extensionId: 'lock-in.extension.driving',
        extensionLabel: 'Driving',
        tone: LockinTone.info,
      ),
      RuleTemplate(
        id: 'tpl-lychnikon-alarm',
        title: 'Wake-Up Routine Alarm',
        subtitle:
            'Lychnikon · Ring protected alarm until morning prayers done.',
        mode: RuleTemplateMode.basic,
        icon: Icons.local_fire_department_outlined,
        extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
        extensionLabel: 'Lychnikon',
        tone: LockinTone.ok,
      ),
      RuleTemplate(
        id: 'tpl-downloads',
        title: 'Risky Download Guard',
        subtitle: 'Downloads · Flagged file · Block browsers until reviewed.',
        mode: RuleTemplateMode.flow,
        icon: Icons.download_for_offline_outlined,
        extensionId: 'lock-in.extension.download_protection',
        extensionLabel: 'Downloads',
        tone: LockinTone.info,
      ),
    ],
  );
}

Widget buildSiteListExceptions([GalleryNav? nav]) {
  return Stack(
    children: [
      buildPickTargetV2(nav),
      const ColoredBox(color: Color(0x8C000000)),
      const Align(
        alignment: Alignment.bottomCenter,
        child: SiteListExceptionsSheet(name: 'Adult', hosts: ['thp.ca']),
      ),
    ],
  );
}

Widget buildBasicRuleEditor([GalleryNav? nav]) {
  return BasicRuleEditorScreen(
    onBack: nav?.onBack ?? () {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToAdvanced: (_) {},
    onAddTarget: () {},
    onAddCondition: () {},
    onPickAlarmTone: () {},
    metadata: const RuleEditorMetadata(
      profiles: {
        'safety': 'Safety',
        'media': 'Media',
        'habits': 'Habits',
        'exams': 'Exams',
      },
      installedExtensionIds: {'lock-in.extension.vision.adult'},
    ),
    initialModel: const BasicRuleModel(
      id: 'ig-evening-guard',
      title: 'Instagram Evening Guard',
      targets: [
        BasicTargetItem(
          id: 'com.instagram.android',
          label: 'Instagram',
          availableSurfaces: ['Reels', 'Explore', 'Stories', 'DMs'],
          selectedSurfaces: ['Reels', 'Explore'],
          badgeColor: 0xFFDC2743,
        ),
      ],
      whenKind: BasicWhenKind.limit,
      limitMinutes: 30,
      companionConditions: [
        FlowNode(
          id: 'comp-lychnikon',
          category: FlowNodeCategory.condition,
          kind: FlowNodeKind.lychnikon,
          title: 'Lychnikon',
          summary: 'While morning routine incomplete',
          extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
          extensionLabel: 'Lychnikon',
        ),
      ],
      action: BasicActionKind.ringAlarm,
      alarmConfig: AlarmAudioConfig(
        toneId: 'morning_bell',
        toneLabel: 'Morning Bell (Default)',
        isProtected: true,
      ),
      alarmClearRule: 'Condition is satisfied',
      notifyBuddy: true,
    ),
  );
}

RuleFlowGraph mockMobileDrivingFlow() {
  return const RuleFlowGraph(
    id: 'driving-focus',
    title: 'Driving & Focus',
    nodes: [
      FlowNode(
        id: 'd1',
        category: FlowNodeCategory.detect,
        kind: FlowNodeKind.drivingSpeed,
        title: 'Driving Speed',
        summary: 'Over limit +10 · 15s',
        extensionId: 'lock-in.extension.driving',
      ),
      FlowNode(
        id: 'd2',
        category: FlowNodeCategory.detect,
        kind: FlowNodeKind.usageQuota,
        title: 'YouTube Quota',
        summary: 'until 30 min in YouTube a day',
        targets: ['YouTube'],
        params: {
          'direction': 'goal',
          'limitMinutes': 30,
          'metric': 'minutes',
          'window': 'day',
          'targetIds': ['com.google.android.youtube'],
          'countedIds': ['com.google.android.youtube'],
          'countedLabels': ['YouTube'],
        },
      ),
      FlowNode(
        id: 'l1',
        category: FlowNodeCategory.logic,
        kind: FlowNodeKind.logicAny,
        title: 'ANY (OR)',
        summary: 'Any upstream trigger fires',
      ),
      FlowNode(
        id: 'c1',
        category: FlowNodeCategory.condition,
        kind: FlowNodeKind.schedule,
        title: 'Schedule',
        summary: 'Weekdays · 7:00 am – 11:00 pm',
      ),
      FlowNode(
        id: 'p1',
        category: FlowNodeCategory.punish,
        kind: FlowNodeKind.blockScreen,
        title: 'Block Social',
        summary: 'Instagram, TikTok · 2h',
        targets: ['Instagram', 'TikTok'],
        duration: PunishmentDuration.minutes(120),
        intention: 'Keep eyes on the road and finish focus block.',
      ),
      FlowNode(
        id: 'p2',
        category: FlowNodeCategory.punish,
        kind: FlowNodeKind.ringAlarm,
        title: 'Ring Alarm',
        summary: 'Protected · Until safe',
        duration: PunishmentDuration.untilCleared(),
        alarmConfig: AlarmAudioConfig(isProtected: true),
      ),
    ],
    edges: [
      FlowEdge(fromId: 'd1', toId: 'l1'),
      FlowEdge(fromId: 'd2', toId: 'l1'),
      FlowEdge(fromId: 'l1', toId: 'c1'),
      FlowEdge(fromId: 'c1', toId: 'p1'),
      FlowEdge(fromId: 'c1', toId: 'p2'),
    ],
  );
}

RuleFlowGraph mockDesktopAccountabilityFlow() {
  return const RuleFlowGraph(
    id: 'morning-accountability',
    title: 'Morning Accountability',
    nodes: [
      FlowNode(
        id: 'd1',
        category: FlowNodeCategory.detect,
        kind: FlowNodeKind.lychnikon,
        title: 'Morning Prayers Missed',
        summary: 'Checks daily by 8:30 am · Fail closed',
        extensionId: 'lock-in.extension.chrisalexanderpop.lychnikon',
        extensionLabel: 'Lychnikon',
      ),
      FlowNode(
        id: 'c1',
        category: FlowNodeCategory.condition,
        kind: FlowNodeKind.schedule,
        title: 'Morning Window',
        summary: 'Mon – Sat · Active until 12:00 pm',
        extensionLabel: 'Schedule',
      ),
      FlowNode(
        id: 'p1',
        category: FlowNodeCategory.punish,
        kind: FlowNodeKind.blockScreen,
        title: 'Block Social & Video',
        summary: 'Social Media, YouTube · 2h',
        targets: ['Social Media', 'YouTube'],
        duration: PunishmentDuration.minutes(120),
        intention: 'Finish morning prayers before opening feeds.',
      ),
      FlowNode(
        id: 'p2',
        category: FlowNodeCategory.punish,
        kind: FlowNodeKind.ringAlarm,
        title: 'Ring Alarm',
        summary: 'Protected audio · Until done',
        duration: PunishmentDuration.untilCleared(),
        alarmConfig: AlarmAudioConfig(isProtected: true),
      ),
    ],
    edges: [
      FlowEdge(fromId: 'd1', toId: 'c1'),
      FlowEdge(fromId: 'c1', toId: 'p1'),
      FlowEdge(fromId: 'c1', toId: 'p2'),
    ],
  );
}

const mockBlockPalette = <FlowBlockOption>[
  FlowBlockOption(
    kind: FlowNodeKind.drivingSpeed,
    category: FlowNodeCategory.detect,
    title: 'Driving Speed',
    subtitle: 'Trigger when exceeding cap or road limit',
    icon: Icons.directions_car_outlined,
    extensionId: 'lock-in.extension.driving',
    extensionLabel: 'Driving',
    defaultSummary: 'Over limit +10 · 15s',
  ),
  FlowBlockOption(
    kind: FlowNodeKind.downloadProtection,
    category: FlowNodeCategory.detect,
    title: 'Download Protection',
    subtitle: 'Trigger on flagged or unreviewed downloads',
    icon: Icons.download_for_offline_outlined,
    extensionId: 'lock-in.extension.download_protection',
    extensionLabel: 'Downloads',
    defaultSummary: 'Flagged file · Until reviewed',
  ),
  FlowBlockOption(
    kind: FlowNodeKind.schedule,
    category: FlowNodeCategory.condition,
    title: 'Schedule',
    subtitle: 'Restrict to specific days and hours',
    icon: Icons.schedule_rounded,
    defaultSummary: 'Weekdays · 9:00 pm – 7:00 am',
  ),
  FlowBlockOption(
    kind: FlowNodeKind.blockScreen,
    category: FlowNodeCategory.punish,
    title: 'Block Apps',
    subtitle: 'Show block screen on chosen or detected targets',
    icon: Icons.block_rounded,
    defaultSummary: 'Detected items · 1h',
  ),
  FlowBlockOption(
    kind: FlowNodeKind.ringAlarm,
    category: FlowNodeCategory.punish,
    title: 'Ring Alarm',
    subtitle: 'Play alarm tone repeatedly until cleared',
    icon: Icons.alarm_rounded,
    defaultSummary: 'Morning Bell · Until cleared',
  ),
];

Widget buildAdvancedMobileCanvas([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockMobileDrivingFlow(),
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAdvancedMobileInspector([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockMobileDrivingFlow(),
    initialSelectedNodeId: 'p1',
    initiallyShowInspector: true,
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAdvancedConnectBlocks([GalleryNav? nav]) {
  final demo = mockDesktopAccountabilityFlow();
  return AdvancedFlowEditorScreen(
    initialGraph: demo.copyWith(
      edges: [
        for (final edge in demo.edges)
          if (edge.toId != 'p2') edge,
        const FlowEdge(fromId: 'c1', toId: 'p1', kind: FlowEdgeKind.clear),
      ],
    ),
    initialSelectedNodeId: 'c1',
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onSimulate: (_) {},
    onSave: (_) {},
  );
}

Widget buildAdvancedDesktopEditor([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockDesktopAccountabilityFlow(),
    initialSelectedNodeId: 'p1',
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onTab: nav?.onTab ?? (_) {},
    onAskAi: (_) {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAdvancedDesktopNarrow([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockMobileDrivingFlow(),
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onTab: nav?.onTab ?? (_) {},
    onAskAi: (_) {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAdvancedDesktopSlideOver([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockDesktopAccountabilityFlow(),
    initialSelectedNodeId: 'p1',
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onTab: nav?.onTab ?? (_) {},
    onAskAi: (_) {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAdvancedDesktopCodeEditor([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockDesktopAccountabilityFlow(),
    initialMode: RuleEditorMode.code,
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onTab: nav?.onTab ?? (_) {},
    onAskAi: (_) {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAdvancedDesktopSplitEditor([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockDesktopAccountabilityFlow(),
    initiallySplitView: true,
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onTab: nav?.onTab ?? (_) {},
    onAskAi: (_) {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAdvancedMobileCodeEditor([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockMobileDrivingFlow(),
    initialMode: RuleEditorMode.code,
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onAskAi: (_) {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAdvancedVisionInspector([GalleryNav? nav]) {
  const graph = RuleFlowGraph(
    title: 'Screen Check',
    nodes: [
      FlowNode(
        id: 'vision',
        category: FlowNodeCategory.detect,
        kind: FlowNodeKind.screenVision,
        title: 'Adult Screen Check',
        summary: 'Adult content',
        params: {
          'categories': ['adult'],
          'falconsLine': 0.62,
        },
      ),
      FlowNode(
        id: 'block',
        category: FlowNodeCategory.punish,
        kind: FlowNodeKind.blockScreen,
        title: 'Block Screen',
        summary: 'Detected app',
        matchDetectedTargets: true,
      ),
    ],
    edges: [FlowEdge(fromId: 'vision', toId: 'block')],
  );
  return AdvancedFlowEditorScreen(
    initialGraph: graph,
    initialSelectedNodeId: 'vision',
    initiallyShowInspector: true,
    metadata: const RuleEditorMetadata(visionPrecision: 'fp16'),
    onBack: nav?.onBack ?? () {},
    onSimulate: (_) {},
    onSave: (_) {},
  );
}

Widget buildScreenWatchSimulation([GalleryNav? nav]) => SimulateImpactSheet(
  data: const SimulateImpactData.unavailable(
    ruleTitle: 'Adult Screen Check',
    reason:
        'Screen Check impact can’t be estimated from past app usage. '
        'The usage history does not contain screenshots or model scores.',
  ),
  onClose: nav?.onBack ?? () {},
  onApply: () {},
);

Widget buildSimulateImpactSheet([GalleryNav? nav]) {
  const m = 60000;
  return SimulateImpactSheet(
    onClose: nav?.onBack ?? () {},
    onApply: () {},
    data: const SimulateImpactData(
      ruleTitle: 'Night Social',
      actualTotalMs: (14 * 60 + 32) * m,
      projectedTotalMs: (10 * 60 + 20) * m,
      newDailyAvgMs: (1 * 60 + 28) * m,
      blocksTriggered: 14,
      alarmsRung: 2,
      rhythmBadge: 'Night drop −82%',
      dailyBars: [
        DailyDiffBarDatum(
          label: 'Mon',
          actualMs: 128 * m,
          projectedMs: 74 * m,
          triggers: 2,
        ),
        DailyDiffBarDatum(
          label: 'Tue',
          actualMs: 148 * m,
          projectedMs: 92 * m,
          triggers: 3,
        ),
        DailyDiffBarDatum(label: 'Wed', actualMs: 102 * m, projectedMs: 70 * m),
        DailyDiffBarDatum(
          label: 'Thu',
          actualMs: 134 * m,
          projectedMs: 85 * m,
          triggers: 3,
        ),
        DailyDiffBarDatum(
          label: 'Fri',
          actualMs: 168 * m,
          projectedMs: 102 * m,
          triggers: 4,
          isHighlighted: true,
        ),
        DailyDiffBarDatum(label: 'Sat', actualMs: 95 * m, projectedMs: 74 * m),
        DailyDiffBarDatum(
          label: 'Sun',
          actualMs: 120 * m,
          projectedMs: 80 * m,
          triggers: 2,
        ),
      ],
      hourlyPoints: [
        HourlyDiffDatum(
          hour: 0,
          actualMinutes: 2,
          projectedMinutes: 1,
          inRuleWindow: true,
        ),
        HourlyDiffDatum(
          hour: 2,
          actualMinutes: 1,
          projectedMinutes: 1,
          inRuleWindow: true,
        ),
        HourlyDiffDatum(
          hour: 4,
          actualMinutes: 1,
          projectedMinutes: 1,
          inRuleWindow: true,
        ),
        HourlyDiffDatum(
          hour: 6,
          actualMinutes: 4,
          projectedMinutes: 4,
          inRuleWindow: true,
        ),
        HourlyDiffDatum(hour: 8, actualMinutes: 14, projectedMinutes: 14),
        HourlyDiffDatum(hour: 10, actualMinutes: 20, projectedMinutes: 20),
        HourlyDiffDatum(hour: 12, actualMinutes: 12, projectedMinutes: 12),
        HourlyDiffDatum(hour: 14, actualMinutes: 14, projectedMinutes: 14),
        HourlyDiffDatum(hour: 16, actualMinutes: 22, projectedMinutes: 22),
        HourlyDiffDatum(hour: 18, actualMinutes: 28, projectedMinutes: 28),
        HourlyDiffDatum(hour: 20, actualMinutes: 35, projectedMinutes: 35),
        HourlyDiffDatum(
          hour: 21,
          actualMinutes: 42,
          projectedMinutes: 6,
          inRuleWindow: true,
        ),
        HourlyDiffDatum(
          hour: 22,
          actualMinutes: 45,
          projectedMinutes: 3,
          inRuleWindow: true,
        ),
        HourlyDiffDatum(
          hour: 23,
          actualMinutes: 24,
          projectedMinutes: 2,
          inRuleWindow: true,
        ),
      ],
      appShifts: [
        AppShiftDatum(
          label: 'Instagram',
          actualMs: (3 * 60 + 14) * m,
          projectedMs: (1 * 60 + 10) * m,
          icon: Icons.camera_alt_outlined,
          badgeColor: Color(0xFFDC2743),
        ),
        AppShiftDatum(
          label: 'TikTok',
          actualMs: (2 * 60 + 8) * m,
          projectedMs: 0,
          icon: Icons.music_note_rounded,
        ),
      ],
    ),
  );
}

Widget buildPickTargetV2([GalleryNav? nav]) {
  return PickTargetScreen(
    onBack: nav?.onBack ?? () {},
    onSave: (_, _, _, _, _) {},
    apps: const [
      RuleTarget(
        name: 'Instagram',
        package: 'com.instagram.android',
        detail: 'com.instagram.android',
        badge: 'Phone',
      ),
      RuleTarget(
        name: 'YouTube',
        package: 'com.google.android.youtube',
        detail: 'com.google.android.youtube',
        badge: 'All devices',
      ),
      RuleTarget(
        name: 'Firefox',
        package: 'org.mozilla.firefox',
        detail: 'org.mozilla.firefox',
        badge: 'Phone',
      ),
      RuleTarget(
        name: 'Discord',
        package: 'com.discord',
        detail: 'com.discord',
        badge: 'Desktop',
      ),
    ],
    selectedAppIds: const {'com.instagram.android'},
    categories: const [
      RuleTarget(
        name: 'Adult Sites',
        package: 'adult',
        detail: 'Blocklist · 1,247 hosts',
        icon: Icons.shield_rounded,
        kind: 'list',
      ),
      RuleTarget(
        name: 'Anime Sites',
        package: 'anime',
        detail: 'Blocklist · 412 hosts',
        icon: Icons.shield_rounded,
        kind: 'list',
      ),
    ],
    selectedListIds: const {'adult'},
    listAllows: const {
      'adult': ['thp.ca'],
    },
    surfaces: const [
      RuleTarget(
        name: 'YouTube Shorts',
        package: 'youtube.com/shorts',
        detail: 'youtube.com/shorts',
        icon: Icons.smart_display_outlined,
        kind: 'host',
      ),
    ],
  );
}

Widget buildBasicSlidersAndAlarm([GalleryNav? nav]) {
  return BasicRuleEditorScreen(
    onBack: nav?.onBack ?? () {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToAdvanced: (_) {},
    onAddTarget: () {},
    onAddCondition: () {},
    metadata: RuleEditorMetadata(
      alarmSounds: const [
        (id: 'morning_bell', name: 'Morning Bell (Default)'),
        (id: 'custom_chime', name: 'Orthodox Bell.mp3'),
      ],
      onManageAlarmSounds: () {},
    ),
    initialModel: const BasicRuleModel(
      id: 'alarm-slider-demo',
      title: 'Evening Cooldown & Alarm',
      whenKind: BasicWhenKind.cooldown,
      useMinutes: 20,
      restMinutes: 15,
      action: BasicActionKind.ringAlarm,
      duration: PunishmentDuration.minutes(30),
      alarmConfig: AlarmAudioConfig(
        toneId: 'custom_chime',
        toneLabel: 'Orthodox Bell.mp3',
        volumePercent: 85,
        repeatIntervalMinutes: 5,
      ),
    ),
  );
}

Widget buildAddBlockSheetPreview([GalleryNav? nav]) {
  return Stack(
    children: [
      buildAdvancedMobileCanvas(nav),
      Positioned.fill(
        child: ColoredBox(
          color: Colors.black.withValues(alpha: 0.55),
          child: Align(
            alignment: Alignment.bottomCenter,
            child: AddBlockPickerSheet(
              options: mockBlockPalette,
              installedExtensionIds: mockInstalledExtensions,
              onSelect: (_) {},
            ),
          ),
        ),
      ),
    ],
  );
}

Widget buildAdvancedConditionInspector([GalleryNav? nav]) {
  return AdvancedFlowEditorScreen(
    initialGraph: mockMobileDrivingFlow(),
    initialSelectedNodeId: 'd2',
    initiallyShowInspector: true,
    availableBlocks: mockBlockPalette,
    installedExtensionIds: mockInstalledExtensions,
    onBack: nav?.onBack ?? () {},
    onSimulate: (_) {},
    onSave: (_) {},
    onSwitchToBasic: (_) {},
  );
}

Widget buildAlarmSoundsScreen([GalleryNav? nav]) {
  return AlarmSoundsScreen(
    onBack: nav?.onBack ?? () {},
    onTab: nav?.onTab ?? (_) {},
    onUpload: () {},
    onPreview: (_) {},
    onStopPreview: () {},
    onRemove: (_) {},
    playingId: 'u1',
    previewVolume: 85,
    onPreviewVolumeChanged: (_) {},
    sounds: const [
      AlarmSoundItem(id: 'u1', name: 'Orthodox Bell.mp3', ext: 'mp3'),
      AlarmSoundItem(id: 'u2', name: 'Klaxon Siren.wav', ext: 'wav'),
    ],
  );
}
