import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/charts/daily_bar_chart.dart';
import '../../components/charts/duration_label.dart';
import '../../icon_badge.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_pill.dart';
import '../../type.dart';
import 'buddy_view_models.dart';

/// Renders rich summary cards for every category the partner toggled ON,
/// followed by a compact collapsed "Not Shared (N)" footer for OFF toggles.
class BuddyPartnerFeedSection extends StatefulWidget {
  const BuddyPartnerFeedSection({
    super.key,
    required this.partnerName,
    required this.feed,
    this.onOpenCategory,
  });

  final String partnerName;
  final BuddyFeedSnapshot feed;
  final ValueChanged<BuddyCategory>? onOpenCategory;

  @override
  State<BuddyPartnerFeedSection> createState() =>
      _BuddyPartnerFeedSectionState();
}

class _BuddyPartnerFeedSectionState extends State<BuddyPartnerFeedSection> {
  var _offExpanded = false;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final feed = widget.feed;
    final off = feed.offCategories;
    final hasExplicit = feed.partnerSharing != null;

    final cards = <Widget>[
      if (feed.isCategoryOn(BuddyCategory.status))
        _StatusSummaryCard(
          devices: feed.devices,
          onTap: _tap(BuddyCategory.status),
        ),
      if (feed.isCategoryOn(BuddyCategory.tamper))
        _TamperSummaryCard(
          tampers: feed.tampers,
          onTap: _tap(BuddyCategory.tamper),
        ),
      if (feed.isCategoryOn(BuddyCategory.dailyMetrics))
        _MetricsSummaryCard(
          metrics: feed.metrics,
          onTap: _tap(BuddyCategory.dailyMetrics),
        ),
      if (feed.isCategoryOn(BuddyCategory.dailyRollup))
        _DailyRollupSummaryCard(
          days: feed.dailyRollups,
          onTap: _tap(BuddyCategory.dailyRollup),
        ),
      if (feed.isCategoryOn(BuddyCategory.insights))
        _InsightsSummaryCard(
          days: feed.dailyRollups,
          hourlyMs: feed.hourlyMs,
          onTap: _tap(BuddyCategory.insights),
        ),
      if (feed.isCategoryOn(BuddyCategory.buddyVisibleBlocks))
        _BlocksSummaryCard(
          blocks: feed.blocks,
          onTap: _tap(BuddyCategory.buddyVisibleBlocks),
        ),
      if (feed.isCategoryOn(BuddyCategory.weeklyReview))
        _WeeklyReviewSummaryCard(
          review: feed.weeklyReview,
          onTap: _tap(BuddyCategory.weeklyReview),
        ),
      if (feed.isCategoryOn(BuddyCategory.browsingAndSearches))
        _BrowsingSummaryCard(
          items: feed.browsing,
          onTap: _tap(BuddyCategory.browsingAndSearches),
        ),
    ];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!hasExplicit && cards.isEmpty)
          LockinCard(
            child: Row(
              children: [
                const IconBadge(
                  icon: Icons.hourglass_bottom_rounded,
                  tone: LockinTone.neutral,
                  size: 36,
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Waiting for ${widget.partnerName}',
                        style: LockinType.title(palette),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        'Their shared feeds will appear here once their device syncs.',
                        style: LockinType.small(palette),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          )
        else
          for (var i = 0; i < cards.length; i++) ...[
            if (i > 0) const SizedBox(height: 10),
            cards[i],
          ],
        if (hasExplicit && off.isNotEmpty) ...[
          const SizedBox(height: 14),
          _NotSharedFooter(
            partnerName: widget.partnerName,
            categories: off,
            expanded: _offExpanded,
            onToggle: () => setState(() => _offExpanded = !_offExpanded),
          ),
        ] else if (hasExplicit && off.isEmpty) ...[
          const SizedBox(height: 12),
          Center(
            child: LockinPill(
              label:
                  '${widget.partnerName} shares all ${BuddyCategory.values.length} categories',
              icon: Icons.verified_outlined,
              tone: LockinTone.ok,
            ),
          ),
        ],
      ],
    );
  }

  VoidCallback? _tap(BuddyCategory category) {
    final cb = widget.onOpenCategory;
    return cb == null ? null : () => cb(category);
  }
}

class _FeedCardShell extends StatelessWidget {
  const _FeedCardShell({
    required this.icon,
    required this.tone,
    required this.title,
    required this.badgeLabel,
    required this.badgeTone,
    required this.child,
    this.onTap,
  });

