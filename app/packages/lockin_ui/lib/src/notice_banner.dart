import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_card.dart';
import 'type.dart';

enum NoticeTone { info, warning }

class NoticeBanner extends StatelessWidget {
  const NoticeBanner({
    super.key,
    required this.message,
    this.tone = NoticeTone.info,
  });

  final String message;
  final NoticeTone tone;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final warning = tone == NoticeTone.warning;
    final color = warning ? palette.danger : palette.info;
    return LockinCard(
      color: palette.tint(color, warning ? 0.09 : 0.06),
      borderColor: color.withValues(alpha: warning ? 0.30 : 0.18),
      padding: const EdgeInsets.fromLTRB(14, 14, 16, 14),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(
            warning ? Icons.error_outline_rounded : Icons.info_outline_rounded,
            size: 19,
            color: color,
          ),
          const SizedBox(width: LockinSpace.md),
          Expanded(
            child: Text(
              message,
              style: LockinType.body(palette)
                  .copyWith(color: palette.text.withValues(alpha: 0.88)),
            ),
          ),
        ],
      ),
    );
  }
}
