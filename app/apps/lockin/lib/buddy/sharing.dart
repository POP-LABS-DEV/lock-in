import 'package:lockin_proto/lockin_proto.dart';

SharingPolicy freshSharing() => SharingPolicy(grantRequests: true);

SharingPolicy carriedSharing(Partnership partnership) {
  if (!partnership.hasSharing()) return freshSharing();
  return partnership.sharing.deepCopy();
}

bool allowsPayload(Partnership partnership, AccountabilityPayload payload) {
  final policy = partnership.hasSharing()
      ? partnership.sharing
      : freshSharing();
  return switch (payload.whichKind()) {
    AccountabilityPayload_Kind.status => policy.status,
    AccountabilityPayload_Kind.tamper => policy.tamper,
    AccountabilityPayload_Kind.dailyRollup => policy.dailyRollup,
    AccountabilityPayload_Kind.insights => policy.insights,
    AccountabilityPayload_Kind.grantRequest => policy.grantRequests,
    AccountabilityPayload_Kind.block => policy.buddyVisibleBlocks,
    AccountabilityPayload_Kind.review => policy.weeklyReview,
    AccountabilityPayload_Kind.browsing => policy.browsingAndSearches,
    AccountabilityPayload_Kind.metrics => policy.dailyMetrics,
    AccountabilityPayload_Kind.grantDecision => true,
    AccountabilityPayload_Kind.profile => true,
    AccountabilityPayload_Kind.sharingPolicy => true,
    _ => false,
  };
}

String sharingDigest(SharingPolicy policy) {
  final m = sharingMap(policy);
  return m.entries.map((e) => '${e.key}=${e.value ? 1 : 0}').join('|');
}

PartnershipStatus mappedStatus({
  required bool unlinked,
  required int eligibleAtUnixMs,
  required int nowMs,
}) {
  if (unlinked) return PartnershipStatus.PARTNERSHIP_STATUS_UNLINKED;
  if (eligibleAtUnixMs > 0 && nowMs < eligibleAtUnixMs) {
    return PartnershipStatus.PARTNERSHIP_STATUS_UNLINKING;
  }
  return PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE;
}

bool partnershipOpen(Partnership partnership) {
  final status = partnership.status;
  return status == PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE ||
      status == PartnershipStatus.PARTNERSHIP_STATUS_UNLINKING;
}

Map<String, bool> sharingMap(SharingPolicy policy) {
  return {
    'status': policy.status,
    'tamper': policy.tamper,
    'daily_rollup': policy.dailyRollup,
    'insights': policy.insights,
    'grant_requests': policy.grantRequests,
    'buddy_visible_blocks': policy.buddyVisibleBlocks,
    'weekly_review': policy.weeklyReview,
    'browsing_and_searches': policy.browsingAndSearches,
    'daily_metrics': policy.dailyMetrics,
  };
}

SharingPolicy sharingFromMap(Object? raw) {
  if (raw is! Map) return freshSharing();
  bool bit(String key) => raw[key] == true;
  return SharingPolicy(
    status: bit('status'),
    tamper: bit('tamper'),
    dailyRollup: bit('daily_rollup'),
    insights: bit('insights'),
    grantRequests: bit('grant_requests'),
    buddyVisibleBlocks: bit('buddy_visible_blocks'),
    weeklyReview: bit('weekly_review'),
    browsingAndSearches: bit('browsing_and_searches'),
    dailyMetrics: bit('daily_metrics'),
  );
}
