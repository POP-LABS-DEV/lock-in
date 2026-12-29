import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../deck_page.dart';
import 'keyword_rules.dart';
import 'night_slide.dart';
import 'review_slide.dart';

final rulesDeck = <DeckPage>[
  DeckPage(
    'rules',
    'Rules',
    (nav) => RulesHomeScreen(
      onTab: nav.onTab,
      usageSummary: UsageSnapshotCard(data: mockUsageSnapshot(), onTap: () {}),
      rules: _homeRules,
      profiles: _profileNames,
      onNight: () {},
      onAlarms: () {},
      onProfiles: () {},
      onBlocking: () {},
      onReview: () {},
      onDraft: () {},
    ),
    height: 1360,
  ),
  DeckPage(
    'rules_cards_polished',
    'Rules cards polished',
    (nav) => RulesHomeScreen(
      onTab: nav.onTab,
      protection: const ProtectionStrip(
        on: true,
        title: 'Protection on',
        detail: 'Guarding Settings, VPN tile, and 2 more.',
      ),
      usageSummary: UsageSnapshotCard(
        data: const UsageSnapshotData(
          todayMs: 5 * 3600000 + 54 * 60000,
          weekMs: 28 * 3600000 + 15 * 60000,
          blocksToday: 3,
          dailySeries: [180, 240, 210, 310, 275, 290, 354],
          topApps: [
            UsageSnapshotApp(name: 'YouTube', icon: Icons.play_arrow_rounded),
            UsageSnapshotApp(name: 'Reddit', icon: Icons.forum_outlined),
            UsageSnapshotApp(name: 'Discord', icon: Icons.headset_mic_outlined),
          ],
        ),
        onTap: () {},
      ),
      activeBlocks: ActiveBlocksCard(
        groups: const [
          ActiveBlockGroupView(
            flowId: 'evening',
            title: 'Evening Prayers',
            cause: 'Missed evening prayer',
            entries: [
              ActiveBlockEntry(
                id: 'evening-discord',
                flowId: 'evening',
                targetKey: 'com.discord',
                title: 'Discord',
                untilLabel: 'Until Thursday 4:00 AM',
                untilUnixMs: 1,
                icon: Icons.forum_outlined,
              ),
              ActiveBlockEntry(
                id: 'evening-namida',
                flowId: 'evening',
                targetKey: 'com.msob7y.namida',
                title: 'Namida',
                untilLabel: 'Until Thursday 4:00 AM',
                untilUnixMs: 1,
                icon: Icons.library_music_outlined,
              ),
            ],
          ),
        ],
        onOpen: () {},
      ),
      rules: _homeRules,
      profiles: _profileNames,
      onNight: () {},
      onProfiles: () {},
    ),
    height: 1120,
  ),
  DeckPage(
    'rules_linux_wide',
    'Rules Linux wide',
    (nav) => RulesHomeScreen(
      onTab: nav.onTab,
      onSync: () {},
      protection: const ProtectionStrip(
        on: true,
        title: 'Protection on',
        detail: 'Lock-In daemon is guarding this computer.',
      ),
      usageSummary: UsageSnapshotCard(
        data: const UsageSnapshotData(
          todayMs: 5 * 3600000 + 54 * 60000,
          weekMs: 28 * 3600000 + 15 * 60000,
          blocksToday: 3,
          dailySeries: [180, 240, 210, 310, 275, 290, 354],
          topApps: [
            UsageSnapshotApp(name: 'YouTube', icon: Icons.play_arrow_rounded),
            UsageSnapshotApp(name: 'Reddit', icon: Icons.forum_outlined),
            UsageSnapshotApp(name: 'Discord', icon: Icons.headset_mic_outlined),
          ],
        ),
        onTap: () {},
      ),
      activeBlocks: ActiveBlocksCard(
        groups: const [
          ActiveBlockGroupView(
            flowId: 'evening',
            title: 'Evening Prayers',
            cause: 'Missed evening prayer',
            entries: [
              ActiveBlockEntry(
                id: 'evening-discord',
                flowId: 'evening',
                targetKey: 'com.discord',
                title: 'Discord',
                untilLabel: 'Until Thursday 4:00 AM',
                untilUnixMs: 1,
                icon: Icons.forum_outlined,
              ),
              ActiveBlockEntry(
                id: 'evening-namida',
                flowId: 'evening',
                targetKey: 'com.msob7y.namida',
                title: 'Namida',
                untilLabel: 'Until Thursday 4:00 AM',
                untilUnixMs: 1,
                icon: Icons.library_music_outlined,
              ),
            ],
          ),
        ],
        onOpen: () {},
      ),
      rules: _homeRules,
      profiles: _profileNames,
      onNetwork: () {},
      onNight: () {},
      onProfiles: () {},
      onReview: () {},
      onBrowsers: () {},
      onDevices: () {},
    ),
    height: 920,
  ),
  DeckPage(
    'rules_pending',
    'Pending rule',
    (nav) => RulesHomeScreen(
      onTab: nav.onTab,
      rules: const [
        RuleCardView(
          id: 'evening',
          tag: 'Enforced',
          title: 'Evening Prayers',
          summary: 'Discord stays blocked until evening prayers are done.',
          pending: true,
        ),
      ],
    ),
    height: 720,
  ),
  DeckPage(
    'rule_pending_discard',
    'Discard pending change',
    (nav) => BasicRuleEditorScreen(
      onBack: nav.onBack,
      initialModel: const BasicRuleModel(
        id: 'evening',
        title: 'Evening Prayers',
      ),
      pendingSentence: 'Turn this rule off.',
      onDiscardPending: () {},
    ),
    height: 980,
  ),
  ...keywordRules,
  DeckPage(
    'rule_editor',
    'Rule editor',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _editorDraft,
      profiles: _profileNames,
    ),
    height: 2280,
    light: true,
  ),
  DeckPage(
    'rule_editor_facts',
    'Rule editor facts',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _factsDraft,
      profiles: _profileNames,
      signalChoices: _prayerFacts,
    ),
    height: 3200,
  ),
  DeckPage(
    'rule_editor_packs',
    'Rule editor packs',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _packsDraft,
      profiles: _profileNames,
      packFields: _packFields,
    ),
    height: 2800,
  ),
  DeckPage(
    'rule_site_lists',
    'Rule site lists',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _siteListsDraft,
      profiles: _profileNames,
      packFields: _siteListPackFields,
    ),
    height: 2800,
  ),
  DeckPage(
    'rule_basic',
    'Rule basic',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _basicDraft,
      profiles: _profileNames,
      onAddApp: (_) async => null,
    ),
    height: 1320,
    light: true,
  ),
  DeckPage(
    'rule_advanced',
    'Rule advanced',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _advancedDraft,
      profiles: _profileNames,
      visionPrecision: 'fp16',
      viceCategories: _visionCategories,
      packFields: _siteListPackFields,
      onAddApp: (_) async => null,
    ),
    height: 4980,
    light: true,
  ),
  DeckPage(
    'rule_advanced_gates',
    'Rule advanced gates',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _gatesDraft,
      profiles: _profileNames,
      whenEditable: false,
      nestedGate: _mockNestedGate,
      onAddApp: (_) async => null,
    ),
    height: 2950,
  ),
  DeckPage(
    'rule_vision',
    'Rule vision',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _visionDraft,
      profiles: _profileNames,
      visionPrecision: 'fp16',
      viceCategories: _visionCategories,
      onAddApp: (_) async => null,
    ),
    height: 3250,
  ),
  DeckPage(
    'rule_preview_strip',
    'Rule preview strip',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: _basicDraft,
      profiles: _profileNames,
      preview: _mockPreviewStrip,
      onPreviewRequest: (_, _) {},
      replayDays: _mockReplayDays,
    ),
    height: 844,
  ),
  DeckPage(
    'rule_preview_now',
    'Rule preview now',
    (nav) => PreviewSheet(
      view: _mockPreviewNow,
      tab: PreviewTab.now,
      onRequest: (_) {},
      targets: _basicDraft.targets,
      replayDays: _mockReplayDays,
    ),
    height: 920,
  ),
  DeckPage(
    'rule_preview_whatif',
    'Rule preview what if',
    (nav) => PreviewSheet(
      view: _mockPreviewWhatIf,
      tab: PreviewTab.whatIf,
      onRequest: (_) {},
      targets: _basicDraft.targets,
      replayDays: _mockReplayDays,
    ),
    height: 1180,
  ),
  DeckPage(
    'rule_preview_replay',
    'Rule preview replay',
    (nav) => PreviewSheet(
      view: _mockPreviewReplay,
      tab: PreviewTab.replay,
      onRequest: (_) {},
      targets: _basicDraft.targets,
      replayDays: _mockReplayDays,
    ),
    height: 1120,
  ),
  DeckPage(
    'rule_preview_diff',
    'Rule preview diff',
    (nav) => PreviewSheet(
      view: _mockPreviewDiff,
      tab: PreviewTab.replay,
      onRequest: (_) {},
      targets: _basicDraft.targets,
      replayDays: _mockReplayDays,
    ),
    height: 1120,
  ),
  DeckPage(
    'rule_draft',
    'Rule draft',
    (nav) => RuleDraftScreen(
      onBack: nav.onBack,
      draft: _draftPreviewRule,
      draftTitle: 'Evening Social Guard',
      simulatedVerdict: 'Applied. Will Block.',
      simulatedEffects: const ['Block at launch', '15 min lockout'],
      simulationApplied: true,
      simulationWillBlock: true,
      hasExistingDraft: true,
      onDraft: () {},
      onEdit: () {},
      onSave: () {},
      onSelectStarter: (_) {},
    ),
    height: 1100,
  ),
  DeckPage(
    'rule_editor_vision',
    'Rule editor vision',
    (nav) => RuleEditorScreen(
      onBack: nav.onBack,
      draft: const RuleDraft(screenWatch: true),
      profiles: _profileNames,
      visionPrecision: 'fp16',
      viceCategories: _visionCategories,
    ),
    height: 3200,
    light: true,
  ),
  DeckPage(
    'pick_target',
    'Pick targets',
    (nav) => PickTargetScreen(
      onBack: nav.onBack,
      apps: _installed,
      surfaces: _webSurfaces,
      categories: _categories,
      selectedAppIds: const {
        'com.instagram.android',
        'com.zhiliaoapp.musically',
      },
      selectedSurfaceIds: const {'youtube.com/shorts'},
      selectedListIds: const {'adult'},
    ),
    height: 1180,
  ),
  DeckPage(
    'profiles',
    'Profiles',
    (nav) => ProfilesScreen(
      onBack: nav.onBack,
      active: _nightProfile,
      others: _otherProfiles,
      onEnabled: (_, _) {},
    ),
    height: 920,
  ),
  DeckPage(
    'profile_editor',
    'Profile editor',
    (nav) => ProfileEditorScreen(
      onBack: nav.onBack,
      draft: _workDraft,
      showDeviceScope: true,
      onSave: (_) {},
      onRemove: () {},
    ),
    height: 1460,
  ),
  DeckPage(
    'night',
    'Night Contract',
    (nav) => NightSlide(nav: nav),
    height: 1840,
  ),
  DeckPage(
    'night_editor',
    'Night editor',
    (nav) => NightEditorScreen(
      onBack: nav.onBack,
      draft: _nightDraft,
      onAllowed: (_) async => null,
    ),
    height: 1500,
  ),
  DeckPage(
    'allowed_at_night',
    'Allowed at night',
    (nav) => AllowedAtNightScreen(
      onBack: nav.onBack,
      always: _alwaysAllowed,
      headphones: _headphones,
      closeOnDisconnect: true,
      onCloseOnDisconnect: (_) {},
    ),
    height: 960,
  ),
  DeckPage(
    'blocking_defaults',
    'Blocking defaults',
    (nav) => BlockingDefaultsScreen(onBack: nav.onBack),
    height: 1200,
  ),
  DeckPage(
    'alarms',
    'Alarms',
    (nav) => AlarmsScreen(
      onBack: nav.onBack,
      alarms: _alarmRows,
      onAdd: () {},
      onEnabled: (_, _) {},
    ),
    height: 480,
  ),
  DeckPage(
    'alarm_editor',
    'Alarm editor',
    (nav) => AlarmEditorScreen(
      onBack: nav.onBack,
      draft: _alarmDraft,
      profiles: _profileNames,
      onRemove: () {},
      onPreview: (_, _) async {},
      onStopPreview: () {},
    ),
    height: 2200,
  ),
  DeckPage(
    'alarm_sound_sheet',
    'Alarm sound sheet',
    (nav) => AlarmSoundSheet(
      sounds: _alarmSounds,
      selected: _alarmSounds.first.uuid,
    ),
    height: 480,
  ),
  DeckPage(
    'review',
    'Review',
    (nav) => ReviewScreen(
      onBack: nav.onBack,
      week: mockReviewWeek(),
      onSuggestion: (_) {},
      onCreateRuleForApp: (_) {},
    ),
    height: 2560,
    light: true,
  ),
  DeckPage(
    'review_day',
    'Review day',
    (nav) => ReviewScreen(
      onBack: nav.onBack,
      week: mockReviewWeek(),
      initialDayIndex: 4,
      onSuggestion: (_) {},
      onCreateRuleForApp: (_) {},
    ),
    height: 1960,
  ),
  DeckPage(
    'review_empty',
    'Review empty',
    (nav) => ReviewScreen(
      onBack: nav.onBack,
      week: const ReviewWeek(usageAccess: false),
      onUsageAccess: () {},
    ),
    height: 620,
  ),
  DeckPage(
    'held_install',
    'Held install',
    (nav) => Column(
      children: [
        for (final kind in HeldInstallKind.values)
          SizedBox(
            height: kind == HeldInstallKind.classify ? 520 : 280,
            child: HeldInstallScreen(
              label: 'Slots',
              kind: kind,
              category: kind == HeldInstallKind.classify ? 'gambling' : null,
              onBack: nav.onBack,
            ),
          ),
      ],
    ),
    height: 800,
  ),
];