  final IconData icon;
  final LockinTone tone;
  final String title;
  final String badgeLabel;
  final LockinTone badgeTone;
  final Widget child;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      onTap: onTap,
      padding: const EdgeInsets.all(14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              IconBadge(icon: icon, tone: tone, size: 32),
              const SizedBox(width: 10),
              Expanded(
                child: Text(
                  title,
                  style: LockinType.title(palette).copyWith(fontSize: 15),
                ),
              ),
              LockinPill(label: badgeLabel, tone: badgeTone),
              if (onTap != null) ...[
                const SizedBox(width: 4),
                Icon(
                  Icons.chevron_right_rounded,
                  size: 18,
                  color: palette.faint,
                ),
              ],
            ],
          ),
          const SizedBox(height: 10),
          child,
        ],
      ),
    );
  }
}

class _StatusSummaryCard extends StatelessWidget {
  const _StatusSummaryCard({required this.devices, this.onTap});

  final List<BuddyDeviceStatusView> devices;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final allHealthy = devices.isNotEmpty && devices.every((d) => d.healthy);
    final badgeLabel = devices.isEmpty
        ? 'No report yet'
        : allHealthy
        ? 'Healthy'
        : 'Needs attention';
    final badgeTone = devices.isEmpty
        ? LockinTone.neutral
        : allHealthy
        ? LockinTone.ok
        : LockinTone.danger;

    return _FeedCardShell(
      icon: BuddyCategory.status.icon,
      tone: badgeTone == LockinTone.neutral ? LockinTone.info : badgeTone,
      title: BuddyCategory.status.title,
      badgeLabel: badgeLabel,
      badgeTone: badgeTone,
      onTap: onTap,
      child: devices.isEmpty
          ? Text(
              'Status sharing is on. Waiting for next device check-in.',
              style: LockinType.small(palette),
            )
          : Column(
              children: [
                for (var i = 0; i < devices.length; i++) ...[
                  if (i > 0) const SizedBox(height: 6),
                  Row(
                    children: [
                      Icon(
                        devices[i].healthy
                            ? Icons.check_circle_outline_rounded
                            : Icons.warning_amber_rounded,
                        size: 15,
                        color: devices[i].healthy ? palette.ok : palette.danger,
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          '${devices[i].deviceName} · ${devices[i].levelTitle}',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.body(palette),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Text(
                        devices[i].networkLabel,
                        style: LockinType.small(palette),
                      ),
                    ],
                  ),
                ],
              ],
            ),
    );
  }
}

class _TamperSummaryCard extends StatelessWidget {
  const _TamperSummaryCard({required this.tampers, this.onTap});

  final List<BuddyTamperItemView> tampers;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final clean = tampers.isEmpty;
    return _FeedCardShell(
      icon: BuddyCategory.tamper.icon,
      tone: clean ? LockinTone.ok : LockinTone.danger,
      title: BuddyCategory.tamper.title,
      badgeLabel: clean
          ? 'All clear'
          : '${tampers.length} ${tampers.length == 1 ? 'alert' : 'alerts'}',
      badgeTone: clean ? LockinTone.ok : LockinTone.danger,
      onTap: onTap,
      child: clean
          ? Text('No tamper events recorded.', style: LockinType.small(palette))
          : Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                for (final item in tampers.take(2))
                  Padding(
                    padding: const EdgeInsets.only(bottom: 4),
                    child: Row(
                      children: [
                        Expanded(
                          child: Text(
                            item.what,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.body(palette),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text(item.whenLabel, style: LockinType.small(palette)),
                      ],
                    ),
                  ),
              ],
            ),
    );
  }
}

class _MetricsSummaryCard extends StatelessWidget {
  const _MetricsSummaryCard({required this.metrics, this.onTap});

  final BuddyMetricsOverviewView? metrics;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final current = metrics;
    final empty = current == null || current.isEmpty;
    final badgeLabel = empty
        ? 'No data'
        : (current.updatedLabel.isNotEmpty ? current.updatedLabel : 'Live');
    return _FeedCardShell(
      icon: BuddyCategory.dailyMetrics.icon,
      tone: empty ? LockinTone.neutral : LockinTone.ok,
      title: BuddyCategory.dailyMetrics.title,
      badgeLabel: badgeLabel,
      badgeTone: empty ? LockinTone.neutral : LockinTone.ok,
      onTap: onTap,
      child: empty
          ? Text(
              'Daily metrics sharing is on. Waiting for today\'s activity signals.',
              style: LockinType.small(palette),
            )
          : Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (current.highlights.isNotEmpty)
                  Wrap(
                    spacing: 6,
                    runSpacing: 6,
                    children: [
                      for (final item in current.highlights.take(4))
                        LockinPill(
                          label: item.label.isEmpty
                              ? item.value
                              : '${item.label}: ${item.value}',
                          icon: item.icon,
                          tone: item.tone,
                        ),
                    ],
                  ),
                if (current.timeline.isNotEmpty) ...[
                  const SizedBox(height: 8),
                  Text(
                    'Latest (${current.timeline.first.timeLabel}): ${current.timeline.first.summary}',
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette),
                  ),
                ],
              ],
            ),
    );
  }
}

