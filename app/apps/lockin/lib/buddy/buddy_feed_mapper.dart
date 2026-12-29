import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy_metrics_mapper.dart';
import 'ledger.dart';

const _weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

String formatBuddyClock(int atMs) {
  if (atMs <= 0) return '';
  final time = DateTime.fromMillisecondsSinceEpoch(atMs);
  final h = time.hour % 12 == 0 ? 12 : time.hour % 12;
  final m = time.minute.toString().padLeft(2, '0');
  final suffix = time.hour >= 12 ? 'pm' : 'am';
  return '$h:$m $suffix';
}

String formatBuddyRelativeOrClock(int atMs) {
  if (atMs <= 0) return '';
  final dt = DateTime.fromMillisecondsSinceEpoch(atMs);
  final now = DateTime.now();
  final sameDay =
      dt.year == now.year && dt.month == now.month && dt.day == now.day;
  if (sameDay) return formatBuddyClock(atMs);
  final wd = _weekdays[(dt.weekday - 1).clamp(0, 6)];
  return '$wd ${formatBuddyClock(atMs)}';
}

String tamperKindLabel(TamperKind kind) {
  return switch (kind) {
    TamperKind.TAMPER_KIND_SETTINGS_SURFACE => 'Protected Settings Accessed',
    TamperKind.TAMPER_KIND_ACCESSIBILITY_DISABLED => 'Accessibility Disabled',
    TamperKind.TAMPER_KIND_FORCE_STOP => 'Force Stop Attempt',
    TamperKind.TAMPER_KIND_UNINSTALL_ATTEMPT => 'Uninstall Attempt',
    TamperKind.TAMPER_KIND_DEVICE_ADMIN => 'Device Admin Changed',
    TamperKind.TAMPER_KIND_VPN_CHANGE => 'VPN Configuration Changed',
    TamperKind.TAMPER_KIND_PRIVATE_DNS_CHANGE => 'Private DNS Changed',
    TamperKind.TAMPER_KIND_CLOCK_CHANGE => 'Device Clock Changed',
    TamperKind.TAMPER_KIND_BROWSER_EXTENSION_MISSING =>
      'Browser Extension Missing',
    TamperKind.TAMPER_KIND_DAEMON_STOP_ATTEMPT => 'Daemon Stop Attempt',
    TamperKind.TAMPER_KIND_SOURCE_ROOT_CHANGE => 'Source Root Modified',
    TamperKind.TAMPER_KIND_POLICY_FILE_CHANGE => 'Policy File Modified',
    TamperKind.TAMPER_KIND_FIREWALL_CHANGE => 'Firewall Modified',
    TamperKind.TAMPER_KIND_UNKNOWN_CLIENT => 'Unknown IPC Client',
    TamperKind.TAMPER_KIND_APP_OVERWRITE => 'App Overwrite Attempt',
    _ => 'Tamper Event',
  };
}

String hitSourceLabel(HitSource source) {
  return switch (source) {
    HitSource.HIT_SOURCE_FOREGROUND => 'App',
    HitSource.HIT_SOURCE_BROWSER => 'Browser',
    HitSource.HIT_SOURCE_NETWORK => 'Network',
    HitSource.HIT_SOURCE_SCREEN => 'Screen',
    HitSource.HIT_SOURCE_NOTIFICATION => 'Notification',
    HitSource.HIT_SOURCE_INSTALL => 'Install',
    _ => '',
  };
}

Map<BuddyCategory, bool>? mapPartnerSharing(SharingPolicy? policy) {
  if (policy == null) return null;
  return {
    BuddyCategory.status: policy.status,
    BuddyCategory.tamper: policy.tamper,
    BuddyCategory.dailyRollup: policy.dailyRollup,
    BuddyCategory.insights: policy.insights,
    BuddyCategory.grantRequests: policy.grantRequests,
    BuddyCategory.buddyVisibleBlocks: policy.buddyVisibleBlocks,
    BuddyCategory.weeklyReview: policy.weeklyReview,
    BuddyCategory.browsingAndSearches: policy.browsingAndSearches,
    BuddyCategory.dailyMetrics: policy.dailyMetrics,
  };
}