const _profileNames = {'work': 'Work', 'weekend': 'Weekend'};

const _workDraft = ProfileDraft(
  id: 'work',
  name: 'Work',
  scheduled: true,
  startMinute: 8 * 60 + 30,
  rules: ['Reddit is allowed 20 minutes a day.', 'YouTube and X are blocked.'],
);

const _homeRules = <RuleCardView>[
  RuleCardView(
    id: 'social',
    tag: 'Enforced',
    tone: LockinTone.accent,
    status: 'Scheduled',
    title: 'Night Social',
    summary: 'Instagram and TikTok are blocked from 9:00 pm to 7:00 am.',
    night: true,
    details: [
      RuleDetail(
        icon: Icons.nightlight_outlined,
        text: 'Nightly, 9:00 pm to 7:00 am',
      ),
    ],
  ),
  RuleCardView(
    id: 'reddit',
    tag: 'Restricted',
    tone: LockinTone.info,
    title: 'Reddit Daily',
    summary: 'Reddit is allowed 20 minutes a day.',
    profileId: 'work',
    meter: 0.4,
    meterLabel: '8 minutes used',
    meterTrailing: '12 minutes left',
    details: [RuleDetail(icon: Icons.timelapse, text: 'Resets at midnight')],
  ),
  RuleCardView(
    id: 'shorts',
    tag: 'Isolated',
    tone: LockinTone.ok,
    status: 'Live',
    title: 'YouTube Shorts',
    summary: 'YouTube Shorts are hidden. The rest of YouTube stays open.',
    details: [RuleDetail(icon: Icons.layers_outlined, text: 'Always on')],
  ),
];

