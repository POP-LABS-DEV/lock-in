import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../gallery_chrome.dart';

const sampleBuddyFeedAllOn = BuddyFeedSnapshot(
  partnerSharing: {
    BuddyCategory.status: true,
    BuddyCategory.tamper: true,
    BuddyCategory.dailyRollup: true,
    BuddyCategory.insights: true,
    BuddyCategory.grantRequests: true,
    BuddyCategory.buddyVisibleBlocks: true,
    BuddyCategory.weeklyReview: true,
    BuddyCategory.browsingAndSearches: true,
    BuddyCategory.dailyMetrics: true,
  },
  devices: [
    BuddyDeviceStatusView(
      deviceName: 'Pixel 11 Pro (Relay)',
      levelTitle: 'Device Lock',
      healthy: true,
      deviceOwner: true,
      accessibilityEnabled: true,
      networkLabel: 'VPN Active',
      networkHealthy: true,
      updatedLabel: '2m ago',
    ),
    BuddyDeviceStatusView(
      deviceName: 'Arch Desktop (Relay)',
      levelTitle: 'Device Lock',
      healthy: true,
      deviceOwner: true,
      accessibilityEnabled: true,
      networkLabel: 'VPN Active',
      networkHealthy: true,
      updatedLabel: '4m ago',
    ),
  ],
  tampers: [
    BuddyTamperItemView(
      what: 'Browser Extension Missing',
      detail: 'Brave closed after grace period',
      deviceName: 'Arch Desktop (Relay)',
      whenLabel: '8:15 am',
    ),
    BuddyTamperItemView(
      what: 'Private DNS Changed',
      detail: 'Restored by Device Owner',
      deviceName: 'Pixel 11 Pro (Relay)',
      whenLabel: 'Wed 10:12 pm',
    ),
  ],
  dailyRollups: [
    BuddyRollupDayView(
      dayLabel: 'Sat',
      foregroundMs: 195 * 60000,
      blocks: 3,
      grants: 1,
      tamper: 0,
      lateNightMs: 18 * 60000,
    ),
    BuddyRollupDayView(
      dayLabel: 'Sun',
      foregroundMs: 240 * 60000,
      blocks: 5,
      grants: 0,
      tamper: 0,
      lateNightMs: 32 * 60000,
    ),
    BuddyRollupDayView(
      dayLabel: 'Mon',
      foregroundMs: 165 * 60000,
      blocks: 2,
      grants: 1,
      tamper: 0,
      lateNightMs: 5 * 60000,
    ),
    BuddyRollupDayView(
      dayLabel: 'Tue',
      foregroundMs: 210 * 60000,
      blocks: 4,
      grants: 0,
      tamper: 0,
      lateNightMs: 22 * 60000,
    ),
    BuddyRollupDayView(
      dayLabel: 'Wed',
      foregroundMs: 280 * 60000,
      blocks: 6,
      grants: 1,
      tamper: 1,
      lateNightMs: 45 * 60000,
    ),
    BuddyRollupDayView(
      dayLabel: 'Thu',
      foregroundMs: 150 * 60000,
      blocks: 2,
      grants: 0,
      tamper: 1,
      lateNightMs: 8 * 60000,
    ),
    BuddyRollupDayView(
      dayLabel: 'Today',
      foregroundMs: 132 * 60000,
      blocks: 3,
      grants: 0,
      tamper: 0,
      lateNightMs: 0,
      isToday: true,
      topApps: [
        BuddyAppUsageView(
          appId: 'zen-browser',
          label: 'Zen Browser',
          foregroundMs: 50 * 60000,
          opens: 19,
        ),
        BuddyAppUsageView(
          appId: 'com.google.android.youtube',
          label: 'YouTube',
          foregroundMs: 32 * 60000,
          opens: 8,
        ),
        BuddyAppUsageView(
          appId: 'com.instagram.android',
          label: 'Instagram',
          foregroundMs: 21 * 60000,
          opens: 11,
        ),
      ],
    ),
  ],
  hourlyMs: [
    240000,
    0,
    0,
    0,
    0,
    0,
    360000,
    1080000,
    1920000,
    2760000,
    3120000,
    2640000,
    2280000,
    2520000,
    2880000,
    3300000,
    2400000,
    2040000,
    1680000,
    2160000,
    2640000,
    1800000,
    840000,
    360000,
  ],
  blocks: [
    BuddyBlockItemView(
      ruleTitle: 'Night Shield',
      appLabel: 'Instagram',
      deviceName: 'Pixel 11 Pro (Relay)',
      timeLabel: '1:05 pm',
      sourceLabel: 'App',
    ),
    BuddyBlockItemView(
      ruleTitle: 'Focus Hours',
      appLabel: 'youtube.com',
      deviceName: 'Arch Desktop (Relay)',
      timeLabel: '11:48 am',
      sourceLabel: 'Browser',
    ),
    BuddyBlockItemView(
      ruleTitle: 'Social Daily Cap',
      appLabel: 'Reddit',
      deviceName: 'Pixel 11 Pro (Relay)',
      timeLabel: '9:20 am',
      sourceLabel: 'App',
    ),
  ],
  weeklyReview: BuddyWeeklyReviewView(
    weekLabel: 'Week of 11/28',
    firedRules: [
      BuddyReviewRuleView(title: 'Night Shield', blocks: 9, frictions: 2),
      BuddyReviewRuleView(title: 'Social Daily Cap', blocks: 6, frictions: 4),
      BuddyReviewRuleView(title: 'Focus Hours', blocks: 4, frictions: 1),
    ],
    grantReasons: [
      BuddyReviewReasonView(
        reason: 'Looked up airport shuttle schedule after 11 pm.',
        whenLabel: 'Tue 11:18 pm',
      ),
    ],
    whyAnswers: ['Wanted to check replies before bed.'],
    reflection:
        'Keeping phone outside the bedroom cut late-night urges in half.',
  ),
  browsing: [
    BuddyBrowsingItem(
      title: 'rust tokio select cancellation',
      subtitle: 'DuckDuckGo · zen-browser',
      time: '1:14 pm',
      isSearch: true,
      kind: BuddyBrowsingKind.search,
      deviceName: 'Arch Desktop (Relay)',
    ),
    BuddyBrowsingItem(
      title: 'https://docs.rs/tokio/latest/tokio/macro.select.html',
      subtitle: 'docs.rs · zen-browser',
      time: '1:08 pm',
      kind: BuddyBrowsingKind.page,
      deviceName: 'Arch Desktop (Relay)',
    ),
    BuddyBrowsingItem(
      title: 'sourdough hydration ratio 75 percent',
      subtitle: 'Google · org.mozilla.firefox',
      time: '12:56 pm',
      isSearch: true,
      kind: BuddyBrowsingKind.search,
      deviceName: 'Pixel 11 Pro (Relay)',
    ),
  ],
  metrics: BuddyMetricsOverviewView(
    updatedLabel: '1:10 pm',
    highlights: [
      BuddyMetricItemView(
        label: 'Workout',
        value: 'Today',
        detail: '4 in 7d',
        icon: Icons.fitness_center_rounded,
        tone: LockinTone.ok,
      ),
      BuddyMetricItemView(
        label: 'Active',
        value: '540 kcal',
        detail: '2,150 eaten',
        icon: Icons.local_fire_department_outlined,
        tone: LockinTone.accent,
      ),
      BuddyMetricItemView(
        label: 'Gym',
        value: '58m',
        detail: 'Today',
        icon: Icons.place_outlined,
        tone: LockinTone.accent,
      ),
      BuddyMetricItemView(
        label: 'Heart Rate',
        value: '72 bpm',
        detail: '156 peak (1h)',
        icon: Icons.monitor_heart_outlined,
        tone: LockinTone.info,
      ),
    ],
    groups: [
      BuddyMetricGroupView(
        title: 'Gym & Fitness',
        items: [
          BuddyMetricItemView(
            label: 'Last Workout',
            value: 'Today',
            icon: Icons.fitness_center_rounded,
            tone: LockinTone.ok,
          ),
          BuddyMetricItemView(
            label: 'Workouts (7 days)',
            value: '4 sessions',
            icon: Icons.directions_run_rounded,
            tone: LockinTone.ok,
          ),
          BuddyMetricItemView(
            label: 'Active Calories Today',
            value: '540 kcal',
            detail: '7-day total: 3,420 kcal',
            icon: Icons.local_fire_department_outlined,
            tone: LockinTone.accent,
          ),
          BuddyMetricItemView(
            label: 'Nutrition Today',
            value: '2,150 kcal',
            icon: Icons.restaurant_outlined,
            tone: LockinTone.info,
          ),
        ],
      ),
      BuddyMetricGroupView(
        title: 'Places Today',
        items: [
          BuddyMetricItemView(
            label: 'Gym',
            value: '58m',
            detail: 'Dwell time today',
            icon: Icons.place_outlined,
            tone: LockinTone.neutral,
          ),
        ],
      ),
      BuddyMetricGroupView(
        title: 'Heart Rate & Watch',
        items: [
          BuddyMetricItemView(
            label: 'Current Heart Rate',
            value: '72 bpm',
            icon: Icons.monitor_heart_outlined,
            tone: LockinTone.info,
          ),
          BuddyMetricItemView(
            label: '60-Minute Peak',
            value: '156 bpm',
            icon: Icons.trending_up_rounded,
            tone: LockinTone.accent,
          ),
        ],
      ),
    ],
    timeline: [
      BuddyMetricCheckInView(
        timeLabel: '1:10 pm',
        summary: 'Worked out today · 540 active kcal · 2,150 kcal eaten',
        deviceName: 'Pixel 11 Pro (Relay)',
      ),
      BuddyMetricCheckInView(
        timeLabel: '9:05 am',
        summary: 'Worked out today · 480 active kcal · Gym 58m',
        deviceName: 'Pixel 11 Pro (Relay)',
      ),
      BuddyMetricCheckInView(
        timeLabel: '8:10 am',
        summary: 'At Gym (10m) · 142 bpm peak',
        deviceName: 'Pixel 11 Pro (Relay)',
      ),
    ],
  ),
);

