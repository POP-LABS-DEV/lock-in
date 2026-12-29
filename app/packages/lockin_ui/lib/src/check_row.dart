import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

class CheckRow extends StatelessWidget {
  const CheckRow({super.key, required this.title, required this.subtitle});

  final String title;
  final String subtitle;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 12),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Container(
            width: 22,
            height: 22,
            margin: const EdgeInsets.only(top: 1),
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: palette.ok.withValues(alpha: 0.16),
              shape: BoxShape.circle,
            ),
            child: Icon(Icons.check_rounded, size: 14, color: palette.ok),
          ),
          const SizedBox(width: LockinSpace.md),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: LockinType.title(palette)),
                const SizedBox(height: 2),
                Text(subtitle, style: LockinType.body(palette)),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