const _packFields = <PackField>[
  PackField(
    extensionId: 'lock-in.extension.list.basic',
    title: 'Block site list',
    kind: 'list',
    choices: [(key: 'basic', label: 'Basic')],
  ),
  PackField(
    extensionId: 'lock-in.extension.list.ads',
    title: 'Block site list',
    kind: 'list',
    choices: [(key: 'ads', label: 'Ads')],
  ),
  PackField(
    extensionId: 'lock-in.extension.list.anime-sites',
    title: 'Block site list',
    kind: 'list',
    choices: [(key: 'anime-sites', label: 'Anime Sites')],
  ),
];

const _packsDraft = RuleDraft(
  targets: [
    RuleTarget(
      name: 'Instagram',
      package: 'com.instagram.android',
      icon: Icons.camera_alt_outlined,
    ),
    RuleTarget(
      name: 'Ads',
      package: 'ads',
      kind: 'list',
      extensionId: 'lock-in.extension.list.ads',
    ),
    RuleTarget(
      name: 'Anime Sites',
      package: 'anime-sites',
      kind: 'list',
      extensionId: 'lock-in.extension.list.anime-sites',
    ),
  ],
  sampleIntervalMs: 30000,
  precision: 1,
  profileId: 'work',
);

const _prayerId = 'lock-in.extension.chrisalexanderpop.lychnikon';

