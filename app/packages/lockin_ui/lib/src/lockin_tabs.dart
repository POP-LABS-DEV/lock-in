import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

/// One-line segmented control. Use [SegmentedChoice] when each option needs a caption.
class LockinTabs extends StatelessWidget {
  const LockinTabs({
    super.key,
    required this.labels,
    required this.selected,
    this.onSelected,
  });

  final List<String> labels;
  final int selected;
  final ValueChanged<int>? onSelected;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(LockinRadius.control),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        children: [
          for (var i = 0; i < labels.length; i++)
            Expanded(
              child: GestureDetector(
                onTap: onSelected == null ? null : () => onSelected!(i),
                child: Container(
                  height: 36,
                  alignment: Alignment.center,
                  decoration: BoxDecoration(
                    color: i == selected ? palette.surfaceHigh : null,
                    borderRadius: BorderRadius.circular(
                      LockinRadius.control - 4,
                    ),
                  ),
                  child: Text(
                    labels[i],
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(palette).copyWith(
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                      color: i == selected ? palette.text : palette.faint,
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
