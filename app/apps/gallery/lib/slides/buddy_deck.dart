import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../deck_page.dart';
import 'buddy_slide.dart';
import 'unlock_slide.dart';

final buddyDeck = <DeckPage>[
  DeckPage('unlock', 'Ask for an unlock', (nav) => UnlockSlide(nav: nav)),
  DeckPage(
    'unlock_status',
    'Unlock status',
    (nav) => UnlockStatusScreen(
      onBack: nav.onBack,
      onCancel: galleryNoop,
      partnerName: 'Relay Buddy',
      headline: 'Sent to Relay Buddy. Night stays on.',
      detail: 'The selected app stays blocked until Relay Buddy answers.',
      sentLabel: 'Sent 4 min ago',
      waitingLabel: 'Waiting for Relay Buddy',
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
          subtitle: 'A task needs a short exception.',
        ),
      ],
    ),
    height: 940,
  ),
  DeckPage('buddy', 'Buddy', (nav) => BuddySlide(nav: nav), height: 1620),
  DeckPage(
    'buddy_sharing',
    'My Sharing',
    (nav) => BuddySharingScreen(
      partnerName: 'Relay Buddy',
      onBack: nav.onBack,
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
      onSafety: galleryNoop,
      onQuorum: galleryNoop,
      onUnlink: galleryNoop,
    ),
    height: 1200,
  ),
  DeckPage(
    'buddy_metrics',
    'Buddy Daily Metrics',
    (nav) => BuddyMetricsDetailScreen(
      partnerName: 'Relay Buddy',
      metrics: sampleBuddyFeedAllOn.metrics,
      onBack: nav.onBack,
    ),
    height: 1080,
  ),
  DeckPage(
    'buddy_usage',
    'Buddy Usage',
    (nav) => BuddyUsageDetailScreen(
      partnerName: 'Relay Buddy',
      days: sampleBuddyFeedAllOn.dailyRollups,
      hourlyMs: sampleBuddyFeedAllOn.hourlyMs,
      onBack: nav.onBack,
    ),
    height: 1080,
  ),
  DeckPage(
    'buddy_browsing',
    'Buddy Browsing',
    (nav) => BuddyBrowsingDetailScreen(
      partnerName: 'Relay Buddy',
      items: sampleBuddyFeedAllOn.browsing,
      onBack: nav.onBack,
    ),
    height: 844,
  ),
  DeckPage(
    'buddy_install',
    'Allow an Install',
    (nav) => InstallRequestScreen(
      appController: TextEditingController(),
      reasonController: TextEditingController(),
      partnerName: 'Relay Buddy',
      onBack: nav.onBack,
      onSend: galleryNoop,
    ),
    height: 844,
  ),
  DeckPage(
    'pair_buddy',
    'Add a buddy',
    (nav) => PairBuddyScreen(
      onBack: nav.onBack,
      onLink: galleryNoop,
      partnerName: 'Relay Buddy',
      code: '482913',
      instruction: 'Share this code, or enter the code from their phone.',
      partnerStatus: "Code matches Relay Buddy's phone",
      partnerTrailing: 'Found',
      linkLabel: 'Link Relay Buddy',
    ),
    height: 980,
  ),
  DeckPage(
    'review_unlock',
    'Review an unlock',
    (nav) => ReviewUnlockScreen(
      onBack: nav.onBack,
      onApprove: (_) {},
      onDeny: galleryNoop,
      lead: 'Chris wants Instagram during ',
      accent: 'Night',
      tail: ' for 30 minutes.',
      meta: 'Asked at 9:42 pm, 4 minutes ago',
      reason: 'A task needs a short exception.',
      askedMinutes: 30,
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
      footnote: 'Night comes back on its own when the time runs out.',
    ),
    height: 980,
    light: true,
  ),
  DeckPage(
    'grant_ask',
    'Ask Buddy',
    (nav) => GrantAskScreen(
      onBack: nav.onBack,
      partnerName: 'Relay Buddy',
      kind: 'flow_edit',
      onAsk: galleryNoop,
    ),
    height: 844,
  ),
];