const _prayerFacts = <RuleSignalChoice>[
  RuleSignalChoice(
    extensionId: _prayerId,
    id: 'morning_done',
    label: 'Morning done',
    number: false,
  ),
  RuleSignalChoice(
    extensionId: _prayerId,
    id: 'morning_enabled',
    label: 'Morning enabled',
    number: false,
  ),
  RuleSignalChoice(
    extensionId: _prayerId,
    id: 'morning_days_since_miss',
    label: 'Days since a missed morning',
    number: true,
  ),
  RuleSignalChoice(
    extensionId: _prayerId,
    id: 'evening_done',
    label: 'Evening done',
    number: false,
  ),
];

const _factsDraft = RuleDraft(
  targets: [
    RuleTarget(
      name: 'Instagram',
      package: 'com.instagram.android',
      icon: Icons.camera_alt_outlined,
    ),
  ],
  when: 1,
  signals: [
    RuleSignalClause(
      extensionId: _prayerId,
      signalId: 'morning_done',
      label: 'Morning done',
      boolValue: false,
    ),
    RuleSignalClause(
      extensionId: _prayerId,
      signalId: 'morning_days_since_miss',
      label: 'Days since a missed morning',
      number: true,
      op: RuleSignalOp.lt,
      intValue: 2,
    ),
  ],
);

