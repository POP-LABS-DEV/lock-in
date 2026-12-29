import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

class SegmentOption {
  const SegmentOption({required this.id, required this.label, this.caption});

  final String id;
  final String label;
  final String? caption;
}

class SegmentedChoice extends StatelessWidget {
  const SegmentedChoice({
    super.key,
    required this.options,
    required this.selectedId,
    this.onSelected,
  });

  final List<SegmentOption> options;
  final String selectedId;
  final ValueChanged<String>? onSelected;

  @override
  Widget build(BuildContext context) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        for (var i = 0; i < options.length; i++) ...[
          if (i > 0) const SizedBox(width: LockinSpace.sm),
          Expanded(
            child: _Segment(
              option: options[i],
              selected: options[i].id == selectedId,
              onTap: onSelected == null
                  ? null
                  : () => onSelected!(options[i].id),
            ),
          ),
        ],
      ],
    );
  }
}

class _Segment extends StatelessWidget {
  const _Segment({required this.option, required this.selected, this.onTap});

  final SegmentOption option;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final caption = option.caption;
    return Material(
      color: selected ? palette.tint(palette.accent, 0.10) : palette.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.control),
        side: BorderSide(
          color: selected
              ? palette.accent.withValues(alpha: 0.7)
              : palette.line,
          width: selected ? 1.5 : 1,
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 14),
          child: Column(
            children: [
              Text(
                option.label,
                textAlign: TextAlign.center,
                style: LockinType.title(palette).copyWith(
                  color: selected ? palette.accent : palette.text,
                  fontSize: 18,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
              if (caption != null) ...[
                const SizedBox(height: 2),
                Text(
                  caption,
                  textAlign: TextAlign.center,
                  style: LockinType.small(palette),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