class _DailyRollupSummaryCard extends StatelessWidget {
  const _DailyRollupSummaryCard({required this.days, this.onTap});

  final List<BuddyRollupDayView> days;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final today = days.isEmpty ? null : days.last;
    return _FeedCardShell(
      icon: BuddyCategory.dailyRollup.icon,
      tone: LockinTone.accent,
      title: BuddyCategory.dailyRollup.title,
      badgeLabel: today == null
          ? 'No data'
          : formatDurationMs(today.foregroundMs),
      badgeTone: today == null ? LockinTone.neutral : LockinTone.accent,
      onTap: onTap,
      child: today == null
          ? Text(
              'Daily rollup sharing is on. No usage recorded yet.',
              style: LockinType.small(palette),
            )
          : Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    LockinPill(
                      label: '${today.blocks} blocks',
                      tone: today.blocks > 0
                          ? LockinTone.info
                          : LockinTone.neutral,
                    ),
                    LockinPill(
                      label: '${today.grants} unlocks',
                      tone: LockinTone.neutral,
                    ),
                    if (today.lateNightMs > 0)
                      LockinPill(
                        label: '${formatDurationMs(today.lateNightMs)} late',
                        tone: LockinTone.danger,
                      ),
                  ],
                ),
                if (today.topApps.isNotEmpty) ...[
                  const SizedBox(height: 8),
                  Text(
                    'Top: ${today.topApps.take(3).map((a) => '${a.label} (${formatDurationMs(a.foregroundMs)})').join(', ')}',
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette),
                  ),
                ],
              ],
            ),
    );
  }
}

class _InsightsSummaryCard extends StatelessWidget {
  const _InsightsSummaryCard({
    required this.days,
    required this.hourlyMs,
    this.onTap,
  });

  final List<BuddyRollupDayView> days;
  final List<int> hourlyMs;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final totalMs = days.fold<int>(0, (sum, d) => sum + d.foregroundMs);
    final hasChart = days.isNotEmpty;
    return _FeedCardShell(
      icon: BuddyCategory.insights.icon,
      tone: LockinTone.info,
      title: BuddyCategory.insights.title,
      badgeLabel: hasChart ? '${formatDurationMs(totalMs)} / 7d' : 'No data',
      badgeTone: hasChart ? LockinTone.info : LockinTone.neutral,
      onTap: onTap,
      child: !hasChart
          ? Text(
              'Insights sharing is on. Waiting for 7-day trend data.',
              style: LockinType.small(palette),
            )
          : DailyBarChart(
              height: 108,
              days: [
                for (final d in days.take(7))
                  DailyBarDatum(
                    label: d.dayLabel,
                    foregroundMs: d.foregroundMs,
                    lateNightMs: d.lateNightMs,
                    blocks: d.blocks,
                    isToday: d.isToday,
                  ),
              ],
            ),
    );
  }
}

class _BlocksSummaryCard extends StatelessWidget {
  const _BlocksSummaryCard({required this.blocks, this.onTap});

  final List<BuddyBlockItemView> blocks;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return _FeedCardShell(
      icon: BuddyCategory.buddyVisibleBlocks.icon,
      tone: LockinTone.accent,
      title: BuddyCategory.buddyVisibleBlocks.title,
      badgeLabel: blocks.isEmpty ? 'None yet' : '${blocks.length} logged',
      badgeTone: blocks.isEmpty ? LockinTone.neutral : LockinTone.accent,
      onTap: onTap,
      child: blocks.isEmpty
          ? Text(
              'No buddy-visible blocks recorded yet.',
              style: LockinType.small(palette),
            )
          : Column(
              children: [
                for (final item in blocks.take(3))
                  Padding(
                    padding: const EdgeInsets.only(bottom: 5),
                    child: Row(
                      children: [
                        Expanded(
                          child: Text(
                            '${item.ruleTitle} · ${item.appLabel}',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.body(palette),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text(item.timeLabel, style: LockinType.small(palette)),
                      ],
                    ),
                  ),
              ],
            ),
    );
  }
}

class _WeeklyReviewSummaryCard extends StatelessWidget {
  const _WeeklyReviewSummaryCard({required this.review, this.onTap});

