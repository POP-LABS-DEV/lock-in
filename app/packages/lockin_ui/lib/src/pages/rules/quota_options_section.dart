import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_switch.dart';
import '../../type.dart';
import 'rule_target.dart';

/// Extended quota controls: time vs. launch count vs. goal unlock, window,
/// pool, media playback metering, and goal app picker.
class QuotaOptionsSection extends StatelessWidget {
  const QuotaOptionsSection({
    super.key,
    required this.metric,
    required this.window,
    required this.rollingMinutes,
    required this.direction,
    required this.pool,
    required this.countMedia,
    required this.goalTargets,
    required this.onMetricChanged,
    required this.onWindowChanged,
    required this.onRollingMinutesChanged,
    required this.onDirectionChanged,
    required this.onPoolChanged,
    required this.onCountMediaChanged,
    this.onPickGoalTargets,
    this.editable = true,
  });

  final QuotaMetric metric;
  final QuotaWindow window;
  final int rollingMinutes;
  final QuotaDirection direction;
  final QuotaPool pool;
  final bool countMedia;
  final List<RuleTarget> goalTargets;
  final ValueChanged<QuotaMetric> onMetricChanged;
  final ValueChanged<QuotaWindow> onWindowChanged;
  final ValueChanged<int> onRollingMinutesChanged;
  final ValueChanged<QuotaDirection> onDirectionChanged;
  final ValueChanged<QuotaPool> onPoolChanged;
  final ValueChanged<bool> onCountMediaChanged;
  final VoidCallback? onPickGoalTargets;
  final bool editable;

  void _clearPoolIfSet() {
    if (pool != QuotaPool.QUOTA_POOL_UNSPECIFIED) {
      onPoolChanged(QuotaPool.QUOTA_POOL_UNSPECIFIED);
    }
  }

  void _setWindow(QuotaWindow next) {
    onWindowChanged(next);
    if (next != QuotaWindow.QUOTA_WINDOW_DAY) _clearPoolIfSet();
  }