const _editorDraft = RuleDraft(
  targets: [
    RuleTarget(
      name: 'Instagram',
      package: 'com.instagram.android',
      icon: Icons.camera_alt_outlined,
    ),
    RuleTarget(
      name: 'TikTok',
      package: 'com.zhiliaoapp.musically',
      icon: Icons.music_note_outlined,
    ),
  ],
  redirectName: 'Kindle',
  buddyTitle: 'Tell Test Buddy on a breach',
  buddySubtitle: 'Test Buddy gets a notice',
  profileId: 'work',
  overlap: 'This overlaps the Instagram night rule, which blocks at 8:30. This one wins after 9:00.',
  pill: 'Locked',
);

const _siteListPackFields = <PackField>[
  PackField(
    extensionId: 'lock-in.extension.list.ads',
    title: 'Block site list',
    kind: 'list',
    choices: [(key: 'ads', label: 'Ads')],
  ),
  PackField(
    extensionId: 'lock-in.extension.list.gambling',
    title: 'Block site list',
    kind: 'list',
    choices: [(key: 'gambling', label: 'Gambling')],
  ),
  PackField(
    extensionId: 'lock-in.extension.list.anime-sites',
    title: 'Block site list',
    kind: 'list',
    choices: [(key: 'anime-sites', label: 'Anime Sites')],
  ),
];

const _siteListsDraft = RuleDraft(
  id: 'rule-site-lists',
  title: 'Distracting websites',
  buddy: false,
  targets: [
    RuleTarget(
      name: 'Ads',
      package: 'ads',
      kind: 'list',
      extensionId: 'lock-in.extension.list.ads',
    ),
    RuleTarget(
      name: 'Gambling',
      package: 'gambling',
      kind: 'list',
      extensionId: 'lock-in.extension.list.gambling',
    ),
    RuleTarget(
      name: 'Anime Sites',
      package: 'anime-sites',
      kind: 'list',
      extensionId: 'lock-in.extension.list.anime-sites',
    ),
  ],
);

const _basicDraft = RuleDraft(
  id: 'rule-basic',
  title: 'Evening social block',
  buddy: false,
  targets: [
    RuleTarget(
      name: 'Instagram',
      package: 'com.instagram.android',
      icon: Icons.camera_alt_outlined,
    ),
    RuleTarget(
      name: 'TikTok',
      package: 'com.zhiliaoapp.musically',
      icon: Icons.music_note_outlined,
    ),
  ],
  when: 1,
  startMinute: 21 * 60,
  endMinute: 7 * 60,
  action: 'launch',
  lockoutMinutes: 15,
  intention: 'Read a book instead',
);

const _draftPreviewRule = RuleDraft(
  id: 'rule-evening-social',
  title: 'Evening Social Guard',
  summary: 'Instagram and TikTok are blocked for 15m from 9:00 pm to 7:00 am.',
  buddy: false,
  targets: [
    RuleTarget(
      name: 'Instagram',
      package: 'com.instagram.android',
      icon: Icons.camera_alt_outlined,
    ),
    RuleTarget(
      name: 'TikTok',
      package: 'com.zhiliaoapp.musically',
      icon: Icons.music_note_outlined,
    ),
  ],
  when: 1,
  startMinute: 21 * 60,
  endMinute: 7 * 60,
  action: 'launch',
  lockoutMinutes: 15,
);

const _advancedDraft = RuleDraft(
  id: 'rule-advanced',
  title: 'Full evening guard',
  targets: [
    RuleTarget(
      name: 'Instagram',
      package: 'com.instagram.android',
      icon: Icons.camera_alt_outlined,
    ),
  ],
  when: 2,
  limitMinutes: 20,
  action: 'launch',
  lockoutMinutes: 15,
  laterAction: 'close',
  laterAfter: 3,
  pause: true,
  pauseSeconds: 15,
  buddy: true,
  buddyTitle: 'Tell Test Buddy on a breach',
  buddySubtitle: 'Test Buddy gets a notice',
  profileId: 'work',
  keywords: ['reels', 'explore'],
  screenWatch: true,
  sampleIntervalMs: 10000,
  visionCategories: {'adult', 'gambling'},
  visionAppWhitelist: ['com.instagram.android'],
  domainExceptions: [
    RuleTarget(
      name: 'docs.google.com',
      package: 'docs.google.com',
      kind: 'host',
    ),
  ],
);