  final BuddyWeeklyReviewView? review;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final current = review;
    final empty = current == null || current.isEmpty;
    final totalBlocks = empty
        ? 0
        : current.firedRules.fold<int>(0, (s, r) => s + r.blocks);
    return _FeedCardShell(
      icon: BuddyCategory.weeklyReview.icon,
      tone: LockinTone.info,
      title: BuddyCategory.weeklyReview.title,
      badgeLabel: empty ? 'Pending' : '$totalBlocks blocks',
      badgeTone: empty ? LockinTone.neutral : LockinTone.info,
      onTap: onTap,
      child: empty
          ? Text(
              'Weekly review sharing is on. No review published yet.',
              style: LockinType.small(palette),
            )
          : Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (current.firedRules.isNotEmpty)
                  Text(
                    'Top rules: ${current.firedRules.take(2).map((r) => '${r.title} (${r.blocks})').join(' · ')}',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.body(palette),
                  ),
                if (current.reflection.trim().isNotEmpty) ...[
                  const SizedBox(height: 4),
                  Text(
                    '“${current.reflection.trim()}”',
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette),
                  ),
                ],
              ],
            ),
    );
  }
}

class _BrowsingSummaryCard extends StatelessWidget {
  const _BrowsingSummaryCard({required this.items, this.onTap});

  final List<BuddyBrowsingItem> items;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return _FeedCardShell(
      icon: BuddyCategory.browsingAndSearches.icon,
      tone: LockinTone.accent,
      title: BuddyCategory.browsingAndSearches.title,
      badgeLabel: items.isEmpty ? 'None yet' : '${items.length} entries',
      badgeTone: items.isEmpty ? LockinTone.neutral : LockinTone.accent,
      onTap: onTap,
      child: items.isEmpty
          ? Text(
              'Browsing & search sharing is on. No entries logged yet.',
              style: LockinType.small(palette),
            )
          : Column(
              children: [
                for (final item in items.take(3))
                  Padding(
                    padding: const EdgeInsets.only(bottom: 5),
                    child: Row(
                      children: [
                        Icon(
                          item.isSearch
                              ? Icons.search_rounded
                              : item.kind == BuddyBrowsingKind.dns
                              ? Icons.dns_outlined
                              : Icons.public_rounded,
                          size: 14,
                          color: item.isSearch ? palette.accent : palette.muted,
                        ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Text(
                            item.title,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: LockinType.body(palette),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Text(item.time, style: LockinType.small(palette)),
                      ],
                    ),
                  ),
              ],
            ),
    );
  }
}

class _NotSharedFooter extends StatelessWidget {
  const _NotSharedFooter({
    required this.partnerName,
    required this.categories,
    required this.expanded,
    required this.onToggle,
  });

  final String partnerName;
  final List<BuddyCategory> categories;
  final bool expanded;
  final VoidCallback onToggle;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        children: [
          InkWell(
            onTap: onToggle,
            borderRadius: BorderRadius.circular(LockinRadius.card),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
              child: Row(
                children: [
                  Icon(
                    Icons.visibility_off_outlined,
                    size: 17,
                    color: palette.faint,
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      'Not shared by $partnerName (${categories.length})',
                      style: LockinType.small(palette).copyWith(
                        fontWeight: FontWeight.w600,
                        color: palette.muted,
                      ),
                    ),
                  ),
                  Icon(
                    expanded
                        ? Icons.keyboard_arrow_up_rounded
                        : Icons.keyboard_arrow_down_rounded,
                    size: 20,
                    color: palette.faint,
                  ),
                ],
              ),
            ),
          ),
          if (expanded) ...[
            Divider(height: 1, color: palette.line),
            LockinGroup(
              children: [
                for (final c in categories)
                  Opacity(
                    opacity: 0.62,
                    child: GroupRow(
                      icon: c.icon,
                      tone: LockinTone.neutral,
                      title: c.title,
                      subtitle: 'Turned off by $partnerName',
                      trailing: Icon(
                        Icons.lock_outline_rounded,
                        size: 15,
                        color: palette.faint,
                      ),
                    ),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}
