import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_card.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_pill.dart';
import '../../../notice_banner.dart';
import '../../../section_label.dart';
import '../../../type.dart';
import 'preview_timeline.dart';
import 'rule_preview_view.dart';

/// Day replay tab showing 24h timeline, saved-rule diff, events, and provenance.
class ReplayTab extends StatelessWidget {
  const ReplayTab({
    super.key,
    required this.view,
    required this.replayDays,
    required this.selectedDay,
    required this.onSelectDay,
  });

  final RulePreviewView? view;
  final List<DateTime> replayDays;
  final DateTime? selectedDay;
  final ValueChanged<DateTime> onSelectDay;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final current = view;
    final diff = current?.diff;
    final provenance = current?.provenance;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SectionLabel(text: 'Activity day'),
        const SizedBox(height: LockinSpace.xs),
        if (replayDays.isEmpty)
          const NoticeBanner(
            message:
                'No recent recorded activity days are available to replay.',
          )
        else
          SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Row(
              children: [
                for (var i = 0; i < replayDays.length; i++) ...[
                  if (i > 0) const SizedBox(width: LockinSpace.sm),
                  LockinChip(
                    label: _formatDayLabel(replayDays[i]),
                    selected:
                        selectedDay != null &&
                        _sameDate(replayDays[i], selectedDay!),
                    onTap: () => onSelectDay(replayDays[i]),
                  ),
                ],
              ],
            ),
          ),
        if (diff != null) ...[
          const SizedBox(height: LockinSpace.md),
          _DiffCard(diff: diff),
        ],
        const SizedBox(height: LockinSpace.md),
        PreviewTimeline(
          spans: current?.spans ?? const [],
          events: current?.events ?? const [],
          quotaLimitMinutes: current?.quotaLimitMinutes,
          scheduleWindows: current?.scheduleWindows ?? const [],
        ),
        if (current != null && current.headline.isNotEmpty) ...[
          const SizedBox(height: LockinSpace.md),
          LockinCard(
            sideBar: previewVerdictColor(palette, current.verdict),
            padding: const EdgeInsets.all(LockinSpace.md),
            child: Text(current.headline, style: LockinType.title(palette)),
          ),
        ],
        const SizedBox(height: LockinSpace.md),
        PreviewEventList(
          events: current?.events ?? const [],
          emptyText: 'No rule transitions occurred on this day.',
        ),
        if (provenance != null && provenance.isNotEmpty) ...[
          const SizedBox(height: LockinSpace.md),
          NoticeBanner(message: provenance),
        ],
      ],
    );
  }

  static bool _sameDate(DateTime a, DateTime b) =>
      a.year == b.year && a.month == b.month && a.day == b.day;

  static String _formatDayLabel(DateTime day) {
    final now = DateTime.now();
    final today = DateTime(now.year, now.month, now.day);
    final target = DateTime(day.year, day.month, day.day);
    final diffDays = today.difference(target).inDays;
    if (diffDays == 0) return 'Today';
    if (diffDays == 1) return 'Yesterday';
    const weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
    const months = [
      'Jan',
      'Feb',
      'Mar',
      'Apr',
      'May',
      'Jun',
      'Jul',
      'Aug',
      'Sep',
      'Oct',
      'Nov',
      'Dec',
    ];
    final weekday = weekdays[target.weekday - 1];
    final month = months[target.month - 1];
    return '$weekday, $month ${target.day}';
  }
}

class _DiffCard extends StatelessWidget {
  const _DiffCard({required this.diff});

  final PreviewDiff diff;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      key: const Key('preview-diff-card'),
      padding: const EdgeInsets.all(LockinSpace.md),
      color: diff.hasDifference
          ? palette.tint(palette.accent, 0.08)
          : palette.surface,
      borderColor: diff.hasDifference
          ? palette.accent.withValues(alpha: 0.45)
          : palette.line,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  'Compared to saved rule',
                  style: LockinType.title(palette).copyWith(fontSize: 15),
                ),
              ),
              LockinPill(
                label: diff.hasDifference ? 'Changed' : 'Same',
                tone: diff.hasDifference
                    ? LockinTone.accent
                    : LockinTone.neutral,
              ),
            ],
          ),
          const SizedBox(height: LockinSpace.sm),
          Row(
            children: [
              Expanded(
                child: _DiffStat(
                  label: 'Draft',
                  blocks: diff.draftBlocks,
                  minutes: diff.draftBlockedMinutes,
                  highlighted: diff.hasDifference,
                ),
              ),
              const SizedBox(width: LockinSpace.sm),
              Expanded(
                child: _DiffStat(
                  label: 'Saved',
                  blocks: diff.savedBlocks,
                  minutes: diff.savedBlockedMinutes,
                  highlighted: false,
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _DiffStat extends StatelessWidget {
  const _DiffStat({
    required this.label,
    required this.blocks,
    required this.minutes,
    required this.highlighted,
  });

  final String label;
  final int blocks;
  final int minutes;
  final bool highlighted;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surfaceHigh,
        borderRadius: BorderRadius.circular(LockinRadius.control),
      ),
      child: Padding(
        padding: const EdgeInsets.all(LockinSpace.sm),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(label.toUpperCase(), style: LockinType.caption(palette)),
            const SizedBox(height: 4),
            Text(
              '$blocks× blocks',
              style: LockinType.title(palette).copyWith(
                fontSize: 15,
                color: highlighted ? palette.accent : palette.text,
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
            Text(
              '$minutes min blocked',
              style: LockinType.small(palette)
                  .copyWith(fontFeatures: const [FontFeature.tabularFigures()]),
            ),
          ],
        ),
      ),
    );
  }
}
