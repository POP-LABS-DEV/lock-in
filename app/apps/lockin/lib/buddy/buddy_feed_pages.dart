import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy_feed_mapper.dart';
import 'buddy_provider.dart';

void _goBack(BuildContext context) {
  if (context.canPop()) {
    context.pop();
  } else {
    context.go('/buddy');
  }
}

class BuddyStatusFeedPage extends ConsumerWidget {
  const BuddyStatusFeedPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final feed = buildBuddyFeedSnapshot(ledger.activePartner);
    return BuddyStatusDetailScreen(
      partnerName: ledger.activePartner.displayName,
      devices: feed.devices,
      onBack: () => _goBack(context),
    );
  }
}

class BuddyTamperFeedPage extends ConsumerWidget {
  const BuddyTamperFeedPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final feed = buildBuddyFeedSnapshot(ledger.activePartner);
    final rows = [
      for (final t in feed.tampers)
        TamperRowView(
          what: t.what,
          rule: [
            if (t.deviceName.isNotEmpty) t.deviceName,
            if (t.detail.isNotEmpty) t.detail,
          ].join(' · '),
          when: t.whenLabel,
        ),
    ];
    return TamperLogScreen(rows: rows, onBack: () => _goBack(context));
  }
}

class BuddyUsageFeedPage extends ConsumerWidget {
  const BuddyUsageFeedPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final feed = buildBuddyFeedSnapshot(ledger.activePartner);
    return BuddyUsageDetailScreen(
      partnerName: ledger.activePartner.displayName,
      days: feed.dailyRollups,
      hourlyMs: feed.hourlyMs,
      showHourly: feed.isCategoryOn(BuddyCategory.insights),
      onBack: () => _goBack(context),
    );
  }
}

class BuddyBlocksFeedPage extends ConsumerWidget {
  const BuddyBlocksFeedPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final feed = buildBuddyFeedSnapshot(ledger.activePartner);
    return BuddyBlocksDetailScreen(
      partnerName: ledger.activePartner.displayName,
      blocks: feed.blocks,
      onBack: () => _goBack(context),
    );
  }
}

class BuddyReviewFeedPage extends ConsumerWidget {
  const BuddyReviewFeedPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final feed = buildBuddyFeedSnapshot(ledger.activePartner);
    return BuddyWeeklyReviewScreen(
      partnerName: ledger.activePartner.displayName,
      review: feed.weeklyReview,
      onBack: () => _goBack(context),
    );
  }
}

class BuddyBrowsingFeedPage extends ConsumerWidget {
  const BuddyBrowsingFeedPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final feed = buildBuddyFeedSnapshot(ledger.activePartner);
    return BuddyBrowsingDetailScreen(
      partnerName: ledger.activePartner.displayName,
      items: feed.browsing,
      onBack: () => _goBack(context),
    );
  }
}

class BuddyMetricsFeedPage extends ConsumerWidget {
  const BuddyMetricsFeedPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final feed = buildBuddyFeedSnapshot(ledger.activePartner);
    return BuddyMetricsDetailScreen(
      partnerName: ledger.activePartner.displayName,
      metrics: feed.metrics,
      onBack: () => _goBack(context),
    );
  }
}
