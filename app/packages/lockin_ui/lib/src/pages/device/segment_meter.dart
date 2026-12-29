import 'package:flutter/material.dart';

import '../../colors.dart';

/// One rounded bar per item, coloured by its tone. Reads as "n of m".
class SegmentMeter extends StatelessWidget {
  const SegmentMeter({super.key, required this.tones, this.height = 6});

  final List<LockinTone> tones;
  final double height;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      children: [
        for (var i = 0; i < tones.length; i++) ...[
          if (i > 0) const SizedBox(width: 6),
          Expanded(
            child: Container(
              height: height,
              decoration: BoxDecoration(
                color: tones[i] == LockinTone.neutral
                    ? palette.surfaceHigh
                    : palette.tone(tones[i]),
                borderRadius: BorderRadius.circular(LockinRadius.pill),
              ),
            ),
          ),
        ],
      ],
    );
  }
}