class BuddySlide extends StatelessWidget {
  const BuddySlide({super.key, required this.nav});

  final GalleryNav nav;

  @override
  Widget build(BuildContext context) {
    return BuddyHomeScreen(
      personName: 'Relay Buddy',
      personStatus: 'Linked',
      initial: 'R',
      partnerDevices: const ['Pixel 11 Pro (Relay)', 'Arch Desktop (Relay)'],
      partners: const [
        BuddyPartnerChipView(
          id: 'relay-buddy',
          name: 'Relay Buddy',
          hasPendingRequest: true,
          selected: true,
        ),
        BuddyPartnerChipView(id: 'alex', name: 'Alex'),
      ],
      onSelectPartner: (_) {},
      onAddBuddy: _noop,
      trailing: 'On relay',
      pendingTitle: 'Night pass waiting: 15 minutes',
      pendingMeta: 'Asked 4 minutes ago',
      pendingDeviceName: 'Pixel 11 Pro (Relay)',
      pendingDetail: 'Checking flight boarding pass for tomorrow morning.',
      onTab: nav.onTab,
      onAsk: _noop,
      onMySharing: _noop,
      mySharingCount: 4,
      onDeny: _noop,
      onApprove: _noop,
      feed: sampleBuddyFeedAllOn,
      onOpenCategory: (_) {},
    );
  }
}

void _noop() {}
