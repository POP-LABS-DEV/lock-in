import 'package:flutter/material.dart';

import 'colors.dart';
import 'type.dart';

class SectionLabel extends StatelessWidget {
  const SectionLabel({super.key, required this.text, this.trailing});

  final String text;
  final String? trailing;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final style = LockinType.caption(palette);
    return Row(
      children: [
        Expanded(child: Text(text.toUpperCase(), style: style)),
        if (trailing != null)
          Text(
            trailing!.toUpperCase(),
            style: style.copyWith(color: palette.muted),
          ),
      ],
    );
  }
}