const _gatesDraft = RuleDraft(
  id: 'rule-gates',
  summary: 'Instagram is blocked between 9:00 pm and 7:00 am or after 20 min.',
  buddy: false,
  when: 2,
  limitMinutes: 20,
  lockoutMinutes: 15,
  targets: [
    RuleTarget(
      name: 'Instagram',
      package: 'com.instagram.android',
      icon: Icons.camera_alt_outlined,
    ),
  ],
);

const _mockNestedGate = NestedGateView(
  group: 'ALL',
  lines: [
    NestedGateLine(title: 'Schedule', detail: 'Mon–Fri, 21:00 to 07:00'),
    NestedGateLine(title: 'ANY', detail: '2 conditions', depth: 1, root: 0),
    NestedGateLine(title: 'Quota', quotaLimit: true),
  ],
);

const _visionDraft = RuleDraft(
  id: 'rule-vision',
  title: 'Screen guard',
  buddy: false,
  targets: [
    RuleTarget(
      name: 'Instagram',
      package: 'com.instagram.android',
      icon: Icons.camera_alt_outlined,
    ),
  ],
  screenWatch: true,
  sampleIntervalMs: 10000,
  visionCategories: {'adult', 'gambling'},
  visionAppWhitelist: ['com.instagram.android'],
  visionAppBlacklist: ['com.example.bank'],
);

final _mockReplayDays = <DateTime>[
  DateTime(2026, 11, 10),
  DateTime(2026, 11, 9),
  DateTime(2026, 11, 8),
];

const _mockPreviewStrip = RulePreviewView(
  verdict: PreviewVerdict.blocks,
  headline: 'Would block Instagram now',
  nextBoundary: 'Blocked until 7:00 am',
  diff: PreviewDiff(
    draftBlocks: 5,
    draftBlockedMinutes: 42,
    savedBlocks: 2,
    savedBlockedMinutes: 15,
  ),
);

final _mockPreviewNow = RulePreviewView(
  verdict: PreviewVerdict.blocks,
  headline: 'Would block Instagram at 9:12 pm',
  nextBoundary: 'Next rule change at 7:00 am (window ends)',
  effects: const ['Block at launch', '15 min lockout', 'Notify buddy'],
  diagnostics: const ['Matched Night window (9:00 pm–7:00 am)'],
  quotaLimitMinutes: 30,
  scheduleWindows: const [(21 * 60, 7 * 60)],
  spans: [
    PreviewUsageSpan(
      start: DateTime(2026, 11, 10, 12, 15),
      length: const Duration(minutes: 18),
      appLabel: 'Instagram',
      blocked: false,
    ),
    PreviewUsageSpan(
      start: DateTime(2026, 11, 10, 21, 12),
      length: const Duration(minutes: 15),
      appLabel: 'Instagram',
      blocked: true,
    ),
  ],
);

final _mockPreviewWhatIf = RulePreviewView(
  verdict: PreviewVerdict.blocks,
  headline: 'Would block Instagram after 15 min session',
  nextBoundary: 'Lockout lasts 15 min after block',
  effects: ['Block at launch', '15 min lockout'],
  quotaLimitMinutes: 30,
  scheduleWindows: const [(21 * 60, 7 * 60)],
  spans: [
    PreviewUsageSpan(
      start: DateTime(2026, 11, 10, 14, 0),
      length: const Duration(minutes: 30),
      appLabel: 'Instagram',
      blocked: false,
    ),
    PreviewUsageSpan(
      start: DateTime(2026, 11, 10, 21, 12),
      length: const Duration(minutes: 15),
      appLabel: 'Instagram',
      blocked: true,
    ),
  ],
  events: [
    PreviewEvent(
      at: DateTime(2026, 11, 10, 21, 12),
      appLabel: 'Instagram',
      effect: 'Blocked at launch · 15 min lockout',
      verdict: PreviewVerdict.blocks,
    ),
  ],
);

