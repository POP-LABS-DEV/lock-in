import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/charts/kpi_grid.dart';
import '../../components/empty_state.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../section_label.dart';
import 'buddy_view_models.dart';

/// Live intraday accountability metrics and timeline shared by a linked buddy.
class BuddyMetricsDetailScreen extends StatelessWidget {
  const BuddyMetricsDetailScreen({
    super.key,
    required this.partnerName,
    this.metrics,
    this.onBack,
  });

  final String partnerName;
  final BuddyMetricsOverviewView? metrics;
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final current = metrics;
    final empty = current == null || current.isEmpty;
    return LockinScaffold(
      title: '$partnerName · Metrics',
      onBack: onBack,
      body: empty
          ? Padding(
              padding: const EdgeInsets.all(20),
              child: LockinEmptyState(
                icon: Icons.fitness_center_rounded,
                title: 'No Metrics Yet',
                body:
                    'Workouts, gym visits, calories, heart rate, and daily signals will appear here as $partnerName\'s device syncs throughout the day.',
              ),
            )
          : LockinList(
              children: [
                if (current.highlights.isNotEmpty)
                  KpiGrid(
                    metrics: [
                      for (final item in current.highlights.take(4))
                        KpiMetric(
                          label: item.label,
                          value: item.value,
                          detail: item.detail.isEmpty ? null : item.detail,
                          tone: item.tone,
                        ),
                    ],
                  ),
                for (final group in current.groups)
                  if (group.items.isNotEmpty) ...[
                    SectionLabel(text: group.title),
                    LockinGroup(
                      children: [
                        for (final item in group.items)
                          GroupRow(
                            icon: item.icon,
                            tone: item.tone,
                            title: item.label,
                            subtitle: item.detail.isEmpty ? null : item.detail,
                            value: item.value,
                          ),
                      ],
                    ),
                  ],
                if (current.timeline.isNotEmpty) ...[
                  SectionLabel(
                    text: 'Throughout the Day',
                    trailing:
                        '${current.timeline.length} ${current.timeline.length == 1 ? 'update' : 'updates'}',
                  ),
                  LockinGroup(
                    children: [
                      for (final entry in current.timeline)
                        GroupRow(
                          icon: Icons.schedule_rounded,
                          tone: LockinTone.info,
                          title: entry.summary,
                          subtitle: entry.deviceName.isEmpty
                              ? null
                              : entry.deviceName,
                          value: entry.timeLabel,
                        ),
                    ],
                  ),
                ],
              ],
            ),
    );
  }
}
