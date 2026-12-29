import 'package:flutter/material.dart';

import 'colors.dart';

class LockinCheckbox extends StatelessWidget {
  const LockinCheckbox({super.key, required this.checked, this.onChanged});

  final bool checked;
  final ValueChanged<bool>? onChanged;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final box = Container(
      width: 22,
      height: 22,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: checked ? palette.accent : null,
        borderRadius: BorderRadius.circular(7),
        border: checked ? null : Border.all(color: palette.faint, width: 1.5),
      ),
      child: checked
          ? Icon(Icons.check_rounded, size: 16, color: palette.onAccent)
          : null,
    );
    final change = onChanged;
    if (change == null) return box;
    return GestureDetector(onTap: () => change(!checked), child: box);
  }
}
