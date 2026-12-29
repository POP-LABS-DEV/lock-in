import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

class MetaLine extends StatelessWidget {
  const MetaLine({super.key, required this.icon, required this.text});

  final IconData icon;
  final String text;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Row(
      children: [
        Icon(icon, size: 16, color: palette.faint),
        const SizedBox(width: 8),
        Expanded(
          child: Text(
            text,
            style: LockinType.body(palette).copyWith(fontSize: 13.5),
          ),
        ),
      ],
    );
  }
}