BuddyFeedSnapshot buildBuddyFeedSnapshot(
  BuddyPartnerState partner, {
  int pastDecisionsCount = 0,
}) {
  final devices = _mapDevices(partner);
  final tampers = _mapTampers(partner);
  final rollups = _mapRollups(partner);
  final hourlyMs = [
    for (final v in partner.latestInsights?.hourlyMs ?? const <dynamic>[])
      (v as dynamic).toInt() as int,
  ];
  final blocks = _mapBlocks(partner);
  final review = _mapReview(partner.latestReview);
  final browsing = _mapBrowsing(partner);
  final metrics = mapBuddyMetrics(partner);

  return BuddyFeedSnapshot(
    partnerSharing: mapPartnerSharing(partner.partnerSharing),
    devices: devices,
    tampers: tampers,
    dailyRollups: rollups,
    hourlyMs: hourlyMs,
    blocks: blocks,
    weeklyReview: review,
    browsing: browsing,
    metrics: metrics,
    pastDecisionsCount: pastDecisionsCount,
  );
}

List<BuddyDeviceStatusView> _mapDevices(BuddyPartnerState partner) {
  final out = <BuddyDeviceStatusView>[];
  for (final entry in partner.deviceStatuses.values) {
    final snap = entry.snapshot;
    final net = snap.hasNetwork() ? snap.network : NetworkHealth();
    final netHealthy =
        net.degradedReason.trim().isEmpty &&
        (net.runningMode == NetworkMode.NETWORK_MODE_FULL_VPN &&
            net.upstreamConnected);
    final netLabel = net.degradedReason.trim().isNotEmpty
        ? net.degradedReason.trim()
        : switch (net.runningMode) {
            NetworkMode.NETWORK_MODE_FULL_VPN =>
              net.upstreamConnected ? 'VPN Active' : 'VPN Reconnecting',
            NetworkMode.NETWORK_MODE_DNS_ONLY => 'DNS Only',
            NetworkMode.NETWORK_MODE_OFF => 'VPN Off',
            _ => 'Unknown',
          };
    final degraded = [
      for (final d in snap.degraded)
        if (d.trim().isNotEmpty) d.trim(),
      if (net.degradedReason.trim().isNotEmpty) net.degradedReason.trim(),
    ];
    final devName = entry.deviceName.trim().isNotEmpty
        ? entry.deviceName.trim()
        : (entry.deviceId == 'default' || entry.deviceId.isEmpty
              ? '${partner.displayName}\'s Device'
              : entry.deviceId);
    out.add(
      BuddyDeviceStatusView(
        deviceName: devName,
        levelTitle: snap.levelTitle.trim().isNotEmpty
            ? snap.levelTitle.trim()
            : (snap.levelId.isNotEmpty ? snap.levelId : 'Protection Active'),
        healthy: degraded.isEmpty,
        deviceOwner: snap.deviceOwner,
        accessibilityEnabled: snap.accessibilityEnabled,
        networkLabel: netLabel,
        networkHealthy: netHealthy,
        degraded: degraded,
        updatedLabel: formatBuddyRelativeOrClock(entry.atUnixMs),
      ),
    );
  }
  out.sort(
    (a, b) => a.deviceName.toLowerCase().compareTo(b.deviceName.toLowerCase()),
  );
  return out;
}

List<BuddyTamperItemView> _mapTampers(BuddyPartnerState partner) {
  return [
    for (final entry in partner.tampers)
      BuddyTamperItemView(
        what: tamperKindLabel(entry.record.kind),
        detail: entry.record.detail.trim().isNotEmpty
            ? entry.record.detail.trim()
            : entry.record.appId,
        deviceName: entry.deviceName,
        whenLabel: formatBuddyRelativeOrClock(entry.record.atUnixMs.toInt()),
      ),
  ];
}

