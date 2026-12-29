import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'mock_app_icons.dart';
import 'review_slide.dart';

final _discordIcon = mockAppIconPng(bgR: 88, bgG: 101, bgB: 242, shape: 'chat');
final _namidaIcon = mockAppIconPng(
  bgR: 235,
  bgG: 112,
  bgB: 66,
  shape: 'circle',
);
final _igIcon = mockAppIconPng(bgR: 193, bgG: 53, bgB: 132, shape: 'square');
final _ytIcon = mockAppIconPng(bgR: 215, bgG: 38, bgB: 44, shape: 'play');
final _zenIcon = mockAppIconPng(bgR: 52, bgG: 134, bgB: 224, shape: 'compass');

/// Rules home while Evening Prayers is holding Discord and Namida.
Widget buildActiveBlocksHome() {
  return RulesHomeScreen(
    usageSummary: UsageSnapshotCard(data: mockUsageSnapshot(), onTap: () {}),
    activeBlocks: ActiveBlocksCard(
      groups: [_evening],
      quotas: _quotas,
      upcoming: _upcoming,
      onOpen: _open,
    ),
    profiles: const {'work': 'Work', 'weekend': 'Weekend'},
    onCreate: () {},
    rules: const [
      RuleCardView(
        id: 'evening',
        tag: 'Enforced',
        tone: LockinTone.accent,
        status: 'Live',
        title: 'Evening Prayers',
        summary: 'A missed evening prayer blocks Discord and Namida.',
        details: [
          RuleDetail(
            icon: Icons.nightlight_outlined,
            text: 'Until the next morning',
          ),
        ],
        enabled: true,
      ),
    ],
  );
}

/// The screen the home card opens.
Widget buildActiveBlocksScreen() {
  return ActiveBlocksScreen(
    groups: [
      _evening,
      ActiveBlockGroupView(
        flowId: 'screen-check',
        title: 'Screen Check',
        cause: 'Blocked',
        entries: [
          ActiveBlockEntry(
            id: 'screen-check\u0000',
            flowId: 'screen-check',
            targetKey: '',
            title: 'Screen Check',
            untilLabel: 'Until Thursday 6:00 AM',
            untilUnixMs: 1,
            icon: targetIconFor(kind: 'screen_watch', title: 'Screen Check'),
          ),
        ],
      ),
      ActiveBlockGroupView(
        flowId: 'sites',
        title: 'Site Blocks',
        cause: 'Blocked',
        entries: [
          ActiveBlockEntry(
            id: 'sites\u0000porn',
            flowId: 'sites',
            targetKey: 'porn',
            title: 'Adult',
            untilLabel: 'Until Thursday 6:00 AM',
            untilUnixMs: 1,
            icon: targetIconFor(kind: 'list', id: 'porn', title: 'Adult'),
            tone: targetToneFor(kind: 'list', id: 'porn', title: 'Adult'),
          ),
        ],
      ),
      ActiveBlockGroupView(
        flowId: 'apps',
        title: 'Apps + Sites',
        cause: 'Scheduled block',
        entries: [
          ActiveBlockEntry(
            id: 'apps\u0000social',
            flowId: 'apps',
            targetKey: 'social',
            title: 'Social',
            untilLabel: 'Until Thursday 6:00 AM',
            untilUnixMs: 1,
            icon: targetIconFor(
              kind: 'app_list',
              id: 'social',
              title: 'Social',
            ),
          ),
        ],
      ),
    ],
    quotas: _quotas,
    upcoming: _upcoming,
    dismissed: [
      DismissedBlock(
        grantId: 'zen',
        flowId: 'browse',
        targetKey: 'zen',
        title: 'Zen Browser',
        ruleTitle: 'Browsing',
        untilLabel: 'Until Thursday 6:00 AM',
        untilUnixMs: 1,
        icon: Icons.public_outlined,
        image: _zenIcon,
      ),
    ],
    onDismiss: _noop,
    onRestore: _restore,
    onOpenRule: (_) {},
    onOpenUpcoming: (_) {},
    onBack: _open,
  );
}

final _quotas = <ActiveQuotaRow>[
  ActiveQuotaRow(
    flowId: 'social-cap',
    targetKey: 'com.instagram.android',
    title: 'Instagram',
    ruleTitle: 'Social Limit',
    remainingLabel: '8m left',
    usedOfLimitLabel: '22m of 30m',
    resetLabel: 'Resets at 4:00 am',
    fractionRemaining: 0.26,
    icon: Icons.camera_alt_outlined,
    image: _igIcon,
  ),
  ActiveQuotaRow(
    flowId: 'music-cap',
    targetKey: 'com.msob7y.namida',
    title: 'Namida',
    ruleTitle: 'Music Budget',
    remainingLabel: '1h 30m left',
    usedOfLimitLabel: '1h 30m of 3h',
    resetLabel: 'Resets at 4:00 am',
    fractionRemaining: 0.50,
    countsMedia: true,
    icon: Icons.library_music_outlined,
    image: _namidaIcon,
  ),
];

final _upcoming = <UpcomingBlockRow>[
  const UpcomingBlockRow(
    flowId: 'night:default:ramp',
    targetKey: '',
    title: 'Night Contract',
    ruleTitle: 'Night Contract',
    startsAtUnixMs: 1,
    endsAtUnixMs: 2,
    startsInLabel: 'In 45m',
    windowLabel: '10:00 pm – 6:30 am',
    isNight: true,
    approachProgress: 0.92,
  ),
  UpcomingBlockRow(
    flowId: 'video-curfew',
    targetKey: 'com.google.android.youtube',
    title: 'YouTube',
    ruleTitle: 'Evening Curfew',
    startsAtUnixMs: 3,
    endsAtUnixMs: 4,
    startsInLabel: 'In 2h 15m',
    windowLabel: '11:30 pm – 7:00 am',
    image: _ytIcon,
    approachProgress: 0.78,
  ),
];

void _restore(DismissedBlock _) {}

final _evening = ActiveBlockGroupView(
  flowId: 'evening',
  title: 'Evening Prayers',
  cause: 'Missed evening prayers',
  entries: [
    ActiveBlockEntry(
      id: 'evening\u0000com.discord',
      flowId: 'evening',
      targetKey: 'com.discord',
      title: 'Discord',
      untilLabel: 'Until Thursday 6:00 AM',
      untilUnixMs: 1,
      icon: Icons.forum_outlined,
      image: _discordIcon,
    ),
    ActiveBlockEntry(
      id: 'evening\u0000com.msob7y.namida',
      flowId: 'evening',
      targetKey: 'com.msob7y.namida',
      title: 'Namida',
      untilLabel: 'Until Thursday 6:00 AM',
      untilUnixMs: 1,
      icon: Icons.library_music_outlined,
      image: _namidaIcon,
    ),
  ],
);

void _open() {}

void _noop(List<ActiveBlockEntry> _) {}
