import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'package:gallery/slides/buddy_slide.dart';

import 'golden_slide.dart';

void main() {
  slideGolden(
    'buddy_home_linked',
    BuddyHomeScreen(
      personName: 'Relay Buddy',
      personStatus: 'Linked',
      partnerDevices: const ['Pixel 11 Pro (Relay)', 'Arch Desktop (Relay)'],
      partners: const [
        BuddyPartnerChipView(
          id: 'relay',
          name: 'Relay Buddy',
          hasPendingRequest: true,
          selected: true,
        ),
        BuddyPartnerChipView(id: 'alex', name: 'Alex'),
      ],
      onSelectPartner: (_) {},
      onAddBuddy: () {},
      trailing: 'On relay',
      pendingTitle: 'Night pass for 15 minutes',
      pendingMeta: 'Asked 4 minutes ago',
      pendingDeviceName: 'Pixel 11 Pro (Relay)',
      pendingDetail: 'Checking flight boarding pass for tomorrow morning.',
      onTab: (_) {},
      onAsk: () {},
      onMySharing: () {},
      mySharingCount: 5,
      onDeny: () {},
      onApprove: () {},
      feed: sampleBuddyFeedAllOn,
      onOpenCategory: (_) {},
    ),
    height: 2040,
  );
  slideGolden(
    'buddy_home_partial',
    BuddyHomeScreen(
      personName: 'Alex',
      personStatus: 'Linked',
      partnerDevices: const ['Pixel 11 Pro'],
      trailing: 'On relay',
      summary: 'Alex can approve a night unlock.',
      onTab: (_) {},
      onAsk: () {},
      onMySharing: () {},
      mySharingCount: 2,
      feed: BuddyFeedSnapshot(
        partnerSharing: const {
          BuddyCategory.status: true,
          BuddyCategory.tamper: false,
          BuddyCategory.dailyRollup: true,
          BuddyCategory.insights: false,
          BuddyCategory.grantRequests: true,
          BuddyCategory.buddyVisibleBlocks: false,
          BuddyCategory.weeklyReview: false,
          BuddyCategory.browsingAndSearches: false,
          BuddyCategory.dailyMetrics: false,
        },
        devices: [sampleBuddyFeedAllOn.devices.first],
        dailyRollups: sampleBuddyFeedAllOn.dailyRollups,
      ),
      onOpenCategory: (_) {},
    ),
    height: 920,
  );
  slideGolden(
    'buddy_home_unlinked',
    BuddyHomeScreen(
      personName: 'No buddy yet',
      personStatus: 'Not linked',
      initial: '?',
      summary: 'Link an accountability buddy to share live status, rules, and unlock approvals.',
      onTab: (_) {},
      onLink: () {},
      onMySharing: () {},
      mySharingCount: 1,
    ),
    height: 844,
  );
  slideGolden(
    'buddy_sharing',
    BuddySharingScreen(
      partnerName: 'Relay Buddy',
      onBack: () {},
      sharing: const {
        'status': true,
        'tamper': true,
        'daily_rollup': true,
        'insights': false,
        'grant_requests': true,
        'buddy_visible_blocks': true,
        'weekly_review': false,
        'browsing_and_searches': false,
        'daily_metrics': true,
      },
      onSharing: (_, _) {},
      safetyVerified: true,
      onSafety: () {},
      onQuorum: () {},
      onUnlink: () {},
    ),
    height: 1200,
  );
  slideGolden(
    'buddy_feed_metrics',
    BuddyMetricsDetailScreen(
      partnerName: 'Relay Buddy',
      metrics: sampleBuddyFeedAllOn.metrics,
      onBack: () {},
    ),
    height: 1120,
  );
  slideGolden(
    'buddy_feed_usage',
    BuddyUsageDetailScreen(
      partnerName: 'Relay Buddy',
      days: sampleBuddyFeedAllOn.dailyRollups,
      hourlyMs: sampleBuddyFeedAllOn.hourlyMs,
      onBack: () {},
    ),
    height: 1120,
  );
  slideGolden(
    'buddy_feed_browsing',
    BuddyBrowsingDetailScreen(
      partnerName: 'Relay Buddy',
      items: sampleBuddyFeedAllOn.browsing,
      onBack: () {},
    ),
    height: 844,
  );
  slideGolden(
    'buddy_feed_blocks',
    BuddyBlocksDetailScreen(
      partnerName: 'Relay Buddy',
      blocks: sampleBuddyFeedAllOn.blocks,
      onBack: () {},
    ),
    height: 844,
  );
  slideGolden(
    'buddy_pair_code',
    PairBuddyScreen(
      onBack: () {},
      onLink: () {},
      partnerName: 'Alex',
      code: '482913',
      partnerStatus: "Code matches Alex's phone",
      partnerTrailing: 'On relay',
      linkLabel: 'Link Alex',
      entryController: TextEditingController(),
    ),
    height: 1100,
  );
  slideGolden(
    'buddy_ask',
    AskUnlockScreen(
      onBack: () {},
      notice: 'Pick what you need unlocked and for how long. Blocking resumes automatically when time expires.',
      targets: const [
        UnlockTargetOption(
          id: 'flow:social',
          title: 'Social Media Limit',
          subtitle: 'Pause this blocking rule temporarily',
          icon: Icons.shield_outlined,
          tone: LockinTone.info,
        ),
        UnlockTargetOption(
          id: 'general_pass',
          title: 'App or Website',
          subtitle: 'Request a timed pass for a specific app or domain',
          icon: Icons.apps_rounded,
        ),
        UnlockTargetOption(
          id: 'install',
          title: 'Allow an Install',
          subtitle: '15-minute window to install a new app',
          icon: Icons.install_mobile_rounded,
          tone: LockinTone.neutral,
        ),
        UnlockTargetOption(
          id: 'level_edit',
          title: 'Protection & Rule Edit',
          subtitle: '30-minute window to change locked settings or rules',
          icon: Icons.tune_rounded,
          tone: LockinTone.neutral,
        ),
      ],
      selectedTargetId: 'flow:social',
      onTargetSelected: (_) {},
      options: const [
        SegmentOption(id: '10', label: '10m', caption: '10 min'),
        SegmentOption(id: '15', label: '15m', caption: '15 min'),
        SegmentOption(id: '30', label: '30m', caption: '30 min'),
        SegmentOption(id: '60', label: '1h', caption: '1 hour'),
      ],
      selectedId: '30',
      onSelected: (_) {},
      reason: TextEditingController(text: 'Need a recipe from a creator.'),
      partnerName: 'Relay Buddy',
      sendLabel: 'Request unlock',
      onSend: () {},
      footnote: 'Relay Buddy does not see your screen.',
    ),
    height: 1120,
  );
  slideGolden(
    'buddy_ask_empty',
    AskUnlockScreen(
      onBack: () {},
      notice: 'No night unlocks are configured on your active Night plan. Device protection stays active.',
      options: const [],
      selectedId: '',
      onSelected: (_) {},
      reason: TextEditingController(),
      partnerName: 'Relay Buddy',
      sendLabel: 'Request unlock',
      alternativeLabel: 'Open Rules',
      onAlternativeAction: () {},
    ),
    height: 844,
  );
  slideGolden(
    'buddy_install',
    InstallRequestScreen(
      appController: TextEditingController(),
      reasonController: TextEditingController(),
      partnerName: 'Relay Buddy',
      onBack: () {},
      onSend: () {},
    ),
    height: 844,
  );
  slideGolden(
    'buddy_status',
    UnlockStatusScreen(
      onBack: () {},
      onCancel: () {},
      partnerName: 'Alex',
      headline: 'Sent to Alex. Night stays on.',
      detail: 'Night stays on until Alex answers.',
      sentLabel: 'Sent 4 min ago',
      waitingLabel: 'Waiting for Alex',
      steps: const [
        TimelineStep(
          title: 'Sent',
          detail: 'Alex got the request and your reason.',
          state: StageState.done,
          time: '9:42 pm',
        ),
        TimelineStep(
          title: 'Answer',
          detail: 'Waiting for Alex to approve or deny.',
          state: StageState.current,
        ),
        TimelineStep(
          title: 'Night opens',
          detail: 'For 30 minutes if approved. Night comes back after.',
          state: StageState.waiting,
        ),
      ],
      rows: const [
        GroupRow(
          icon: Icons.timer_outlined,
          tone: LockinTone.neutral,
          title: 'How long',
          value: '30 minutes',
        ),
        GroupRow(
          icon: Icons.format_quote_rounded,
          tone: LockinTone.neutral,
          title: 'Reason',
          subtitle: 'Need a recipe from a creator.',
        ),
      ],
    ),
  );
  slideGolden(
    'buddy_review',
    ReviewUnlockScreen(
      onBack: () {},
      onApprove: (_) {},
      onDeny: () {},
      personName: 'Chris',
      deviceName: 'Pixel 11 Pro',
      personStatus: 'Asked for a night pass',
      lead: 'Chris wants 30 minutes during ',
      accent: 'Night',
      tail: '.',
      meta: 'Asked at 9:42 pm, 4 minutes ago',
      reason: 'Need a recipe from a creator.',
      askedMinutes: 30,
      footnote: 'Night comes back on its own when the time runs out.',
      showHistory: false,
      details: const [
        GroupRow(
          icon: Icons.nightlight_outlined,
          tone: LockinTone.neutral,
          title: 'Night',
          subtitle: 'The device lock stays',
        ),
        GroupRow(
          icon: Icons.timer_outlined,
          tone: LockinTone.neutral,
          title: 'How long',
          value: '30 minutes',
        ),
      ],
    ),
  );
  slideGolden(
    'buddy_grant',
    GrantAskScreen(
      onBack: () {},
      kind: 'FREEZE_INSTALLS',
      partnerName: 'Alex',
      partnerStatus: 'Linked',
      askLabel: 'Ask Alex',
      onAsk: () {},
    ),
  );
}
