import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../type.dart';
import 'duration_label.dart';

/// One proportional slice inside [SegmentedProportionBar].
class ProportionSegment {
  const ProportionSegment({
    required this.id,
    required this.label,
    required this.valueMs,
    this.color,
  });

  final String id;
  final String label;
  final int valueMs;
  final Color? color;
}

/// Horizontal rounded multi-segment stacked bar with a compact 2-column legend.
class SegmentedProportionBar extends StatelessWidget {
  const SegmentedProportionBar({
    super.key,
    required this.segments,
    this.barHeight = 10,
  });

  final List<ProportionSegment> segments;
  final double barHeight;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final visible = [
      for (final seg in segments)
        if (seg.valueMs > 0) seg,
    ];
    final total = visible.fold<int>(0, (sum, s) => sum + s.valueMs);
    if (visible.isEmpty || total <= 0) return const SizedBox.shrink();

    final colors = _segmentPalette(palette);
    Color colorFor(int index, ProportionSegment seg) =>
        seg.color ?? colors[index % colors.length];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          height: barHeight,
          child: Row(
            children: [
              for (var i = 0; i < visible.length; i++) ...[
                if (i > 0) const SizedBox(width: 2.5),
                Expanded(
                  flex: (visible[i].valueMs * 1000 ~/ total).clamp(18, 1000),
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: colorFor(i, visible[i]),
                      borderRadius: BorderRadius.horizontal(
                        left: Radius.circular(i == 0 ? barHeight : 3),
                        right: Radius.circular(
                          i == visible.length - 1 ? barHeight : 3,
                        ),
                      ),
                    ),
                    child: const SizedBox.expand(),
                  ),
                ),
              ],
            ],
          ),
        ),
        const SizedBox(height: 12),
        LayoutBuilder(
          builder: (context, constraints) {
            final twoCol = constraints.maxWidth >= 260;
            final itemWidth = twoCol
                ? (constraints.maxWidth - 10) / 2
                : constraints.maxWidth;
            return Wrap(
              spacing: 10,
              runSpacing: 8,
              children: [
                for (var i = 0; i < visible.length; i++)
                  SizedBox(
                    width: itemWidth,
                    child: _LegendEntry(
                      color: colorFor(i, visible[i]),
                      label: visible[i].label,
                      duration: formatDurationMs(visible[i].valueMs),
                      percent: formatSharePercent(visible[i].valueMs / total),
                      palette: palette,
                    ),
                  ),
              ],
            );
          },
        ),
      ],
    );
  }

  List<Color> _segmentPalette(LockinPalette palette) => [
    palette.accent,
    palette.info,
    palette.ok,
    palette.danger,
    palette.muted,
    palette.faint,
  ];
}

class _LegendEntry extends StatelessWidget {
  const _LegendEntry({
    required this.color,
    required this.label,
    required this.duration,
    required this.percent,
    required this.palette,
  });

  final Color color;
  final String label;
  final String duration;
  final String percent;
  final LockinPalette palette;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Container(
          width: 8,
          height: 8,
          decoration: BoxDecoration(
            color: color,
            borderRadius: BorderRadius.circular(2.5),
          ),
        ),
        const SizedBox(width: 6),
        Expanded(
          child: Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: LockinType.small(palette)
                .copyWith(color: palette.text, fontSize: 12),
          ),
        ),
        const SizedBox(width: 4),
        Text(
          '$duration $percent',
          style: LockinType.small(palette).copyWith(
            fontSize: 10.5,
            color: palette.muted,
            fontFeatures: const [FontFeature.tabularFigures()],
          ),
        ),
      ],
    );
  }
}
