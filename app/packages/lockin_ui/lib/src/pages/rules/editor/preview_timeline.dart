import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_card.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_pill.dart';
import '../../../section_label.dart';
import '../../../type.dart';
import '../rule_target.dart';
import 'rule_preview_view.dart';

part 'preview_timeline_painter.dart';

/// Maps a [PreviewVerdict] to its semantic palette color.
Color previewVerdictColor(LockinPalette palette, PreviewVerdict verdict) =>
    switch (verdict) {
      PreviewVerdict.blocks => palette.danger,
      PreviewVerdict.allows => palette.ok,
      PreviewVerdict.held => palette.accent,
      PreviewVerdict.incomplete || PreviewVerdict.unknownUsage => palette.muted,
    };

/// Maps a [PreviewVerdict] to a [LockinTone] for pills and status indicators.
LockinTone previewVerdictTone(PreviewVerdict verdict) => switch (verdict) {
  PreviewVerdict.blocks => LockinTone.danger,
  PreviewVerdict.allows => LockinTone.ok,
  PreviewVerdict.held => LockinTone.accent,
  PreviewVerdict.incomplete ||
  PreviewVerdict.unknownUsage => LockinTone.neutral,
};

/// Short human-readable label for a [PreviewVerdict].
String previewVerdictLabel(PreviewVerdict verdict) => switch (verdict) {
  PreviewVerdict.blocks => 'Blocks',
  PreviewVerdict.allows => 'Allows',
  PreviewVerdict.held => 'Held',
  PreviewVerdict.incomplete => 'Incomplete',
  PreviewVerdict.unknownUsage => 'Unknown usage',
};

/// Formats a local [DateTime] as `HH:mm`.
String formatPreviewTime(DateTime time) =>
    '${time.hour.toString().padLeft(2, '0')}:'
    '${time.minute.toString().padLeft(2, '0')}';

/// Target app selector chips shared across simulator tabs.
class PreviewTargetChips extends StatelessWidget {
  const PreviewTargetChips({
    super.key,
    required this.targets,
    required this.selectedId,
    required this.onSelect,
  });

  final List<RuleTarget> targets;
  final String selectedId;
  final ValueChanged<String> onSelect;

  @override
  Widget build(BuildContext context) => Wrap(
    spacing: LockinSpace.sm,
    runSpacing: LockinSpace.sm,
    children: [
      for (final target in targets)
        LockinChip(
          label: target.name,
          selected: target.id == selectedId,
          onTap: () => onSelect(target.id),
        ),
    ],
  );
}

/// Shared verdict banner card with optional effects pills and boundary badge.
class PreviewVerdictCard extends StatelessWidget {
  const PreviewVerdictCard({
    super.key,
    required this.view,
    this.showBoundary = true,
  });