final _mockPreviewReplay = RulePreviewView(
  verdict: PreviewVerdict.blocks,
  headline: 'Would block Instagram 5 times (42 min kept away)',
  provenance: 'Replayed from your Tue usage, starting at zero at 4:00 am. Attempts and lockouts from earlier days are not included.',
  quotaLimitMinutes: 30,
  scheduleWindows: const [(21 * 60, 7 * 60)],
  diff: const PreviewDiff(
    draftBlocks: 5,
    draftBlockedMinutes: 42,
    savedBlocks: 2,
    savedBlockedMinutes: 15,
  ),
  spans: [
    PreviewUsageSpan(
      start: DateTime(2026, 11, 10, 8, 15),
      length: const Duration(minutes: 12),
      appLabel: 'Instagram',
      blocked: false,
    ),
    PreviewUsageSpan(
      start: DateTime(2026, 11, 10, 12, 30),
      length: const Duration(minutes: 18),
      appLabel: 'Instagram',
      blocked: false,
    ),
    PreviewUsageSpan(
      start: DateTime(2026, 11, 10, 21, 12),
      length: const Duration(minutes: 25),
      appLabel: 'Instagram',
      blocked: true,
    ),
    PreviewUsageSpan(
      start: DateTime(2026, 11, 10, 22, 5),
      length: const Duration(minutes: 17),
      appLabel: 'Instagram',
      blocked: true,
    ),
  ],
  events: [
    PreviewEvent(
      at: DateTime(2026, 11, 10, 21, 12),
      appLabel: 'Instagram',
      effect: 'Blocked at launch · 15 min lockout',
      verdict: PreviewVerdict.blocks,
    ),
    PreviewEvent(
      at: DateTime(2026, 11, 10, 22, 5),
      appLabel: 'Instagram',
      effect: 'Blocked during lockout · rest of window',
      verdict: PreviewVerdict.blocks,
    ),
  ],
);

final _mockPreviewDiff = RulePreviewView(
  verdict: PreviewVerdict.blocks,
  headline: 'Draft blocks 5× (42 min) vs Saved 2× (15 min)',
  provenance: 'Replayed from your Tue usage, starting at zero at 4:00 am. Attempts and lockouts from earlier days are not included.',
  quotaLimitMinutes: 30,
  scheduleWindows: const [(21 * 60, 7 * 60)],
  diff: const PreviewDiff(
    draftBlocks: 5,
    draftBlockedMinutes: 42,
    savedBlocks: 2,
    savedBlockedMinutes: 15,
  ),
  spans: _mockPreviewReplay.spans,
  events: _mockPreviewReplay.events,
);

const _installed = <RuleTarget>[
  RuleTarget(
    name: 'Instagram',
    package: 'com.instagram.android',
    detail: 'com.instagram.android',
    icon: Icons.camera_alt_outlined,
  ),
  RuleTarget(
    name: 'TikTok',
    package: 'com.zhiliaoapp.musically',
    detail: 'com.zhiliaoapp.musically',
    icon: Icons.music_note_outlined,
  ),
  RuleTarget(
    name: 'X',
    package: 'com.twitter.android',
    detail: 'com.twitter.android',
    icon: Icons.alternate_email_rounded,
  ),
  RuleTarget(
    name: 'Reddit',
    package: 'com.reddit.frontpage',
    detail: 'com.reddit.frontpage',
    icon: Icons.forum_outlined,
  ),
  RuleTarget(
    name: 'Facebook',
    package: 'com.facebook.katana',
    detail: 'com.facebook.katana',
    icon: Icons.groups_outlined,
  ),
  RuleTarget(name: 'Duolingo', package: 'com.duolingo', detail: 'com.duolingo'),
];

const _webSurfaces = <RuleTarget>[
  RuleTarget(
    name: 'YouTube Shorts',
    package: 'youtube.com/shorts',
    detail: 'youtube.com/shorts',
    icon: Icons.smart_display_outlined,
    kind: 'host',
  ),
  RuleTarget(
    name: 'Instagram Reels',
    package: 'instagram.com/reels',
    detail: 'instagram.com/reels',
    icon: Icons.smart_display_outlined,
    kind: 'host',
  ),
  RuleTarget(
    name: 'TikTok For You',
    package: 'tiktok.com/foryou',
    detail: 'tiktok.com/foryou',
    icon: Icons.smart_display_outlined,
    kind: 'host',
  ),
];

const _categories = <RuleTarget>[
  RuleTarget(
    name: 'Adult content',
    package: 'adult',
    detail: 'Blocklist: Adult content (1,247 hosts)',
    icon: Icons.shield_rounded,
    kind: 'list',
  ),
  RuleTarget(
    name: 'Gambling',
    package: 'gambling',
    detail: 'Category: Gambling',
    icon: Icons.category_rounded,
    kind: 'category',
  ),
];

/// Gallery mock only. Live editor gets these from PolicyBundle.categories.
const _visionCategories = <ViceCategoryInfo>[
  ViceCategoryInfo(
    id: 'adult',
    displayName: 'Adult Content',
    description: 'Explicit adult and NSFW content.',
    defaultCutoff: 0.5,
    isAdult: true,
  ),
  ViceCategoryInfo(
    id: 'gambling',
    displayName: 'Gambling',
    description: 'Slot machines and high-risk trading UI.',
    defaultCutoff: 0.02,
  ),
];

