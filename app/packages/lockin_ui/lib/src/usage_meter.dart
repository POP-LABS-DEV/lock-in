import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

class UsageMeter extends StatelessWidget {
  const UsageMeter({
    super.key,
    required this.value,
    this.label,
    this.trailing,
    this.color,
  });

  final double value;
  final String? label;
  final String? trailing;
  final Color? color;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fill = color ?? palette.accent;
    final width = value.clamp(0.0, 1.0).toDouble();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (label != null || trailing != null) ...[
          Row(
            children: [
              if (label != null)
                Expanded(child: Text(label!, style: LockinType.small(palette))),
              if (trailing != null)
                Text(
                  trailing!,
                  style: LockinType.small(palette)
                      .copyWith(color: fill, fontWeight: FontWeight.w600),
                ),
            ],
          ),
          const SizedBox(height: LockinSpace.sm),
        ],
        ClipRRect(
          borderRadius: BorderRadius.circular(LockinRadius.pill),
          child: SizedBox(
            height: 6,
            child: ColoredBox(
              color: palette.surfaceHigh,
              child: Align(
                alignment: Alignment.centerLeft,
                child: FractionallySizedBox(
                  widthFactor: width,
                  heightFactor: 1,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: fill,
                      borderRadius: BorderRadius.circular(LockinRadius.pill),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}