List<BuddyRollupDayView> _mapRollups(BuddyPartnerState partner) {
  final raw = partner.sortedRollups;
  if (raw.isEmpty) return const [];
  final window = raw.length > 7 ? raw.sublist(raw.length - 7) : raw;
  final todayEpoch =
      DateTime.now().millisecondsSinceEpoch ~/ Duration.millisecondsPerDay;
  return [
    for (final day in window)
      () {
        final dt = dateForEpochDay(day.epochDay);
        final isToday = day.epochDay.toInt() == todayEpoch;
        final label = isToday
            ? 'Today'
            : _weekdays[(dt.weekday - 1).clamp(0, 6)];
        return BuddyRollupDayView(
          dayLabel: label,
          foregroundMs: day.foregroundMs.toInt(),
          blocks: day.blocks,
          grants: day.grants,
          tamper: day.tamper,
          lateNightMs: day.lateNightMs.toInt(),
          isToday: isToday,
          topApps: [
            for (final app in day.topApps)
              BuddyAppUsageView(
                appId: app.appId,
                label: app.displayName.trim().isNotEmpty
                    ? app.displayName.trim()
                    : app.appId,
                foregroundMs: app.foregroundMs.toInt(),
                opens: app.opens,
              ),
          ],
        );
      }(),
  ];
}

List<BuddyBlockItemView> _mapBlocks(BuddyPartnerState partner) {
  return [
    for (final entry in partner.blockEntries)
      BuddyBlockItemView(
        ruleTitle: entry.record.flowTitle.trim().isNotEmpty
            ? entry.record.flowTitle.trim()
            : (entry.record.flowId.isNotEmpty
                  ? entry.record.flowId
                  : 'Blocked'),
        appLabel: entry.record.appId.isNotEmpty ? entry.record.appId : 'App',
        deviceName: entry.deviceName,
        timeLabel: formatBuddyRelativeOrClock(entry.record.atUnixMs.toInt()),
        sourceLabel: hitSourceLabel(entry.record.source),
      ),
  ];
}

BuddyWeeklyReviewView? _mapReview(Review? review) {
  if (review == null) return null;
  final startMs = review.weekStartUnixMs.toInt();
  final weekLabel = startMs > 0
      ? 'Week of ${DateTime.fromMillisecondsSinceEpoch(startMs).month}/${DateTime.fromMillisecondsSinceEpoch(startMs).day}'
      : '';
  return BuddyWeeklyReviewView(
    weekLabel: weekLabel,
    firedRules: [
      for (final f in review.fires)
        BuddyReviewRuleView(
          title: f.title.trim().isNotEmpty ? f.title.trim() : f.flowId,
          blocks: f.blocks,
          frictions: f.frictions,
        ),
    ],
    grantReasons: [
      for (final g in review.grantReasons)
        BuddyReviewReasonView(
          reason: g.reason,
          whenLabel: formatBuddyRelativeOrClock(g.atUnixMs.toInt()),
        ),
    ],
    whyAnswers: List<String>.from(review.whyAnswers),
    reflection: review.reflection,
  );
}

List<BuddyBrowsingItem> _mapBrowsing(BuddyPartnerState partner) {
  return [
    for (final entry in partner.browsingEntries)
      () {
        final record = entry.record;
        final isSearch =
            record.kind == BrowsingEntryKind.BROWSING_ENTRY_KIND_SEARCH_QUERY;
        final isDns =
            record.kind == BrowsingEntryKind.BROWSING_ENTRY_KIND_DNS_QUERY;
        final title = isSearch
            ? (record.searchQuery.isNotEmpty
                  ? record.searchQuery
                  : (record.host.isNotEmpty ? record.host : record.url))
            : isDns
            ? (record.host.isNotEmpty ? record.host : record.url)
            : (record.url.isNotEmpty
                  ? record.url
                  : (record.host.isNotEmpty ? record.host : record.appId));
        final subtitleParts = <String>[
          if (isSearch)
            (record.searchEngine.isNotEmpty ? record.searchEngine : 'Search')
          else if (isDns)
            'DNS lookup'
          else if (record.host.isNotEmpty && record.host != title)
            record.host,
          if (record.appId.isNotEmpty) record.appId,
        ];
        final at = record.atUnixMs.toInt();
        return BuddyBrowsingItem(
          title: title.isEmpty ? 'Browsing activity' : title,
          subtitle: subtitleParts.join(' · '),
          time: at > 0 ? formatBuddyRelativeOrClock(at) : '',
          isSearch: isSearch,
          kind: isSearch
              ? BuddyBrowsingKind.search
              : isDns
              ? BuddyBrowsingKind.dns
              : BuddyBrowsingKind.page,
          deviceName: entry.deviceName,
        );
      }(),
  ];
}