const _nightProfile = ProfileView(
  id: 'night',
  icon: Icons.nightlight_outlined,
  name: 'Night',
  status: 'On now',
  tone: LockinTone.ok,
  schedule: 'Every night, 9:00 pm to 7:00 am',
  rules: 6,
  night: true,
  days: {0, 1, 2, 3, 4, 5, 6},
  startMinute: 21 * 60,
  endMinute: 7 * 60,
);

const _otherProfiles = <ProfileView>[
  ProfileView(
    id: 'work',
    icon: Icons.work_outline_rounded,
    name: 'Work',
    status: 'Scheduled',
    tone: LockinTone.info,
    schedule: 'Mon to Fri, 8:30 am to 5:00 pm',
    rules: 9,
    days: {0, 1, 2, 3, 4},
    startMinute: 8 * 60 + 30,
    endMinute: 17 * 60,
  ),
  ProfileView(
    id: 'weekend',
    icon: Icons.wb_sunny_outlined,
    name: 'Weekend',
    status: 'Scheduled',
    tone: LockinTone.info,
    schedule: 'Sat and Sun, all day',
    rules: 4,
    days: {5, 6},
  ),
  ProfileView(
    id: 'focus',
    icon: Icons.center_focus_strong_outlined,
    name: 'Deep focus',
    status: 'Manual',
    tone: LockinTone.neutral,
    schedule: 'Starts when you turn it on',
    rules: 3,
    enabled: false,
    hidden: true,
    deviceScope: 'linux',
  ),
];

const _alwaysAllowed = <AllowedApp>[
  AllowedApp(
    icon: Icons.phone_outlined,
    name: 'Phone',
    reason: 'Calls, including emergency',
    tag: 'Default',
  ),
  AllowedApp(
    icon: Icons.chat_bubble_outline_rounded,
    name: 'Messages',
    reason: 'Texts from family',
    tag: 'Default',
  ),
  AllowedApp(
    icon: Icons.alarm_rounded,
    name: 'Clock',
    reason: 'Alarms for the morning',
    tag: 'Default',
  ),
  AllowedApp(
    icon: Icons.map_outlined,
    name: 'Maps',
    reason: 'Getting home late',
  ),
  AllowedApp(
    icon: Icons.menu_book_outlined,
    name: 'Lychnikon',
    reason: 'Evening prayers and Compline',
  ),
];

const _headphones = <AllowedApp>[
  AllowedApp(
    icon: Icons.headphones_outlined,
    name: 'WH-1000XM4',
    reason: 'Sony headphones',
    tag: 'Paired',
  ),
  AllowedApp(
    icon: Icons.graphic_eq_rounded,
    name: 'Spotify',
    reason: 'Sleep sounds and podcasts',
  ),
];

const _nightDraft = NightDraft(
  allowed: [
    AllowedApp(name: 'Phone', icon: Icons.phone_outlined),
    AllowedApp(name: 'Messages', icon: Icons.chat_bubble_outline_rounded),
    AllowedApp(name: 'Clock', icon: Icons.alarm_rounded),
  ],
  rules: [
    'Instagram and TikTok are blocked',
    'Reddit waits 15 seconds before it opens',
    'Browsers without the extension are blocked',
  ],
);

const _alarmRows = <AlarmRow>[
  AlarmRow(
    id: 'morning',
    title: 'Morning',
    detail: 'Every 5 minutes, 7:00 am to 8:00 am. Stops while Work is on.',
  ),
  AlarmRow(
    id: 'meds',
    title: 'Meds',
    detail: 'Every 15 minutes. Stops while Work is on.',
  ),
];

const _alarmSounds = <AlarmSoundChoice>[
  AlarmSoundChoice(
    uuid: '6f1e0c4a9b2d4e8fa1c3b5d7e9f0a2b4',
    name: 'Soft chime',
  ),
  AlarmSoundChoice(
    uuid: '1a2b3c4d5e6f708192a3b4c5d6e7f809',
    name: 'Morning bell',
  ),
];

const _alarmDraft = AlarmDraft(
  id: 'morning',
  title: 'Morning',
  intervalMinutes: 5,
  window: true,
  days: {0, 1, 2, 3, 4, 5, 6},
  startMinute: 7 * 60,
  endMinute: 8 * 60,
  clauses: [
    AlarmClauseDraft(
      role: AlarmRole.quietWhile,
      kind: AlarmClauseKind.profile,
      profileId: 'work',
      profileLabel: 'Work',
    ),
    AlarmClauseDraft(
      role: AlarmRole.quietWhile,
      kind: AlarmClauseKind.window,
      days: {0, 1, 2, 3, 4, 5, 6},
      startMinute: 8 * 60,
      endMinute: 9 * 60,
    ),
  ],
);
