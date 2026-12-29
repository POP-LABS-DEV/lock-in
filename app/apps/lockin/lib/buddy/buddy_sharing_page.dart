import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../rules/edit_outcome.dart';
import 'buddy_pages.dart';
import 'buddy_provider.dart';
import 'ledger.dart';
import 'session.dart';
import 'sharing.dart';

SharingPolicy _toggleSharingPolicy(
  SharingPolicy policy,
  String key,
  bool value,
) {
  final next = policy.deepCopy();
  switch (key) {
    case 'status':
      next.status = value;
    case 'tamper':
      next.tamper = value;
    case 'daily_rollup':
      next.dailyRollup = value;
    case 'insights':
      next.insights = value;
    case 'grant_requests':
      next.grantRequests = value;
    case 'buddy_visible_blocks':
      next.buddyVisibleBlocks = value;
    case 'weekly_review':
      next.weeklyReview = value;
    case 'browsing_and_searches':
      next.browsingAndSearches = value;
    case 'daily_metrics':
      next.dailyMetrics = value;
  }
  return next;
}

class BuddySharingPage extends ConsumerWidget {
  const BuddySharingPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final session = ref.watch(buddySessionProvider);
    final buddy = session is BuddySession ? session : null;
    final linked = session == null
        ? ledger.partnership.id.isNotEmpty
        : session.linked;
    final name = linked ? ledger.activePartner.displayName : 'Buddy';

    return BuddySharingScreen(
      partnerName: name,
      linked: linked,
      sharing: sharingMap(ledger.partnership.sharing),
      onBack: () => context.canPop() ? context.pop() : context.go('/buddy'),
      onSharing: buddy == null
          ? null
          : (key, value) =>
                unawaited(_setSharing(context, ref, ledger, buddy, key, value)),
      safetyVerified: ledger.partnership.safetyNumber.verified,
      onSafety: buddy != null && linked
          ? () => context.push('/buddy/pair')
          : null,
      onQuorum: buddy != null && linked
          ? () => context.push('/buddy/quorum')
          : null,
      onUnlink: buddy != null && linked
          ? () => unawaited(_unlink(context, ref, buddy))
          : null,
      unlinkDetail: _unlinkDetail(ledger),
    );
  }

  Future<void> _setSharing(
    BuildContext context,
    WidgetRef ref,
    BuddyLedger ledger,
    BuddySession buddy,
    String key,
    bool value,
  ) async {
    if (key == 'browsing_and_searches' && !value) {
      final result = await ref
          .read(policyRepoProvider)
          .beginBuddyBrowsingOff(buddyNow());
      if (!context.mounted) return;
      if (await leaveForEdit(context, result)) return;
      if (!result.ok) return;
    }
    ledger.setSharing(
      _toggleSharingPolicy(ledger.partnership.sharing, key, value),
    );
    unawaited(buddy.remember());
    unawaited(buddy.publishSharingPolicyNow());
    if (value &&
        (key == 'status' ||
            key == 'tamper' ||
            key == 'daily_rollup' ||
            key == 'insights' ||
            key == 'weekly_review' ||
            key == 'daily_metrics')) {
      unawaited(buddy.push());
    }
  }

  Future<void> _unlink(
    BuildContext context,
    WidgetRef ref,
    BuddySession buddy,
  ) async {
    final result = await ref
        .read(policyRepoProvider)
        .beginBuddyUnlink(buddyNow());
    if (!context.mounted) return;
    if (await leaveForEdit(context, result)) return;
    if (!result.ok) return;
    await buddy.unlink();
  }

  String? _unlinkDetail(BuddyLedger ledger) {
    final at = ledger.partnership.unlinkEligibleAtUnixMs.toInt();
    if (ledger.partnership.status ==
            PartnershipStatus.PARTNERSHIP_STATUS_UNLINKING &&
        at > 0) {
      return 'Unlink finishes at $at';
    }
    if (ledger.partnership.status ==
        PartnershipStatus.PARTNERSHIP_STATUS_UNLINKED) {
      return 'Unlinked';
    }
    return null;
  }
}