  final RulePreviewView view;
  final bool showBoundary;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = previewVerdictColor(palette, view.verdict);
    final boundary = view.nextBoundary;
    return LockinCard(
      sideBar: color,
      color: palette.tint(color, 0.08),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              LockinPill(
                label: previewVerdictLabel(view.verdict),
                tone: previewVerdictTone(view.verdict),
                dot: true,
              ),
              if (showBoundary && boundary != null && boundary.isNotEmpty)
                Expanded(
                  child: Padding(
                    padding: const EdgeInsets.only(left: LockinSpace.sm),
                    child: Text(
                      boundary,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      textAlign: TextAlign.end,
                      style: LockinType.small(palette),
                    ),
                  ),
                ),
            ],
          ),
          const SizedBox(height: LockinSpace.sm),
          Text(view.headline, style: LockinType.title(palette)),
          if (view.effects.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.sm),
            Wrap(
              spacing: LockinSpace.xs,
              runSpacing: LockinSpace.xs,
              children: [
                for (final effect in view.effects)
                  LockinPill(label: effect, tone: LockinTone.accent),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

/// Shared timestamped event list rendered in Use for min and Replay tabs.
class PreviewEventList extends StatelessWidget {
  const PreviewEventList({
    super.key,
    required this.events,
    this.emptyText = 'No rule transitions recorded.',
  });

  final List<PreviewEvent> events;
  final String emptyText;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (events.isEmpty) {
      return LockinCard(
        padding: const EdgeInsets.all(LockinSpace.md),
        child: Text(emptyText, style: LockinType.body(palette)),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SectionLabel(text: 'Events', trailing: '${events.length}'),
        const SizedBox(height: LockinSpace.sm),
        LockinCard(
          padding: const EdgeInsets.symmetric(
            horizontal: LockinSpace.md,
            vertical: LockinSpace.xs,
          ),
          child: Column(
            children: [
              for (var i = 0; i < events.length; i++) ...[
                if (i > 0) Divider(height: 1, color: palette.line),
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 10),
                  child: Row(
                    children: [
                      Text(
                        formatPreviewTime(events[i].at),
                        style: LockinType.small(palette).copyWith(
                          color: palette.text,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                      const SizedBox(width: LockinSpace.md),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              events[i].appLabel.isEmpty
                                  ? 'Rule target'
                                  : events[i].appLabel,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: LockinType.title(palette)
                                  .copyWith(fontSize: 14),
                            ),
                            if (events[i].effect.isNotEmpty) ...[
                              const SizedBox(height: 2),
                              Text(
                                events[i].effect,
                                maxLines: 2,
                                overflow: TextOverflow.ellipsis,
                                style: LockinType.small(palette),
                              ),
                            ],
                          ],
                        ),
                      ),
                      const SizedBox(width: LockinSpace.sm),
                      LockinPill(
                        label: previewVerdictLabel(events[i].verdict),
                        tone: previewVerdictTone(events[i].verdict),
                        dot: true,
                      ),
                    ],
                  ),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }
}

/// 24-hour cumulative usage & rule activity line graph with optional schedule
/// windows, quota limit line, and rule transition markers.
class PreviewTimeline extends StatelessWidget {
  const PreviewTimeline({
    super.key,
    required this.spans,
    required this.events,
    this.quotaLimitMinutes,
    this.scheduleWindows = const [],
  });

  final List<PreviewUsageSpan> spans;
  final List<PreviewEvent> events;
  final int? quotaLimitMinutes;
  final List<(int startMinute, int endMinute)> scheduleWindows;

  static const double _leftGutter = 38.0;
  static const double _rightGutter = 8.0;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final totalUsedMin = spans.fold<double>(
      0,
      (sum, span) => sum + span.length.inSeconds / 60.0,
    );
    final trailingText = totalUsedMin >= 1
        ? '${totalUsedMin.round()} min total'
        : quotaLimitMinutes != null
        ? '${quotaLimitMinutes!}m cap'
        : null;

    return LockinCard(
      padding: const EdgeInsets.all(12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SectionLabel(
            text: '24h Activity & Limit Graph',
            trailing: trailingText,
          ),
          const SizedBox(height: LockinSpace.sm),
          SizedBox(
            height: 140,
            width: double.infinity,
            child: CustomPaint(
              painter: _TimelinePainter(
                spans: spans,
                events: events,
                quotaLimitMinutes: quotaLimitMinutes,
                scheduleWindows: scheduleWindows,
                palette: palette,
                leftGutter: _leftGutter,
                rightGutter: _rightGutter,
              ),
            ),
          ),
          const SizedBox(height: LockinSpace.sm),
          Wrap(
            spacing: LockinSpace.md,
            runSpacing: LockinSpace.xs,
            children: [
              _LegendItem(palette.ok, 'Allowed use', _LegendKind.line),
              _LegendItem(palette.danger, 'Blocked', _LegendKind.line),
              if (quotaLimitMinutes != null)
                _LegendItem(
                  palette.accent,
                  '${quotaLimitMinutes!}m cap',
                  _LegendKind.dashed,
                ),
              if (scheduleWindows.isNotEmpty)
                _LegendItem(palette.accent, 'Window', _LegendKind.band),
              _LegendItem(palette.accent, 'Event', _LegendKind.marker),
            ],
          ),
          if (spans.isEmpty && events.isEmpty) ...[
            const SizedBox(height: LockinSpace.xs),
            Text(
              'No usage recorded in this window yet.',
              style: LockinType.small(palette),
            ),
          ],
        ],
      ),
    );
  }
}

enum _LegendKind { line, dashed, band, marker }

class _LegendItem extends StatelessWidget {
  const _LegendItem(this.color, this.label, this.kind);

  final Color color;
  final String label;
  final _LegendKind kind;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final Widget swatch = switch (kind) {
      _LegendKind.line => Container(
        width: 12,
        height: 3,
        decoration: BoxDecoration(
          color: color,
          borderRadius: BorderRadius.circular(2),
        ),
      ),
      _LegendKind.dashed => Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Container(width: 5, height: 2, color: color),
          const SizedBox(width: 2),
          Container(width: 5, height: 2, color: color),
        ],
      ),
      _LegendKind.band => Container(
        width: 11,
        height: 9,
        decoration: BoxDecoration(
          color: color.withValues(alpha: 0.18),
          borderRadius: BorderRadius.circular(2),
          border: Border.all(color: color.withValues(alpha: 0.45)),
        ),
      ),
      _LegendKind.marker => Container(
        width: 9,
        height: 9,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          color: color.withValues(alpha: 0.22),
          shape: BoxShape.circle,
        ),
        child: Container(
          width: 5,
          height: 5,
          decoration: BoxDecoration(color: color, shape: BoxShape.circle),
        ),
      ),
    };
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        swatch,
        const SizedBox(width: 5),
        Text(label, style: LockinType.small(palette).copyWith(fontSize: 11.5)),
      ],
    );
  }
}