  void _toggleMedia(bool next) {
    onCountMediaChanged(next);
    if (next) _clearPoolIfSet();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final isGoal = direction == QuotaDirection.QUOTA_DIRECTION_NOT_REACHED;
    final isOpens = metric == QuotaMetric.QUOTA_METRIC_OPENS;
    final isDay =
        window == QuotaWindow.QUOTA_WINDOW_DAY ||
        window == QuotaWindow.QUOTA_WINDOW_UNSPECIFIED;
    final rolling = rollingMinutes.clamp(15, 360);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SizedBox(height: 10),
        _SegmentedControlRow(
          palette: palette,
          label: 'Mode',
          segments: [
            (
              label: 'Time',
              selected: !isGoal && !isOpens,
              onTap: editable
                  ? () {
                      onDirectionChanged(
                        QuotaDirection.QUOTA_DIRECTION_REACHED,
                      );
                      onMetricChanged(
                        QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
                      );
                    }
                  : null,
            ),
            (
              label: 'Opens',
              selected: !isGoal && isOpens,
              onTap: editable
                  ? () {
                      onDirectionChanged(
                        QuotaDirection.QUOTA_DIRECTION_REACHED,
                      );
                      onMetricChanged(QuotaMetric.QUOTA_METRIC_OPENS);
                      if (countMedia) onCountMediaChanged(false);
                    }
                  : null,
            ),
            (
              label: 'Goal',
              selected: isGoal,
              onTap: editable
                  ? () {
                      onDirectionChanged(
                        QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
                      );
                      onMetricChanged(
                        QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
                      );
                    }
                  : null,
            ),
          ],
        ),
        const SizedBox(height: 8),
        _SegmentedControlRow(
          palette: palette,
          label: 'Window',
          segments: [
            (
              label: 'Day',
              selected: isDay,
              onTap: editable
                  ? () => _setWindow(QuotaWindow.QUOTA_WINDOW_DAY)
                  : null,
            ),
            (
              label: 'Hour',
              selected: window == QuotaWindow.QUOTA_WINDOW_HOUR,
              onTap: editable
                  ? () => _setWindow(QuotaWindow.QUOTA_WINDOW_HOUR)
                  : null,
            ),
            (
              label: 'Rolling',
              selected: window == QuotaWindow.QUOTA_WINDOW_ROLLING,
              onTap: editable
                  ? () => _setWindow(QuotaWindow.QUOTA_WINDOW_ROLLING)
                  : null,
            ),
          ],
        ),
        if (window == QuotaWindow.QUOTA_WINDOW_ROLLING) ...[
          const SizedBox(height: 8),
          _rollingCard(context, palette, rolling),
        ],
        if (!isOpens) ...[const SizedBox(height: 8), _mediaRow(palette)],
        if (isDay && !countMedia) ...[
          const SizedBox(height: 8),
          _SegmentedControlRow(
            palette: palette,
            label: 'Budget',
            segments: [
              (
                label: 'Combined',
                selected: pool != QuotaPool.QUOTA_POOL_PER_TARGET,
                onTap: editable
                    ? () => onPoolChanged(QuotaPool.QUOTA_POOL_UNSPECIFIED)
                    : null,
              ),
              (
                label: 'Per app',
                selected: pool == QuotaPool.QUOTA_POOL_PER_TARGET,
                onTap: editable
                    ? () => onPoolChanged(QuotaPool.QUOTA_POOL_PER_TARGET)
                    : null,
              ),
            ],
          ),
        ],
        if (isGoal) ...[
          const SizedBox(height: 8),
          Text(
            goalTargets.isEmpty
                ? 'Block until you spend the target time in chosen productive apps.'
                : 'Goal apps: ${goalTargets.map((t) => t.name).join(', ')}',
            style: LockinType.small(palette),
          ),
          if (onPickGoalTargets != null) ...[
            const SizedBox(height: 8),
            LockinButton(
              label: goalTargets.isEmpty
                  ? 'Pick goal apps'
                  : 'Change goal apps (${goalTargets.length})',
              kind: LockinButtonKind.secondary,
              onPressed: editable ? onPickGoalTargets : null,
            ),
          ],
        ],
      ],
    );
  }

  Widget _rollingCard(
    BuildContext context,
    LockinPalette palette,
    int rolling,
  ) => Container(
    padding: const EdgeInsets.fromLTRB(12, 8, 12, 4),
    decoration: BoxDecoration(
      color: palette.surfaceHigh.withValues(alpha: 0.42),
      borderRadius: BorderRadius.circular(LockinRadius.control),
      border: Border.all(color: palette.line),
    ),
    child: Column(
      children: [
        Row(
          children: [
            Expanded(
              child: Text(
                'Rolling window length',
                style: LockinType.small(palette).copyWith(color: palette.text),
              ),
            ),
            Text(
              '$rolling min',
              style: LockinType.small(palette)
                  .copyWith(color: palette.accent, fontWeight: FontWeight.w700),
            ),
          ],
        ),
        SliderTheme(
          data: SliderTheme.of(context).copyWith(
            activeTrackColor: palette.accent,
            inactiveTrackColor: palette.line,
            thumbColor: palette.accent,
            trackHeight: 3.5,
          ),
          child: Slider(
            value: rolling.toDouble(),
            min: 15,
            max: 360,
            divisions: 23,
            label: '$rolling min',
            onChanged: editable
                ? (v) => onRollingMinutesChanged((v / 15).round() * 15)
                : null,
          ),
        ),
      ],
    ),
  );

  Widget _mediaRow(LockinPalette palette) => Container(
    decoration: BoxDecoration(
      color: palette.surfaceHigh.withValues(alpha: 0.42),
      borderRadius: BorderRadius.circular(LockinRadius.control),
      border: Border.all(color: palette.line),
    ),
    clipBehavior: Clip.antiAlias,
    child: InkWell(
      onTap: editable ? () => _toggleMedia(!countMedia) : null,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 7),
        child: Row(
          children: [
            Icon(Icons.headphones_outlined, size: 18, color: palette.accent),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    'Count background media',
                    style: LockinType.small(palette).copyWith(
                      color: palette.text,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  Text(
                    'Include active audio or video playback',
                    style: LockinType.small(palette).copyWith(fontSize: 11),
                  ),
                ],
              ),
            ),
            LockinSwitch(
              value: countMedia,
              onChanged: editable ? _toggleMedia : null,
            ),
          ],
        ),
      ),
    ),
  );
}

class _SegmentedControlRow extends StatelessWidget {
  const _SegmentedControlRow({
    required this.palette,
    required this.label,
    required this.segments,
  });

  final LockinPalette palette;
  final String label;
  final List<({String label, bool selected, VoidCallback? onTap})> segments;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        SizedBox(
          width: 56,
          child: Text(
            label,
            style: LockinType.small(palette)
                .copyWith(fontSize: 12, fontWeight: FontWeight.w600),
          ),
        ),
        const SizedBox(width: 8),
        Expanded(
          child: Container(
            padding: const EdgeInsets.all(2.5),
            decoration: BoxDecoration(
              color: palette.surfaceHigh.withValues(alpha: 0.55),
              borderRadius: BorderRadius.circular(LockinRadius.pill),
              border: Border.all(color: palette.line),
            ),
            child: Row(
              children: [
                for (final seg in segments)
                  Expanded(
                    child: Material(
                      color: seg.selected ? palette.accent : Colors.transparent,
                      borderRadius: BorderRadius.circular(LockinRadius.pill),
                      clipBehavior: Clip.antiAlias,
                      child: InkWell(
                        onTap: seg.onTap,
                        child: Padding(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 6,
                            vertical: 5,
                          ),
                          child: Center(
                            child: Text(
                              seg.label,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: LockinType.small(palette).copyWith(
                                fontSize: 12,
                                fontWeight: FontWeight.w600,
                                color: seg.selected
                                    ? palette.onAccent
                                    : (seg.onTap != null
                                          ? palette.text
                                          : palette.faint),
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ],
    );
  }
}
