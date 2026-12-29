import 'package:flutter/material.dart';

import '../colors.dart';
import '../type.dart';

class BreakdownSlice {
  const BreakdownSlice({
    required this.label,
    required this.sharePct,
    required this.tone,
  });

  final String label;
  final double sharePct;
  final LockinTone tone;
}

/// Multi-segment proportional horizontal bar with compact wrapped legend chips.
class StackedBreakdownBar extends StatelessWidget {
  const StackedBreakdownBar({
    super.key,
    required this.slices,
    this.height = 10,
    this.showLegend = true,
  });

  final List<BreakdownSlice> slices;
  final double height;
  final bool showLegend;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final visible = slices.where((s) => s.sharePct > 0.2).toList();
    final total = visible.fold<double>(0, (sum, s) => sum + s.sharePct);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        ClipRRect(
          borderRadius: BorderRadius.circular(LockinRadius.pill),
          child: SizedBox(
            height: height,
            child: total <= 0
                ? ColoredBox(color: palette.surfaceHigh)
                : Row(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      for (var i = 0; i < visible.length; i++) ...[
                        if (i > 0)
                          SizedBox(
                            width: 2,
                            child: ColoredBox(
                              color: palette.surface,
                              child: const SizedBox.expand(),
                            ),
                          ),
                        Expanded(
                          flex: (visible[i].sharePct * 10).round().clamp(
                            1,
                            1000,
                          ),
                          child: ColoredBox(
                            color: _sliceColor(palette, visible[i].tone),
                            child: const SizedBox.expand(),
                          ),
                        ),
                      ],
                    ],
                  ),
          ),
        ),
        if (showLegend && visible.isNotEmpty) ...[
          const SizedBox(height: LockinSpace.md),
          Wrap(
            spacing: LockinSpace.md,
            runSpacing: LockinSpace.xs,
            children: [
              for (final slice in visible)
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      width: 8,
                      height: 8,
                      decoration: BoxDecoration(
                        color: _sliceColor(palette, slice.tone),
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 6),
                    Text(
                      slice.label,
                      style: LockinType.small(palette)
                          .copyWith(color: palette.muted, fontSize: 12),
                    ),
                    const SizedBox(width: 4),
                    Text(
                      '${slice.sharePct.round()}%',
                      style: LockinType.small(palette).copyWith(
                        color: palette.text,
                        fontWeight: FontWeight.w600,
                        fontSize: 12,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
            ],
          ),
        ],
      ],
    );
  }

  Color _sliceColor(LockinPalette palette, LockinTone tone) {
    return tone == LockinTone.neutral ? palette.faint : palette.tone(tone);
  }
}
